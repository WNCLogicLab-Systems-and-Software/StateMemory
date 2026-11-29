use serde_json::json;
use statememory::computer_map::{build_computer_map_with_options, ComputerMapOptions};
use statememory::config::{enforce_privacy_consent, load_observer_config, ObserverConfig};
use statememory::profile::{Profile, DEFAULT_PROFILES};
use statememory::reconcile::run_reconciliation;
use statememory::storage::initialize_database;
use statememory::v2_history::summarize_v2_history_with_profiles;
use statememory::v2_snapshot::publish_v2_snapshot_with_profiles;
use statememory::v2_storage::{
    initialize_v2_extension, list_all_v2_states, record_v2_event, NewV2Event,
};
use std::fs;
use tempfile::tempdir;

#[test]
fn test_eight_step_privacy_lifecycle() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let db_path = root.join("statememory.db");
    let export_dir = root.join("export");
    let export_path = export_dir.join("current-v2.json");
    let generated_root = root.join("Generated");
    let projects_root = root.join("Projects");
    fs::create_dir_all(&export_dir).unwrap();
    fs::create_dir_all(&generated_root).unwrap();
    fs::create_dir_all(&projects_root).unwrap();

    initialize_database(&db_path).unwrap();
    initialize_v2_extension(&db_path).unwrap();

    // Step 1: Enable AI profile
    let mut config = ObserverConfig {
        database_path: db_path.clone(),
        projects_root: projects_root.clone(),
        generated_root: generated_root.clone(),
        project_metadata_path: root.join("projects.json"),
        provenance: statememory::config::ProvenanceConfig::default(),
        profiles: vec![Profile::Core, Profile::Ai],
        profile_selection: statememory::config::ProfileSelection::Explicit(vec![
            Profile::Core,
            Profile::Ai,
        ]),
        first_run_notice_acknowledged: true,
        consented_profiles: Some(vec![Profile::Core, Profile::Ai]),
        historical_access_enabled: true,
        config_path: None,
        admitted_source_bytes: None,
        policy_revision: 0,
    };

    // Step 2: Record unique synthetic canary evidence under AI profile
    let canary_model = "canary-synthetic-70b-v1";
    let event = NewV2Event {
        occurred_at: "2026-09-20T18:00:00Z",
        recorded_at: "2026-09-20T18:00:00Z",
        event_type: "ai_model_loaded",
        category: "local_ai_model",
        subject: canary_model,
        source: "canary-test",
        confidence: "high",
        before_state: None,
        after_state: Some(&json!({"model": canary_model, "size_gb": 40})),
        details: Some(&json!({"canary_id": "test-canary-id-xyz"})),
    };
    record_v2_event(&db_path, event).unwrap();

    // Put V2 state for the canary
    statememory::v2_storage::put_v2_state(
        &db_path,
        "local_ai_model",
        canary_model,
        "2026-09-20T18:00:00Z",
        &json!({"model": canary_model, "active": true}),
    )
    .unwrap();

    // Publish snapshot while AI is enabled -> canary is present
    publish_v2_snapshot_with_profiles(
        &db_path,
        &export_path,
        "2026-09-20T18:00:01Z",
        Some(&config.profiles),
    )
    .unwrap();
    let snapshot_content = fs::read_to_string(&export_path).unwrap();
    assert!(
        snapshot_content.contains(canary_model),
        "Canary must be present in snapshot when AI profile is enabled"
    );

    // History summary when AI is enabled -> canary event counted
    let summary = summarize_v2_history_with_profiles(&db_path, Some(&config.profiles)).unwrap();
    assert_eq!(
        summary.total, 1,
        "Canary event must be counted in active profile summary"
    );

    // Step 3: Disable AI profile (restrict to Core only)
    config.profiles = vec![Profile::Core];

    // Step 4: Confirm collection ceases (reconciliation does not invoke AI adapter)
    let reconcile_res =
        run_reconciliation(&db_path, &config, "2026-09-20T18:05:00Z", None).unwrap();
    assert_eq!(
        reconcile_res.local_ai.status, "disabled",
        "Local AI adapter must be disabled when AI profile is disabled"
    );

    // Step 5: Confirm SQLite retains historical evidence
    let raw_states = list_all_v2_states(&db_path).unwrap();
    assert!(
        raw_states.iter().any(|s| s.subject == canary_model),
        "SQLite database must retain historical canary state even when profile is disabled"
    );

    // Step 6: Confirm the canary disappears from every ordinary output
    // 6a: v2 snapshot
    publish_v2_snapshot_with_profiles(
        &db_path,
        &export_path,
        "2026-09-20T18:05:01Z",
        Some(&config.profiles),
    )
    .unwrap();
    let filtered_snapshot = fs::read_to_string(&export_path).unwrap();
    assert!(
        !filtered_snapshot.contains(canary_model),
        "Canary must NOT appear in snapshot when AI profile is disabled"
    );

    // 6b: history summary
    let filtered_summary =
        summarize_v2_history_with_profiles(&db_path, Some(&config.profiles)).unwrap();
    assert_eq!(
        filtered_summary.categories.get("local_ai_model"),
        None,
        "Disabled profile categories must NOT appear in normal history summary"
    );
    assert_eq!(
        filtered_summary.event_types.get("ai_model_loaded"),
        None,
        "Disabled profile event types must NOT appear in normal history summary"
    );

    // 6c: computer map
    let map = build_computer_map_with_options(
        &db_path,
        &ComputerMapOptions {
            domains: None,
            limit_per_collection: None,
            profiles: Some(config.profiles.clone()),
        },
    )
    .unwrap();
    let map_str = serde_json::to_string(&map).unwrap();
    assert!(
        !map_str.contains(canary_model),
        "Canary must NOT appear in computer map when AI profile is disabled"
    );

    // Step 7: Explicitly enable historical visibility and verify expected behavior
    let historical_summary = summarize_v2_history_with_profiles(&db_path, None).unwrap();
    assert_eq!(
        historical_summary.categories.get("local_ai_model"),
        Some(&1),
        "Explicit historical visibility must return the retained canary category"
    );
    assert_eq!(
        historical_summary.event_types.get("ai_model_loaded"),
        Some(&1),
        "Explicit historical visibility must return the retained canary event type"
    );
    let historical_map = build_computer_map_with_options(
        &db_path,
        &ComputerMapOptions {
            domains: None,
            limit_per_collection: None,
            profiles: None,
        },
    )
    .unwrap();
    assert!(
        serde_json::to_string(&historical_map)
            .unwrap()
            .contains(canary_model),
        "Explicit historical visibility must return canary in computer map"
    );

    // Step 8: Re-enable the profile and verify observation resumes
    config.profiles = vec![Profile::Core, Profile::Ai];
    let resumed_reconcile =
        run_reconciliation(&db_path, &config, "2026-09-20T18:10:00Z", None).unwrap();
    assert_ne!(
        resumed_reconcile.local_ai.status, "disabled",
        "Observation must resume when profile is re-enabled"
    );
}

