use rusqlite::Connection;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use statememory::checkpoints::{
    record_project_checkpoint, CheckpointSuccessSource, ProjectCheckpointRequest,
};
use statememory::cli;
use statememory::computer_map::{build_computer_map_with_options, ComputerMapOptions};
use statememory::config::{ObserverConfig, ProfileSelection, ProvenanceConfig};
use statememory::generated_manifest::{publish_manifest_file, ConflictKind};
use statememory::historical_access::{
    inspect_historical_evidence, HistoricalAccessError, HistoricalAccessRequest, HistoricalScope,
    HistoricalSurface,
};
use statememory::history::{list_events_with_profiles, summarize_history_with_profiles};
use statememory::live_server::{publish_event_ids_with_profiles, LiveEventServer};
use statememory::obsidian_semantics::render_reconciliation_semantic_views_safely_with_profiles;
use statememory::profile::{Profile, ALL_PROFILES};
use statememory::reconcile::run_reconciliation_with_overrides;
use statememory::snapshot::{
    build_current_snapshot_with_profiles, persist_periodic_scan_coverage,
    publish_current_snapshot_with_profiles, PeriodicCoverageInput,
};
use statememory::storage::{
    initialize_database, put_observed_state, record_event, record_external_event,
    visible_v1_revision, NewEvent, NewExternalEvent, SCHEMA_VERSION,
};
use statememory::v2_history::summarize_v2_history_with_profiles;
use statememory::v2_snapshot::{
    build_v2_snapshot_with_profiles, publish_v2_snapshot_with_profiles,
};
use statememory::v2_storage::{
    initialize_v2_extension, put_v2_coverage, put_v2_state, record_v2_event, visible_v2_revision,
    NewV2Event, V2_EXTENSION_SCHEMA_VERSION,
};
use statememory::vault_provision::provision_vault;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

