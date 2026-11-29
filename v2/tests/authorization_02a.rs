use serde_json::{json, Value};
use statememory::authorization::{
    AuthorizationError, CollectionAuthorizer, CollectorId, SharedPolicyState,
};
use statememory::bear_ingest::handle_bear_provenance_line_with_authorizer;
use statememory::cli::execute;
use statememory::config::{
    enforce_privacy_consent, load_observer_config, observer_config_to_json,
    privacy_disclosure_summary, save_observer_config, ObserverConfig, ProfileSelection,
    ProvenanceConfig,
};
use statememory::profile::Profile;
use statememory::reconcile::run_reconciliation_with_authorizer;
use statememory::resident_service::run_resident_service_with_policy;
use statememory::scan::{preview_scan_with_authorizer, run_scan_with_authorizer};
use statememory::storage::initialize_database;
use statememory::targeted_observation::{
    run_targeted_observation_with_authorizer, TargetedObservationError,
};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn make_config(
    root: &Path,
    profiles: Vec<Profile>,
    acknowledged: bool,
    consented: Option<Vec<Profile>>,
) -> ObserverConfig {
    let mut cfg = ObserverConfig {
        database_path: root.join("state/statememory.db"),
        projects_root: root.join("Projects"),
        generated_root: root.join("Generated"),
        project_metadata_path: root.join("projects.json"),
        provenance: ProvenanceConfig {
            nvm_enabled: false,
            uv_enabled: false,
            rustup_enabled: false,
            project_environments_enabled: false,
            project_descriptors: false,
            ..ProvenanceConfig::default()
        },
        profiles: profiles.clone(),
        profile_selection: ProfileSelection::Explicit(profiles),
        first_run_notice_acknowledged: acknowledged,
        consented_profiles: consented,
        historical_access_enabled: true,
        config_path: None,
        admitted_source_bytes: None,
        policy_revision: 0,
    };
    cfg.refresh_policy_revision();
    cfg
}