#[test]
fn test_privacy_configuration_edge_cases() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let cfg_file = root.join("config.json");

    // 1. Missing profiles key -> defaults to Core
    fs::write(&cfg_file, "{}").unwrap();
    let cfg = load_observer_config(Some(&cfg_file), None, None, None, None).unwrap();
    assert_eq!(
        cfg.profiles, DEFAULT_PROFILES,
        "Missing profiles must default to Core"
    );

    // 2. Explicitly empty profile selection -> remains empty (zero collection)
    fs::write(&cfg_file, r#"{"profiles": []}"#).unwrap();
    let cfg_empty = load_observer_config(Some(&cfg_file), None, None, None, None).unwrap();
    assert!(
        cfg_empty.profiles.is_empty(),
        "Explicitly empty profile array must remain empty"
    );

    // 3. Invalid profile selection -> fails closed
    fs::write(&cfg_file, r#"{"profiles": ["core", "invalid_telemetry"]}"#).unwrap();
    let cfg_invalid = load_observer_config(Some(&cfg_file), None, None, None, None);
    assert!(
        cfg_invalid.is_err(),
        "Invalid profile name must fail closed"
    );

    // 4. Legacy configuration without profiles -> defaults strictly to Core
    fs::write(&cfg_file, r#"{"projects_root": "/tmp/test-projects"}"#).unwrap();
    let cfg_legacy = load_observer_config(Some(&cfg_file), None, None, None, None).unwrap();
    assert_eq!(
        cfg_legacy.profiles, DEFAULT_PROFILES,
        "Legacy configuration without profiles must default to Core"
    );

    // 5. First-run disclosure and confirmation gate
    let unacknowledged_non_core = ObserverConfig {
        database_path: root.join("test.db"),
        projects_root: root.join("projects"),
        generated_root: root.join("generated"),
        project_metadata_path: root.join("projects.json"),
        provenance: statememory::config::ProvenanceConfig::default(),
        profiles: vec![Profile::Core, Profile::Developer],
        profile_selection: statememory::config::ProfileSelection::Explicit(vec![
            Profile::Core,
            Profile::Developer,
        ]),
        first_run_notice_acknowledged: false,
        consented_profiles: None,
        historical_access_enabled: true,
        config_path: None,
        admitted_source_bytes: None,
        policy_revision: 0,
    };
    let gate_err = enforce_privacy_consent(&unacknowledged_non_core, false);
    assert!(
        gate_err.is_err(),
        "First-run collection of non-core profiles must require confirmation"
    );

    let gate_ok = enforce_privacy_consent(&unacknowledged_non_core, true);
    assert!(
        gate_ok.is_ok(),
        "Passing CLI acknowledgment must satisfy first-run gate"
    );
}