fn file_sha256(path: &Path) -> String {
    let bytes = fs::read(path).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn write_private_config(
    config_path: &Path,
    database_path: &Path,
    projects_root: &Path,
    generated_root: &Path,
    profiles: &[&str],
    consented_profiles: &[&str],
    historical_access_enabled: bool,
) {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).unwrap();
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let body = serde_json::to_string_pretty(&json!({
        "database_path": database_path.to_string_lossy(),
        "projects_root": projects_root.to_string_lossy(),
        "generated_root": generated_root.to_string_lossy(),
        "profiles": profiles,
        "first_run_notice_acknowledged": true,
        "consented_profiles": consented_profiles,
        "historical_access_enabled": historical_access_enabled,
        "provenance": {
            "nvm_enabled": false,
            "uv_enabled": false,
            "rustup_enabled": false,
            "project_environments_enabled": false,
            "project_descriptors": false
        }
    }))
    .unwrap();
    fs::write(config_path, body).unwrap();
    fs::set_permissions(config_path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn create_legacy_v3_database(db_path: &Path) {
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent).unwrap();
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let conn = Connection::open(db_path).unwrap();
    conn.execute_batch(
        "
        CREATE TABLE schema_version (version INTEGER NOT NULL);
        INSERT INTO schema_version (version) VALUES (3);

        CREATE TABLE events (
            id INTEGER PRIMARY KEY,
            occurred_at TEXT NOT NULL,
            recorded_at TEXT NOT NULL,
            event_type TEXT NOT NULL,
            category TEXT NOT NULL,
            subject TEXT NOT NULL,
            source TEXT NOT NULL,
            observation_type TEXT NOT NULL,
            confidence TEXT NOT NULL,
            before_state TEXT,
            after_state TEXT,
            details TEXT,
            event_key TEXT NOT NULL UNIQUE,
            source_event_id TEXT
        );

        CREATE TABLE observed_states (
            state_type TEXT NOT NULL,
            subject TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            state_json TEXT NOT NULL,
            state_hash TEXT NOT NULL,
            PRIMARY KEY (state_type, subject)
        );

        CREATE TABLE collector_coverage (
            collector_id TEXT PRIMARY KEY,
            delivery_mode TEXT NOT NULL,
            coverage_status TEXT NOT NULL,
            last_success_at TEXT,
            reason_code TEXT
        );

        CREATE TABLE v2_schema_version (version INTEGER NOT NULL);
        INSERT INTO v2_schema_version (version) VALUES (3);

        CREATE TABLE v2_events (
            id INTEGER PRIMARY KEY,
            occurred_at TEXT NOT NULL,
            recorded_at TEXT NOT NULL,
            event_type TEXT NOT NULL,
            category TEXT NOT NULL,
            subject TEXT NOT NULL,
            source TEXT NOT NULL,
            confidence TEXT NOT NULL,
            before_state TEXT,
            after_state TEXT,
            details TEXT,
            event_key TEXT NOT NULL UNIQUE
        );

        CREATE TABLE v2_states (
            state_type TEXT NOT NULL,
            subject TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            state_json TEXT NOT NULL,
            state_hash TEXT NOT NULL,
            first_observed_at TEXT,
            last_changed_at TEXT,
            last_verified_at TEXT,
            PRIMARY KEY (state_type, subject)
        );

        CREATE TABLE v2_collector_coverage (
            collector_id TEXT PRIMARY KEY,
            coverage_status TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            reason_code TEXT,
            last_success_at TEXT,
            last_attempt_at TEXT
        );

        CREATE TABLE v2_checkpoints (
            id INTEGER PRIMARY KEY,
            checkpoint_id TEXT NOT NULL UNIQUE,
            checkpoint_type TEXT NOT NULL,
            subject TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            status TEXT NOT NULL,
            success_source TEXT NOT NULL,
            v1_revision INTEGER NOT NULL,
            v2_revision INTEGER NOT NULL,
            evidence_json TEXT NOT NULL,
            evidence_hash TEXT NOT NULL
        );

        INSERT INTO events (occurred_at, recorded_at, event_type, category, subject, source, observation_type, confidence, after_state, event_key)
        VALUES
          ('2026-09-20T10:00:00Z', '2026-09-20T10:00:00Z', 'software_installed', 'software', 'curl', 'apt', 'reconstructed', 'high', '{}', 'k-core-1'),
          ('2026-09-20T11:00:00Z', '2026-09-20T11:00:00Z', 'project_commit', 'project', 'alpha', 'git', 'observed', 'direct', '{}', 'k-dev-1'),
          ('2026-09-20T12:00:00Z', '2026-09-20T12:00:00Z', 'bear_service', 'provenance', 'bear:runtime', 'bear', 'observed', 'direct', '{}', 'k-ai-1'),
          ('2026-09-20T13:00:00Z', '2026-09-20T13:00:00Z', 'custom_ambiguous_event', 'misc', 'mystery-subj', 'unknown-sensor', 'observed', 'direct', '{}', 'k-unk-1');

        INSERT INTO observed_states (state_type, subject, observed_at, state_json, state_hash)
        VALUES
          ('project', 'alpha', '2026-09-20T11:00:00Z', '{\"name\":\"alpha\",\"path\":\"/tmp/alpha\",\"types\":[\"rust\"],\"git\":{\"is_repo\":false,\"dirty\":false}}', 'hash-alpha'),
          ('mystery_state', 'secret-x', '2026-09-20T13:00:00Z', '{\"note\":\"ambiguous\"}', 'hash-secret');

        INSERT INTO collector_coverage (collector_id, delivery_mode, coverage_status, last_success_at)
        VALUES
          ('apt', 'periodic', 'healthy', '2026-09-20T10:00:00Z'),
          ('projects', 'periodic', 'healthy', '2026-09-20T11:00:00Z'),
          ('mystery-v1-collector', 'periodic', 'healthy', '2026-09-20T13:00:00Z');

        INSERT INTO v2_events (occurred_at, recorded_at, event_type, category, subject, source, confidence, after_state, event_key)
        VALUES
          ('2026-09-20T10:00:00Z', '2026-09-20T10:00:00Z', 'core_state_discovered', 'system', 'system:os', 'statememory-v2-core', 'direct', '{}', 'v2-core-1'),
          ('2026-09-20T11:00:00Z', '2026-09-20T11:00:00Z', 'developer_descriptors_discovered', 'developer', 'alpha', 'statememory-v2-developer', 'direct', '{}', 'v2-dev-1'),
          ('2026-09-20T12:00:00Z', '2026-09-20T12:00:00Z', 'desktop_focus_changed', 'desktop', 'context:bjarki', 'statememory-v2-context', 'direct', '{}', 'v2-desk-1'),
          ('2026-09-20T13:00:00Z', '2026-09-20T13:00:00Z', 'unclassified_v2_event', 'mystery', 'mystery-v2', 'other-daemon', 'direct', '{}', 'v2-unk-1');

        INSERT INTO v2_states (state_type, subject, observed_at, state_json, state_hash, first_observed_at, last_changed_at, last_verified_at)
        VALUES
          ('core-os', 'os', '2026-09-20T10:00:00Z', '{\"distro\":\"kubuntu\"}', 'vh1', '2026-09-20T10:00:00Z', '2026-09-20T10:00:00Z', '2026-09-20T10:00:00Z'),
          ('developer-descriptors', 'alpha', '2026-09-20T11:00:00Z', '{\"project\":\"alpha\"}', 'vh2', '2026-09-20T11:00:00Z', '2026-09-20T11:00:00Z', '2026-09-20T11:00:00Z'),
          ('context-bjarki', 'desktop', '2026-09-20T12:00:00Z', '{\"profile\":{\"profile_id\":\"focus\"},\"health\":{\"status\":\"ok\"}}', 'vh3', '2026-09-20T12:00:00Z', '2026-09-20T12:00:00Z', '2026-09-20T12:00:00Z'),
          ('ai-models', 'ollama', '2026-09-20T12:15:00Z', '{\"models\":[]}', 'vh4', '2026-09-20T12:15:00Z', '2026-09-20T12:15:00Z', '2026-09-20T12:15:00Z'),
          ('gaming-platform', 'steam', '2026-09-20T12:30:00Z', '{\"installed\":true}', 'vh5', '2026-09-20T12:30:00Z', '2026-09-20T12:30:00Z', '2026-09-20T12:30:00Z'),
          ('custom-v2-state', 'ambiguous', '2026-09-20T13:00:00Z', '{\"secret\":\"nope\"}', 'vh6', '2026-09-20T13:00:00Z', '2026-09-20T13:00:00Z', '2026-09-20T13:00:00Z');

        INSERT INTO v2_collector_coverage (collector_id, coverage_status, observed_at)
        VALUES
          ('core-os', 'healthy', '2026-09-20T10:00:00Z'),
          ('developer-descriptors', 'healthy', '2026-09-20T11:00:00Z'),
          ('context-bjarki', 'healthy', '2026-09-20T12:00:00Z'),
          ('ai-ollama-installed', 'healthy', '2026-09-20T12:15:00Z'),
          ('gaming-steam', 'healthy', '2026-09-20T12:30:00Z'),
          ('mystery-v2-collector', 'healthy', '2026-09-20T13:00:00Z');

        INSERT INTO v2_checkpoints (id, checkpoint_id, checkpoint_type, subject, observed_at, status, success_source, v1_revision, v2_revision, evidence_json, evidence_hash)
        VALUES
          (1, 'cp-1', 'project', 'alpha', '2026-09-20T11:05:00Z', 'known_good', 'tests-passed', 1, 1, '{}', 'h-cp-1');
        ",
    )
    .unwrap();
    drop(conn);
    fs::set_permissions(db_path, fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn schema_v3_migrates_to_v4_idempotently_and_marks_ambiguous_unresolved() {
    let root = tempdir().unwrap();
    let db = root.path().join("state/statememory.db");
    create_legacy_v3_database(&db);

    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    // Run a second time to verify idempotent migration.
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();

    let conn = Connection::open(&db).unwrap();
    let v1_ver: i64 = conn
        .query_row("SELECT version FROM schema_version", [], |r| r.get(0))
        .unwrap();
    let v2_ver: i64 = conn
        .query_row("SELECT version FROM v2_schema_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v1_ver, SCHEMA_VERSION);
    assert_eq!(v2_ver, V2_EXTENSION_SCHEMA_VERSION);

    let event_attr = |key: &str| -> (String, String) {
        conn.query_row(
            "SELECT attribution_profile, attribution_status FROM events WHERE event_key = ?",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(
        event_attr("k-core-1"),
        ("core".to_owned(), "resolved".to_owned())
    );
    assert_eq!(
        event_attr("k-dev-1"),
        ("developer".to_owned(), "resolved".to_owned())
    );
    assert_eq!(
        event_attr("k-ai-1"),
        ("ai".to_owned(), "resolved".to_owned())
    );
    assert_eq!(
        event_attr("k-unk-1"),
        ("unknown".to_owned(), "unresolved".to_owned())
    );

    let v2_state_attr = |state_type: &str| -> (String, String) {
        conn.query_row(
            "SELECT attribution_profile, attribution_status FROM v2_states WHERE state_type = ?",
            [state_type],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(
        v2_state_attr("core-os"),
        ("core".to_owned(), "resolved".to_owned())
    );
    assert_eq!(
        v2_state_attr("developer-descriptors"),
        ("developer".to_owned(), "resolved".to_owned())
    );
    assert_eq!(
        v2_state_attr("context-bjarki"),
        ("personal-desktop".to_owned(), "resolved".to_owned())
    );
    assert_eq!(
        v2_state_attr("ai-models"),
        ("ai".to_owned(), "resolved".to_owned())
    );
    assert_eq!(
        v2_state_attr("gaming-platform"),
        ("gaming".to_owned(), "resolved".to_owned())
    );
    assert_eq!(
        v2_state_attr("custom-v2-state"),
        ("unknown".to_owned(), "unresolved".to_owned())
    );

    let cp_attr: (String, String) = conn
        .query_row(
            "SELECT attribution_profile, attribution_status FROM v2_checkpoints WHERE checkpoint_id = 'cp-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(cp_attr, ("developer".to_owned(), "resolved".to_owned()));
}

#[test]
fn read_only_legacy_v3_compatibility_does_not_mutate_database_and_hides_disabled() {
    let root = tempdir().unwrap();
    let db = root.path().join("state/statememory.db");
    create_legacy_v3_database(&db);
    let before_sha = file_sha256(&db);

    let v1_snap =
        build_current_snapshot_with_profiles(&db, "2026-09-20T14:00:00Z", Some(&[Profile::Core]))
            .unwrap();
    assert_eq!(v1_snap["states"]["projects"], json!([]));
    assert!(v1_snap["coverage"].get("apt").is_some());
    assert!(v1_snap["coverage"].get("projects").is_none());
    assert!(v1_snap["coverage"].get("mystery-v1-collector").is_none());
    assert_eq!(v1_snap["revision"], json!(1));

    let v2_snap =
        build_v2_snapshot_with_profiles(&db, "2026-09-20T14:00:00Z", Some(&[Profile::Core]))
            .unwrap();
    assert_eq!(v2_snap["profiles"], json!(["core"]));
    assert!(v2_snap["states"].get("core-os").is_some());
    assert!(v2_snap["states"].get("developer-descriptors").is_none());
    assert!(v2_snap["states"].get("context-bjarki").is_none());
    assert!(v2_snap["states"].get("custom-v2-state").is_none());
    assert_eq!(v2_snap["revision"], json!(1));

    let map = build_computer_map_with_options(
        &db,
        &ComputerMapOptions {
            domains: None,
            limit_per_collection: None,
            profiles: Some(vec![Profile::Core]),
        },
    )
    .unwrap();
    let domains = map["domains"].as_object().unwrap();
    assert_eq!(domains.len(), 1);
    assert!(domains.contains_key("core"));

    let h_sum = summarize_history_with_profiles(&db, Some(&[Profile::Core])).unwrap();
    assert_eq!(h_sum.total, 1);
    let h_events = list_events_with_profiles(&db, 50, Some(&[Profile::Core])).unwrap();
    assert_eq!(h_events.len(), 1);
    assert_eq!(h_events[0].subject, "curl");

    let v2_sum = summarize_v2_history_with_profiles(&db, Some(&[Profile::Core])).unwrap();
    assert_eq!(v2_sum.total, 1);

    let cfg = ObserverConfig {
        database_path: db.clone(),
        projects_root: root.path().join("Projects"),
        generated_root: root.path().join("Generated"),
        project_metadata_path: root.path().join("projects.json"),
        provenance: ProvenanceConfig::default(),
        profiles: vec![Profile::Core],
        profile_selection: ProfileSelection::Explicit(vec![Profile::Core]),
        first_run_notice_acknowledged: true,
        consented_profiles: Some(vec![Profile::Core]),
        historical_access_enabled: true,
        config_path: None,
        admitted_source_bytes: None,
        policy_revision: 1,
    };
    let unresolved = inspect_historical_evidence(&HistoricalAccessRequest {
        config: &cfg,
        scope: HistoricalScope::Unresolved,
        surface: HistoricalSurface::States,
        limit: 50,
        audit_log_path: None,
    })
    .unwrap();
    assert_eq!(unresolved["access_mode"], "explicit_historical");
    assert_eq!(unresolved["data"]["v1_states"].as_array().unwrap().len(), 1);
    assert_eq!(unresolved["data"]["v2_states"].as_array().unwrap().len(), 1);

    let after_sha = file_sha256(&db);
    assert_eq!(before_sha, after_sha);

    let conn = Connection::open(&db).unwrap();
    let v1_ver: i64 = conn
        .query_row("SELECT version FROM schema_version", [], |r| r.get(0))
        .unwrap();
    let v2_ver: i64 = conn
        .query_row("SELECT version FROM v2_schema_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v1_ver, 3);
    assert_eq!(v2_ver, 3);
}

#[test]
fn ordinary_visibility_filtering_enforced_across_all_surfaces_including_live_sock() {
    let root = tempdir().unwrap();
    let db = root.path().join("state/statememory.db");
    let projects = root.path().join("Projects");
    let generated = root.path().join("Generated");
    let config_path = root.path().join("config/observer.json");
    create_legacy_v3_database(&db);
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    provision_vault(&generated, Some(ALL_PROFILES), true).unwrap();

    // Also test AI-only vs PersonalDesktop separation and empty profiles in computer-map.
    let ai_only = build_computer_map_with_options(
        &db,
        &ComputerMapOptions {
            domains: None,
            limit_per_collection: None,
            profiles: Some(vec![Profile::Ai]),
        },
    )
    .unwrap();
    assert!(ai_only["domains"].get("ai").is_some());
    assert!(ai_only["domains"].get("desktop").is_none());
    assert!(ai_only["domains"]["ai"]["collections"]
        .get("context")
        .is_none());
    assert!(ai_only["domains"]["ai"]["collections"]
        .get("toolchain-summary")
        .is_none());

    let desktop_only = build_computer_map_with_options(
        &db,
        &ComputerMapOptions {
            domains: None,
            limit_per_collection: None,
            profiles: Some(vec![Profile::PersonalDesktop]),
        },
    )
    .unwrap();
    assert_eq!(desktop_only["domains"]["desktop"]["implemented"], true);
    assert!(desktop_only["domains"]["desktop"]["collections"]
        .get("context-bjarki")
        .is_some());
    assert!(desktop_only["domains"].get("ai").is_none());

    let empty_map = build_computer_map_with_options(
        &db,
        &ComputerMapOptions {
            domains: None,
            limit_per_collection: None,
            profiles: Some(Vec::new()),
        },
    )
    .unwrap();
    assert_eq!(empty_map["domains"], json!({}));

    // CLI surfaces under Core-only config.
    write_private_config(
        &config_path,
        &db,
        &projects,
        &generated,
        &["core"],
        &["core", "developer", "ai"],
        true,
    );

    let status_out = cli::execute(&[
        "status".to_owned(),
        "--config".to_owned(),
        config_path.to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert_eq!(status_out.value["coverage"]["v1_collectors"], json!(1));
    assert_eq!(status_out.value["coverage"]["v2_collectors"], json!(1));

    let inv_out = cli::execute(&[
        "inventory".to_owned(),
        "--config".to_owned(),
        config_path.to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert_eq!(
        inv_out.value["inventory"]["domains"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["core"]
    );

    let proj_refused = cli::execute(&[
        "project-diagnose".to_owned(),
        "--config".to_owned(),
        config_path.to_string_lossy().into_owned(),
        "--project".to_owned(),
        "alpha".to_owned(),
    ]);
    assert!(proj_refused.is_err());

    // Obsidian semantic rendering with [Core, Ai] must hide Developer toolchains & PersonalDesktop context.
    let sem = render_reconciliation_semantic_views_safely_with_profiles(
        &generated,
        &db,
        "2026-09-20T14:00:00Z",
        Some(&[Profile::Core, Profile::Ai]),
    );
    assert_eq!(sem.status, "healthy");
    let ai_md = fs::read_to_string(generated.join("Systems/AI OS Evidence.md")).unwrap();
    assert!(ai_md.contains("profile_disabled"));
    assert!(!ai_md.contains("developer-descriptors"));
    let base_text = fs::read_to_string(generated.join("Views/StateMemory.base")).unwrap();
    assert!(!base_text.contains("name: \"Projects\""));
    assert!(!base_text.contains("name: \"Runtimes\""));
    assert!(base_text.contains("name: \"AI OS\""));

    // Live socket publication filtering: only Core-visible events are published for Core-only config,
    // and Unresolved events remain hidden even when [Core, Developer] are enabled.
    let dev_event_id = record_event(
        &db,
        NewEvent {
            occurred_at: "2026-09-20T14:05:00Z",
            recorded_at: "2026-09-20T14:05:00Z",
            event_type: "project_state_changed",
            category: "project",
            subject: "alpha",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "alpha", "git": {"branch": "main", "head": "1234", "dirty": false}})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    let unresolved_event_id = record_event(
        &db,
        NewEvent {
            occurred_at: "2026-09-20T14:06:00Z",
            recorded_at: "2026-09-20T14:06:00Z",
            event_type: "project_discovered",
            category: "project",
            subject: "ambiguous-proj",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "ambiguous-proj"})),
            details: None,
            event_key: Some("explicit-unresolved-live"),
        },
    )
    .unwrap();
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "UPDATE events SET attribution_profile = 'unknown', attribution_status = 'unresolved' WHERE id = ?",
            [unresolved_event_id],
        )
        .unwrap();
    }

    let sock_dir = root.path().join("run");
    fs::create_dir_all(&sock_dir).unwrap();
    fs::set_permissions(&sock_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let sock_path = sock_dir.join("live.sock");
    let mut server = LiveEventServer::new(&sock_path);
    server.start().unwrap();
    let mut client = UnixStream::connect(&sock_path).unwrap();
    client
        .set_read_timeout(Some(Duration::from_millis(120)))
        .unwrap();
    for _ in 0..40 {
        if server.client_count() >= 1 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(server.client_count(), 1);

    // With Core only: neither Developer event nor Unresolved event may emit.
    publish_event_ids_with_profiles(
        &db,
        &[dev_event_id, unresolved_event_id],
        &server,
        Some(&[Profile::Core]),
    )
    .unwrap();
    thread::sleep(Duration::from_millis(40));
    let mut buf = [0u8; 4096];
    assert!(client.read(&mut buf).is_err());

    // With [Core, Developer]: Developer event emits, Unresolved stays hidden.
    publish_event_ids_with_profiles(
        &db,
        &[dev_event_id, unresolved_event_id],
        &server,
        Some(&[Profile::Core, Profile::Developer]),
    )
    .unwrap();
    thread::sleep(Duration::from_millis(40));
    let n = client.read(&mut buf).unwrap();
    let received = String::from_utf8_lossy(&buf[..n]).to_string();
    assert!(received.contains("alpha"));
    assert!(!received.contains("ambiguous-proj"));
    server.close();
}

#[test]
fn explicit_historical_inspect_policy_scoping_audit_and_immutability() {
    let root = tempdir().unwrap();
    let db = root.path().join("state/statememory.db");
    let projects = root.path().join("Projects");
    let generated = root.path().join("Generated");
    let config_disabled = root.path().join("config/disabled.json");
    let config_enabled = root.path().join("config/enabled.json");
    let audit_log = root.path().join("audit/historical.jsonl");
    create_legacy_v3_database(&db);
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    provision_vault(&generated, Some(&[Profile::Core]), true).unwrap();

    write_private_config(
        &config_disabled,
        &db,
        &projects,
        &generated,
        &["core"],
        &["core", "developer"],
        false,
    );
    write_private_config(
        &config_enabled,
        &db,
        &projects,
        &generated,
        &["core"],
        &["core", "developer"],
        true,
    );

    let db_sha_before = file_sha256(&db);
    let base_sha_before = file_sha256(&generated.join("Views/StateMemory.base"));

    // Denied when historical_access_enabled = false.
    let denied = cli::execute(&[
        "historical-inspect".to_owned(),
        "--config".to_owned(),
        config_disabled.to_string_lossy().into_owned(),
        "--scope".to_owned(),
        "developer".to_owned(),
    ]);
    assert!(matches!(
        denied.unwrap_err(),
        cli::CliError::HistoricalAccess(HistoricalAccessError::PolicyDisabled)
    ));
    let denied_flag = cli::execute(&[
        "history".to_owned(),
        "--config".to_owned(),
        config_disabled.to_string_lossy().into_owned(),
        "--summary".to_owned(),
        "--include-historical-disabled".to_owned(),
    ]);
    assert!(denied_flag.is_err());

    // Scoped historical developer states when enabled.
    let dev_states = cli::execute(&[
        "historical-inspect".to_owned(),
        "--config".to_owned(),
        config_enabled.to_string_lossy().into_owned(),
        "--scope".to_owned(),
        "developer".to_owned(),
        "--surface".to_owned(),
        "states".to_owned(),
        "--audit-log".to_owned(),
        audit_log.to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert_eq!(dev_states.value["access_mode"], "explicit_historical");
    assert_eq!(dev_states.value["retained_historical_evidence"], true);
    assert_eq!(
        dev_states.value["requested_scope"]["profiles"],
        json!(["developer"])
    );
    assert_eq!(
        dev_states.value["data"]["v2_states"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        dev_states.value["data"]["v2_states"][0]["state_type"],
        "developer-descriptors"
    );

    // Unresolved historical events inspection.
    let unresolved_events = cli::execute(&[
        "historical-inspect".to_owned(),
        "--config".to_owned(),
        config_enabled.to_string_lossy().into_owned(),
        "--unresolved".to_owned(),
        "--surface".to_owned(),
        "events".to_owned(),
    ])
    .unwrap();
    assert_eq!(
        unresolved_events.value["requested_scope"]["kind"],
        "unresolved"
    );
    assert_eq!(
        unresolved_events.value["data"]["events"][0]["subject"],
        "mystery-subj"
    );
    assert_eq!(
        unresolved_events.value["data"]["v2_events"][0]["subject"],
        "mystery-v2"
    );

    // All historical computer-map includes unresolved_records cleanly.
    let all_map = cli::execute(&[
        "historical-inspect".to_owned(),
        "--config".to_owned(),
        config_enabled.to_string_lossy().into_owned(),
        "--all".to_owned(),
        "--surface".to_owned(),
        "computer-map".to_owned(),
    ])
    .unwrap();
    assert!(all_map.value["data"]["unresolved_records"]["v2_states"]
        .as_array()
        .is_some());

    // Audit log is metadata-only (no state payload contents).
    let audit_text = fs::read_to_string(&audit_log).unwrap();
    assert!(audit_text.contains("\"access_mode\":\"explicit_historical\""));
    assert!(audit_text.contains("\"surface\":\"states\""));
    assert!(!audit_text.contains("/tmp/alpha"));
    assert!(!audit_text.contains("secret-x"));

    // Read-only: DB & vault untouched, no exports created.
    assert_eq!(file_sha256(&db), db_sha_before);
    assert_eq!(
        file_sha256(&generated.join("Views/StateMemory.base")),
        base_sha_before
    );
    assert!(!root.path().join("state/export/current-v1.json").exists());
}

#[test]
fn profile_disable_invalidates_stale_views_and_preserves_human_modified_with_conflict() {
    let root = tempdir().unwrap();
    let db = root.path().join("state/statememory.db");
    let projects = root.path().join("Projects");
    let generated = root.path().join("Generated");
    fs::create_dir_all(projects.join("demo")).unwrap();
    fs::write(projects.join("demo/Dockerfile"), "FROM rust:latest\n").unwrap();

    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    provision_vault(&generated, Some(ALL_PROFILES), true).unwrap();

    // Seed multi-profile DB state, exports, and generated views.
    put_observed_state(
        &db,
        "project",
        "demo",
        "2026-09-21T20:00:00Z",
        &json!({
            "name": "demo",
            "path": projects.join("demo").to_string_lossy(),
            "types": ["rust"],
            "git": {"is_repo": false, "branch": null, "head": null, "last_commit_at": null, "remote": null, "dirty": false}
        }),
    )
    .unwrap();
    record_event(
        &db,
        NewEvent {
            occurred_at: "2026-09-21T19:00:00Z",
            recorded_at: "2026-09-21T19:00:00Z",
            event_type: "software_installed",
            category: "software",
            subject: "git",
            source: "apt",
            observation_type: "reconstructed",
            confidence: "high",
            before_state: None,
            after_state: Some(&json!({"version": "2.40"})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    persist_periodic_scan_coverage(
        &db,
        &BTreeMap::from([(
            "projects".to_owned(),
            PeriodicCoverageInput {
                complete: true,
                status: Some("healthy".to_owned()),
            },
        )]),
        "2026-09-21T20:00:00Z",
    )
    .unwrap();
    record_project_checkpoint(
        &db,
        ProjectCheckpointRequest {
            project_id: "demo",
            observed_at: "2026-09-21T20:00:00Z",
            success_source: CheckpointSuccessSource::TestsPassed,
        },
    )
    .unwrap();
    put_v2_state(
        &db,
        "developer-descriptors",
        "demo",
        "2026-09-21T20:00:00Z",
        &json!({"project": "demo"}),
    )
    .unwrap();
    put_v2_coverage(
        &db,
        "developer-descriptors",
        "healthy",
        "2026-09-21T20:00:00Z",
        None,
    )
    .unwrap();
    put_v2_state(
        &db,
        "gaming-platform",
        "steam",
        "2026-09-21T20:00:00Z",
        &json!({"installed": true}),
    )
    .unwrap();
    put_v2_coverage(&db, "gaming-steam", "healthy", "2026-09-21T20:00:00Z", None).unwrap();
    put_v2_coverage(
        &db,
        "ai-ollama-installed",
        "healthy",
        "2026-09-21T20:00:00Z",
        None,
    )
    .unwrap();
    record_external_event(
        &db,
        NewExternalEvent {
            occurred_at: "2026-09-21T20:00:00Z",
            recorded_at: "2026-09-21T20:00:00Z",
            event_type: "bear_profile",
            category: "provenance",
            subject: "bear:profile",
            source: "bear",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"profile": "focus"})),
            details: None,
            source_event_id: "bear-prof-1",
        },
    )
    .unwrap();
    record_v2_event(
        &db,
        NewV2Event {
            occurred_at: "2026-09-21T20:00:00Z",
            recorded_at: "2026-09-21T20:00:00Z",
            event_type: "developer_descriptors_discovered",
            category: "developer",
            subject: "demo",
            source: "statememory-v2-developer",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"project": "demo"})),
            details: None,
        },
    )
    .unwrap();

    let v1_export = root.path().join("state/export/current-v1.json");
    let v2_export = root.path().join("state/export/current-v2.json");
    publish_current_snapshot_with_profiles(
        &db,
        &v1_export,
        "2026-09-21T20:00:00Z",
        Some(ALL_PROFILES),
    )
    .unwrap();
    publish_v2_snapshot_with_profiles(&db, &v2_export, "2026-09-21T20:00:00Z", Some(ALL_PROFILES))
        .unwrap();

    render_reconciliation_semantic_views_safely_with_profiles(
        &generated,
        &db,
        "2026-09-21T20:00:00Z",
        Some(ALL_PROFILES),
    );
    publish_manifest_file(
        &generated,
        Path::new("Projects/Details/demo.md"),
        b"# demo\n",
        "project:demo",
        "developer",
        "2026-09-21T20:00:00Z",
    )
    .unwrap();
    publish_manifest_file(
        &generated,
        Path::new("Projects/Dashboard.md"),
        b"# Projects\n",
        "project-dashboard",
        "developer",
        "2026-09-21T20:00:00Z",
    )
    .unwrap();
    assert!(generated.join("Systems/AI OS Evidence.md").exists());
    assert!(generated.join("Systems/Gaming Context.md").exists());
    assert!(generated.join("Projects/Details/demo.md").exists());

    // Human edits Generated/Projects/Dashboard.md after generation.
    let human_dashboard = "# Projects\n\n## Human Note\nKeep this manual note.\n";
    fs::write(generated.join("Projects/Dashboard.md"), human_dashboard).unwrap();

    // Downgrade active profile set to Core-only via reconcile.
    let cfg_core = ObserverConfig {
        database_path: db.clone(),
        projects_root: projects.clone(),
        generated_root: generated.clone(),
        project_metadata_path: root.path().join("projects.json"),
        provenance: ProvenanceConfig {
            nvm_enabled: false,
            uv_enabled: false,
            rustup_enabled: false,
            project_environments_enabled: false,
            project_descriptors: false,
            ..ProvenanceConfig::default()
        },
        profiles: vec![Profile::Core],
        profile_selection: ProfileSelection::Explicit(vec![Profile::Core]),
        first_run_notice_acknowledged: true,
        consented_profiles: Some(ALL_PROFILES.to_vec()),
        historical_access_enabled: true,
        config_path: None,
        admitted_source_bytes: None,
        policy_revision: 1,
    };

    let res_core = run_reconciliation_with_overrides(
        &db,
        &cfg_core,
        "2026-09-21T20:05:00Z",
        Some(""),
        None,
        None,
    )
    .unwrap();
    assert!(res_core.compatibility.is_disabled());
    assert!(res_core.developer.is_disabled());
    assert!(res_core.local_ai.is_disabled());
    assert!(res_core.gaming.is_disabled());

    // Unmodified disabled-profile generated views are removed.
    assert!(!generated.join("Projects/Details/demo.md").exists());
    assert!(!generated.join("Views/Projects.base").exists());
    assert!(!generated.join("Systems/AI OS Evidence.md").exists());
    assert!(!generated.join("Systems/Gaming Context.md").exists());

    // Human-modified Projects/Dashboard.md is preserved and surfaced as a privacy conflict.
    assert_eq!(
        fs::read_to_string(generated.join("Projects/Dashboard.md")).unwrap(),
        human_dashboard
    );
    assert!(res_core.privacy_conflicts.iter().any(|c| {
        c.relative_path == "Projects/Dashboard.md"
            && c.kind == ConflictKind::DisabledProfilePreservedInHumanFile
    }));
    let conflicts_json = res_core.to_json()["privacy_conflicts"]
        .as_array()
        .unwrap()
        .clone();
    assert!(conflicts_json.iter().any(|c| {
        c["relative_path"] == "Projects/Dashboard.md"
            && c["kind"] == "disabled_profile_preserved_in_human_file"
    }));

    // Exports & shared views are refreshed to Core-only.
    let v1_after: Value = serde_json::from_slice(&fs::read(&v1_export).unwrap()).unwrap();
    assert_eq!(v1_after["states"]["projects"], json!([]));
    assert!(v1_after["coverage"].get("projects").is_none());
    let v2_after: Value = serde_json::from_slice(&fs::read(&v2_export).unwrap()).unwrap();
    assert_eq!(v2_after["profiles"], json!(["core"]));
    assert!(v2_after["states"].get("developer-descriptors").is_none());
    assert!(v2_after["states"].get("gaming-platform").is_none());
    let base_after = fs::read_to_string(generated.join("Views/StateMemory.base")).unwrap();
    assert!(!base_after.contains("name: \"Projects\""));

    // Historical evidence remains retained in SQLite for explicit inspection.
    assert!(visible_v1_revision(&db, &[Profile::Core]).unwrap() > 0);
    assert!(visible_v2_revision(&db, &[Profile::Developer]).unwrap() > 0);

    // Disable ALL profiles (empty selection []) and reconcile again: Core views disappear too,
    // while human-modified Projects/Dashboard.md remains preserved with conflict warning.
    let cfg_empty = ObserverConfig {
        profiles: Vec::new(),
        profile_selection: ProfileSelection::Explicit(Vec::new()),
        policy_revision: 2,
        ..cfg_core
    };
    let res_empty = run_reconciliation_with_overrides(
        &db,
        &cfg_empty,
        "2026-09-21T20:10:00Z",
        Some(""),
        None,
        None,
    )
    .unwrap();
    assert!(!generated.join("Views/StateMemory.base").exists());
    assert!(!generated.join("Computer Map.canvas").exists());
    assert!(!generated.join("Daily/Today.md").exists());
    assert_eq!(
        fs::read_to_string(generated.join("Projects/Dashboard.md")).unwrap(),
        human_dashboard
    );
    assert!(res_empty.privacy_conflicts.iter().any(|c| {
        c.relative_path == "Projects/Dashboard.md"
            && c.kind == ConflictKind::DisabledProfilePreservedInHumanFile
    }));

    let v2_empty: Value = serde_json::from_slice(&fs::read(&v2_export).unwrap()).unwrap();
    assert_eq!(v2_empty["profiles"], json!([]));
    assert_eq!(v2_empty["states"], json!({}));
    assert_eq!(v2_empty["coverage"], json!({}));
}