#[test]
fn config_contract_preserves_absent_vs_empty_and_fails_closed() {
    let dir = tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");

    // 1. Absent "profiles" -> DefaultCore, omitted on round-trip serialization
    fs::write(
        &cfg_path,
        json!({
            "database_path": dir.path().join("db.sqlite").to_string_lossy(),
            "first_run_notice_acknowledged": true
        })
        .to_string(),
    )
    .unwrap();
    let loaded_absent = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
    assert_eq!(
        loaded_absent.profile_selection,
        ProfileSelection::DefaultCore
    );
    assert_eq!(loaded_absent.profiles, vec![Profile::Core]);

    let round_trip_json = observer_config_to_json(&loaded_absent);
    assert!(
        round_trip_json.get("profiles").is_none(),
        "DefaultCore must omit \"profiles\" key when serialized"
    );
    let saved_absent = dir.path().join("saved_absent.json");
    save_observer_config(&saved_absent, &loaded_absent).unwrap();
    let reloaded_absent =
        load_observer_config(Some(&saved_absent), None, None, None, None).unwrap();
    assert_eq!(
        reloaded_absent.profile_selection,
        ProfileSelection::DefaultCore
    );

    // 2. Explicit empty array [] -> Explicit([]), preserved as [] on round-trip
    fs::write(&cfg_path, r#"{"profiles": []}"#).unwrap();
    let loaded_empty = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
    assert_eq!(
        loaded_empty.profile_selection,
        ProfileSelection::Explicit(Vec::new())
    );
    assert!(loaded_empty.profiles.is_empty());
    let saved_empty = dir.path().join("saved_empty.json");
    save_observer_config(&saved_empty, &loaded_empty).unwrap();
    let raw_empty: Value = serde_json::from_slice(&fs::read(&saved_empty).unwrap()).unwrap();
    assert_eq!(raw_empty["profiles"], json!([]));
    let reloaded_empty = load_observer_config(Some(&saved_empty), None, None, None, None).unwrap();
    assert_eq!(
        reloaded_empty.profile_selection,
        ProfileSelection::Explicit(Vec::new())
    );

    // 3. Explicit multi-profile selection deduplicates & round-trips
    fs::write(
        &cfg_path,
        r#"{"profiles": ["core", "developer", "core", "ai"], "first_run_notice_acknowledged": true, "consented_profiles": ["core", "developer", "ai"]}"#,
    )
    .unwrap();
    let loaded_multi = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
    assert_eq!(
        loaded_multi.profiles,
        vec![Profile::Core, Profile::Developer, Profile::Ai]
    );
    let saved_multi = dir.path().join("saved_multi.json");
    save_observer_config(&saved_multi, &loaded_multi).unwrap();
    let reloaded_multi = load_observer_config(Some(&saved_multi), None, None, None, None).unwrap();
    assert_eq!(reloaded_multi.profiles, loaded_multi.profiles);
    assert_eq!(
        reloaded_multi.consented_profiles,
        loaded_multi.consented_profiles
    );

    // 4. Null / invalid types / unknown profile names fail closed
    for bad in [
        r#"{"profiles": null}"#,
        r#"{"profiles": "developer"}"#,
        r#"{"profiles": [123]}"#,
        r#"{"profiles": ["core", "unknown_scope"]}"#,
        r#"{"first_run_notice_acknowledged": "yes"}"#,
        r#"{"consented_profiles": null}"#,
        r#"{"consented_profiles": ["bogus"]}"#,
        r#"{"historical_access_enabled": "true"}"#,
        r#"[] "#,
        r#"{ invalid json"#,
    ] {
        fs::write(&cfg_path, bad).unwrap();
        assert!(
            load_observer_config(Some(&cfg_path), None, None, None, None).is_err(),
            "config must fail closed for: {bad}"
        );
    }

    // 5. Legacy config without profiles defaults to Core AND does NOT silently grant consent
    fs::write(
        &cfg_path,
        r#"{"projects_root": "/tmp/legacy-proj", "provenance": {"project_descriptors": false}}"#,
    )
    .unwrap();
    let legacy = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
    assert_eq!(legacy.profile_selection, ProfileSelection::DefaultCore);
    assert_eq!(legacy.profiles, vec![Profile::Core]);
    assert!(
        !legacy.first_run_notice_acknowledged,
        "legacy config must not silently bypass first-run consent"
    );
    assert!(enforce_privacy_consent(&legacy, false).is_err());
}

#[test]
fn scope_aware_privacy_consent_and_disclosure_summary() {
    let dir = tempdir().unwrap();

    // Unacknowledged Core-only new install fails closed
    let core_unacked = make_config(dir.path(), vec![Profile::Core], false, None);
    let summary = privacy_disclosure_summary(&core_unacked);
    assert!(summary.contains("core"));
    assert!(summary.contains("SQLite"));
    assert!(summary.contains("\"profiles\": []"));
    assert!(summary.contains("historical"));
    assert!(enforce_privacy_consent(&core_unacked, false).is_err());
    assert!(enforce_privacy_consent(&core_unacked, true).is_ok());

    // Acknowledged without consented_profiles ONLY covers Core
    let acked_only_core = make_config(dir.path(), vec![Profile::Core], true, None);
    assert!(enforce_privacy_consent(&acked_only_core, false).is_ok());

    // Expanding to Developer without expanding consented_profiles must fail closed
    let expanded_dev = make_config(
        dir.path(),
        vec![Profile::Core, Profile::Developer],
        true,
        Some(vec![Profile::Core]),
    );
    let err = enforce_privacy_consent(&expanded_dev, false).unwrap_err();
    assert!(err.to_string().contains("developer"));
    assert!(enforce_privacy_consent(&expanded_dev, true).is_ok());

    // Without consented_profiles, acknowledged=true also rejects non-core profiles
    let acked_no_scope_dev = make_config(dir.path(), vec![Profile::Core, Profile::Ai], true, None);
    let err_ai = enforce_privacy_consent(&acked_no_scope_dev, false).unwrap_err();
    assert!(err_ai.to_string().contains("ai"));

    // Explicit empty profiles require no collection consent
    let zero_profiles = make_config(dir.path(), Vec::new(), false, None);
    assert!(enforce_privacy_consent(&zero_profiles, false).is_ok());
}

#[test]
fn central_authorizer_enforces_scope_shared_bounds_and_invocation_accounting() {
    let dir = tempdir().unwrap();
    fs::create_dir_all(dir.path().join("Projects/demo")).unwrap();

    // 1. Authorized Core + Developer; Gaming + Ai + PersonalDesktop disabled
    let cfg = make_config(
        dir.path(),
        vec![Profile::Core, Profile::Developer],
        true,
        Some(vec![Profile::Core, Profile::Developer]),
    );
    let auth = CollectionAuthorizer::from_config(&cfg, false).unwrap();

    // Shared collector stays strictly within intersection of candidate & authorized profiles
    let shared_ok = auth
        .authorize_shared("shared-dev-ai", &[Profile::Developer, Profile::Ai])
        .unwrap();
    assert_eq!(shared_ok, vec![Profile::Developer]);
    assert!(matches!(
        auth.authorize_shared("shared-game-work", &[Profile::Gaming, Profile::Work]),
        Err(AuthorizationError::ProfileDisabled { .. })
    ));

    // Reconcile invokes only Core + Developer collectors; AI / Gaming / PersonalDesktop stay at 0
    let res = run_reconciliation_with_authorizer(
        &cfg.database_path,
        &cfg,
        "2026-10-01T12:00:00Z",
        Some(""),
        &auth,
    )
    .unwrap();
    assert!(res.core.is_healthy());
    assert!(res.developer.is_healthy());
    assert!(res.local_ai.is_disabled());
    assert!(res.gaming.is_disabled());
    assert!(res.context.is_disabled());

    assert_eq!(auth.invocation_count(CollectorId::CoreHardware), 1);
    assert_eq!(auth.invocation_count(CollectorId::V1CompatibilityScan), 2); // once in reconcile, once in run_scan_with_authorizer
    assert_eq!(
        auth.invocation_count(CollectorId::DeveloperDescriptorsV2),
        1
    );
    assert_eq!(auth.invocation_count(CollectorId::ToolchainContextV2), 1);
    assert_eq!(auth.invocation_count(CollectorId::LocalAiV2), 0);
    assert_eq!(auth.invocation_count(CollectorId::GamingV2), 0);
    assert_eq!(
        auth.invocation_count(CollectorId::PersonalDesktopContextV2),
        0
    );

    // BEAR views must NOT be generated when only Developer is enabled (Ai disabled)
    assert!(
        !cfg.generated_root.join("Systems/BEAR Runtime.md").exists(),
        "BEAR views must not render when Profile::Ai is disabled"
    );

    // 2. Targeted observation refuses disabled collector before running
    let targeted_err = run_targeted_observation_with_authorizer(
        &cfg.database_path,
        "projects",
        &make_config(
            dir.path(),
            vec![Profile::Core],
            true,
            Some(vec![Profile::Core]),
        ),
        "2026-10-01T12:01:00Z",
        &CollectionAuthorizer::from_config(
            &make_config(
                dir.path(),
                vec![Profile::Core],
                true,
                Some(vec![Profile::Core]),
            ),
            false,
        )
        .unwrap(),
    );
    assert!(matches!(
        targeted_err,
        Err(TargetedObservationError::Unauthorized(_))
    ));

    // 3. BEAR ingest refuses when Profile::Ai is disabled and never touches SQLite
    let bear_line = include_bytes!(
        "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-valid.ndjson"
    );
    let ack = handle_bear_provenance_line_with_authorizer(
        &cfg.database_path,
        bear_line,
        Some("2026-10-01T12:02:00Z"),
        true,
        &auth,
    )
    .unwrap()
    .unwrap();
    assert_eq!(ack["status"], "rejected");
    assert_eq!(ack["reason_code"], "profile_disabled");

    // 4. Empty profiles `[]` executes ZERO collectors and cleanly produces healthy disabled reconcile
    let empty_dir = tempdir().unwrap();
    let empty_cfg = make_config(empty_dir.path(), Vec::new(), false, None);
    let empty_auth = CollectionAuthorizer::from_config(&empty_cfg, false).unwrap();
    assert_eq!(
        preview_scan_with_authorizer(&empty_cfg, Some(""), &empty_auth).projects,
        0
    );
    assert_eq!(
        run_scan_with_authorizer(
            &empty_cfg.database_path,
            &empty_cfg,
            "2026-10-01T12:03:00Z",
            Some(""),
            &empty_auth
        )
        .unwrap()
        .projects,
        0
    );
    let empty_rec = run_reconciliation_with_authorizer(
        &empty_cfg.database_path,
        &empty_cfg,
        "2026-10-01T12:04:00Z",
        Some(""),
        &empty_auth,
    )
    .unwrap();
    assert_eq!(empty_rec.overall_status, "healthy");
    assert!(empty_rec.core.is_disabled());
    assert!(empty_rec.developer.is_disabled());
    assert_eq!(
        empty_auth.total_invocations(),
        0,
        "Explicit [] profiles must invoke ZERO collectors"
    );
}

#[test]
fn cli_blocks_silent_profile_escalation_direct_bypass_dry_run_bypass_and_invalid_config() {
    let dir = tempdir().unwrap();
    let projects = dir.path().join("Projects");
    fs::create_dir_all(projects.join("alpha")).unwrap();
    let gen = dir.path().join("Generated");
    let db = dir.path().join("state/statememory.db");
    let mise = dir.path().join("fake-mise");
    fs::write(&mise, "#!/bin/sh\necho '{}'\n").unwrap();
    let context_snap = dir.path().join("ctx.json");
    fs::write(&context_snap, "{}").unwrap();

    // Config only allows Core (consented)
    let cfg_path = dir.path().join("config.json");
    fs::write(
        &cfg_path,
        json!({
            "profiles": ["core"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core"],
            "projects_root": projects.to_string_lossy(),
            "generated_root": gen.to_string_lossy(),
            "database_path": db.to_string_lossy(),
        })
        .to_string(),
    )
    .unwrap();

    // 1. Passing --projects-root, --mise-executable, --context-snapshot does NOT escalate profiles
    let rec_dry = execute(&[
        "reconcile".to_owned(),
        "--config".to_owned(),
        cfg_path.to_string_lossy().into_owned(),
        "--projects-root".to_owned(),
        projects.to_string_lossy().into_owned(),
        "--mise-executable".to_owned(),
        mise.to_string_lossy().into_owned(),
        "--context-snapshot".to_owned(),
        context_snap.to_string_lossy().into_owned(),
        "--observed-at".to_owned(),
        "2026-10-01T12:10:00Z".to_owned(),
        "--dry-run".to_owned(),
    ])
    .unwrap();
    assert_eq!(rec_dry.value["adapters"]["core-v2"]["status"], "preview");
    assert_eq!(
        rec_dry.value["adapters"]["developer-v2"]["status"],
        "disabled"
    );
    assert_eq!(
        rec_dry.value["adapters"]["toolchain-v2"]["status"],
        "disabled"
    );
    assert_eq!(
        rec_dry.value["adapters"]["context-v2"]["status"],
        "disabled"
    );
    assert_eq!(
        rec_dry.value["adapters"]["local-ai-v2"]["status"],
        "disabled"
    );

    // 2. Direct single-profile commands refuse disabled profiles (before touching APT logs/DB!)
    for args in [
        vec!["developer-preview", "--config", cfg_path.to_str().unwrap()],
        vec![
            "developer-scan",
            "--config",
            cfg_path.to_str().unwrap(),
            "--dry-run",
        ],
        vec!["toolchain-preview", "--config", cfg_path.to_str().unwrap()],
        vec![
            "toolchain-scan",
            "--config",
            cfg_path.to_str().unwrap(),
            "--dry-run",
        ],
        vec![
            "context-preview",
            "--config",
            cfg_path.to_str().unwrap(),
            "--context-snapshot",
            context_snap.to_str().unwrap(),
        ],
        vec![
            "context-scan",
            "--config",
            cfg_path.to_str().unwrap(),
            "--context-snapshot",
            context_snap.to_str().unwrap(),
            "--dry-run",
        ],
    ] {
        let owned: Vec<String> = args.into_iter().map(ToOwned::to_owned).collect();
        assert!(
            execute(&owned).is_err(),
            "direct command must be blocked when profile disabled: {owned:?}"
        );
    }

    // Also core-preview / reconstruct-apt blocked under [] or unconsented config
    let empty_cfg = dir.path().join("empty.json");
    fs::write(&empty_cfg, r#"{"profiles": []}"#).unwrap();
    assert!(execute(&[
        "core-preview".to_owned(),
        "--config".to_owned(),
        empty_cfg.to_string_lossy().into_owned(),
    ])
    .is_err());
    assert!(execute(&[
        "reconstruct-apt".to_owned(),
        "--config".to_owned(),
        empty_cfg.to_string_lossy().into_owned(),
        "--apt-log".to_owned(),
        dir.path()
            .join("missing-apt.log")
            .to_string_lossy()
            .into_owned(),
    ])
    .is_err());

    // 3. --dry-run does NOT bypass privacy consent
    let unacked_cfg = dir.path().join("unacked.json");
    fs::write(&unacked_cfg, r#"{"profiles": ["core", "developer"]}"#).unwrap();
    assert!(execute(&[
        "scan".to_owned(),
        "--config".to_owned(),
        unacked_cfg.to_string_lossy().into_owned(),
        "--dry-run".to_owned(),
    ])
    .is_err());
    assert!(execute(&[
        "reconcile".to_owned(),
        "--config".to_owned(),
        unacked_cfg.to_string_lossy().into_owned(),
        "--observed-at".to_owned(),
        "2026-10-01T12:11:00Z".to_owned(),
        "--dry-run".to_owned(),
    ])
    .is_err());

    // 4. Invalid config fails closed across consumer & admin CLI commands
    let bad_cfg = dir.path().join("bad.json");
    fs::write(&bad_cfg, r#"{"profiles": ["not_real"]}"#).unwrap();
    initialize_database(&db).unwrap();
    for args in [
        vec!["scan", "--config", bad_cfg.to_str().unwrap()],
        vec!["reconcile", "--config", bad_cfg.to_str().unwrap()],
        vec![
            "history",
            "--config",
            bad_cfg.to_str().unwrap(),
            "--database",
            db.to_str().unwrap(),
            "--summary",
        ],
        vec![
            "v2-history",
            "--config",
            bad_cfg.to_str().unwrap(),
            "--database",
            db.to_str().unwrap(),
            "--summary",
        ],
        vec![
            "computer-map",
            "--config",
            bad_cfg.to_str().unwrap(),
            "--database",
            db.to_str().unwrap(),
        ],
        vec![
            "status",
            "--config",
            bad_cfg.to_str().unwrap(),
            "--database",
            db.to_str().unwrap(),
        ],
        vec![
            "vault-verify",
            "--config",
            bad_cfg.to_str().unwrap(),
            "--generated-root",
            gen.to_str().unwrap(),
        ],
    ] {
        let owned: Vec<String> = args.into_iter().map(ToOwned::to_owned).collect();
        assert!(
            execute(&owned).is_err(),
            "malformed config must fail closed for: {owned:?}"
        );
    }
}

#[test]
fn resident_service_reloads_policy_mid_run_and_revokes_bear_ingestion() {
    let dir = tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");
    let db_path = dir.path().join("state/statememory.db");
    let projects_root = dir.path().join("Projects");
    let generated_root = dir.path().join("Generated");
    let runtime_dir = dir.path().join("runtime");
    fs::create_dir_all(&projects_root).unwrap();
    fs::create_dir_all(&runtime_dir).unwrap();

    fs::write(
        &cfg_path,
        json!({
            "database_path": db_path.to_string_lossy(),
            "projects_root": projects_root.to_string_lossy(),
            "generated_root": generated_root.to_string_lossy(),
            "profiles": ["core", "ai"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core", "ai"],
        })
        .to_string(),
    )
    .unwrap();

    let cfg = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
    let policy = Arc::new(SharedPolicyState::new(cfg, false, None, None, None).unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop);
    let policy_clone = Arc::clone(&policy);
    let runtime_clone = runtime_dir.clone();

    let handle = thread::spawn(move || {
        run_resident_service_with_policy(policy_clone, &stop_clone, None, Some(&runtime_clone))
            .unwrap();
    });

    let bear_sock = runtime_dir.join("bear-provenance.sock");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bear_sock.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(bear_sock.exists(), "bear-provenance.sock did not appear");

    // Event 1 while Ai is enabled -> persisted
    let mut evt1: Value = serde_json::from_slice(include_bytes!(
        "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-valid.ndjson"
    ))
    .unwrap();
    evt1["event_id"] = json!("bear-live-allowed-1");
    let ack1 = send_bear_event(&bear_sock, &evt1);
    assert_eq!(ack1["status"], "persisted", "ack1={ack1}");

    // Mid-run config change: disable Ai, keep Core only
    fs::write(
        &cfg_path,
        json!({
            "database_path": db_path.to_string_lossy(),
            "projects_root": projects_root.to_string_lossy(),
            "generated_root": generated_root.to_string_lossy(),
            "profiles": ["core"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core"],
        })
        .to_string(),
    )
    .unwrap();

    // Event 2 after Ai disabled -> must reload policy & reject WITHOUT persisting
    let mut evt2 = evt1.clone();
    evt2["event_id"] = json!("bear-live-revoked-2");
    let ack2 = send_bear_event(&bear_sock, &evt2);
    assert_eq!(ack2["status"], "rejected", "ack2={ack2}");
    assert_eq!(ack2["reason_code"], "profile_disabled", "ack2={ack2}");

    // Mid-run malformed config change -> fail closed
    fs::write(&cfg_path, "{ broken json").unwrap();
    assert!(policy.reload_if_changed());
    assert!(policy.authorizer().is_err());

    stop.store(true, Ordering::Release);
    handle.join().unwrap();

    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE source = 'bear'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1, "only event before revocation may be persisted");
}

fn send_bear_event(socket_path: &Path, event: &Value) -> Value {
    let mut stream = UnixStream::connect(socket_path).unwrap();
    let mut line = serde_json::to_vec(event).unwrap();
    line.push(b'\n');
    stream.write_all(&line).unwrap();
    stream.flush().unwrap();
    let mut reader = BufReader::new(stream);
    let mut resp = String::new();
    reader.read_line(&mut resp).unwrap();
    serde_json::from_str(&resp).unwrap()
}
