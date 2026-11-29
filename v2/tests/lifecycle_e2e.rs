use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use statememory::config::{
    enforce_privacy_consent, profiles_from_json, ObserverConfig, ProvenanceConfig,
};
use statememory::control_server::{send_control_command, ControlServer};
use statememory::database_lock::{acquire_resident_lock, DatabaseLockError};
use statememory::doctor::{backup_database, restore_database};
use statememory::generated_cleanup::safe_purge_generated_directory;
use statememory::profile::{Profile, DEFAULT_PROFILES};
use statememory::reconcile::run_reconciliation;
use statememory::storage::{initialize_database, record_event, NewEvent};
use statememory::v2_storage::{
    initialize_v2_extension, list_all_v2_states, record_v2_event, NewV2Event,
    V2_EXTENSION_SCHEMA_VERSION,
};
use statememory::vault_provision::provision_vault;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tempfile::tempdir;

#[test]
fn test_seventeen_step_lifecycle_qualification() {
    // =========================================================================
    // Step 1: Fresh Install / Setup
    // =========================================================================
    let sandbox = tempdir().expect("create sandbox tempdir");
    let root = sandbox.path();
    let db_path = root.join("data/statememory.db");
    let projects_root = root.join("projects");
    let vault_root = root.join("vault");
    let generated_root = vault_root.join("Generated");
    let config_path = root.join("config.json");
    let runtime_dir = root.join("run");

    fs::create_dir_all(db_path.parent().unwrap()).unwrap();
    fs::create_dir_all(&projects_root).unwrap();
    fs::create_dir_all(&generated_root).unwrap();
    fs::create_dir_all(&runtime_dir).unwrap();

    assert!(!db_path.exists(), "database must not exist before setup");
    assert!(!config_path.exists(), "config must not exist before setup");

    // =========================================================================
    // Step 2: Privacy Consent Requirement
    // =========================================================================
    let mut config = ObserverConfig {
        database_path: db_path.clone(),
        projects_root: projects_root.clone(),
        generated_root: generated_root.clone(),
        project_metadata_path: root.join("projects.json"),
        provenance: ProvenanceConfig::default(),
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

    // Consent required when non-core profiles are selected and not acknowledged
    let consent_err = enforce_privacy_consent(&config, false);
    assert!(
        consent_err.is_err(),
        "enforce_privacy_consent must reject non-core profiles without consent"
    );

    // Passing CLI acknowledgement flag satisfies the requirement
    assert!(
        enforce_privacy_consent(&config, true).is_ok(),
        "enforce_privacy_consent must succeed when cli_acknowledged is true"
    );

    // Storing acknowledgement bound to the configured scope satisfies requirement
    config.first_run_notice_acknowledged = true;
    config.consented_profiles = Some(statememory::profile::ALL_PROFILES.to_vec());
    assert!(
        enforce_privacy_consent(&config, false).is_ok(),
        "enforce_privacy_consent must succeed once consented_profiles covers configured profiles"
    );

    // =========================================================================
    // Step 3: Profile Configuration
    // =========================================================================
    // Missing profile configuration defaults strictly to Core only
    let empty_json = None;
    let def_profiles = profiles_from_json(empty_json).expect("parse empty profile");
    assert_eq!(
        def_profiles, DEFAULT_PROFILES,
        "default profile list must be Core only"
    );

    // Explicit empty array must remain empty (zero collection)
    let empty_arr = json!([]);
    let empty_profiles = profiles_from_json(Some(&empty_arr)).expect("parse empty array");
    assert!(
        empty_profiles.is_empty(),
        "empty profile array must remain empty"
    );

    // Configure all profiles
    let full_profiles_json = json!(["core", "developer", "gaming", "ai"]);
    let configured_profiles =
        profiles_from_json(Some(&full_profiles_json)).expect("parse configured profiles");
    assert_eq!(configured_profiles.len(), 4);
    config.profiles = configured_profiles;

    // =========================================================================
    // Step 4: Initial Observation
    // =========================================================================
    initialize_database(&db_path).expect("initialize v1 database");
    initialize_v2_extension(&db_path).expect("initialize v2 extension");

    // Create a synthetic sample project
    let sample_proj = projects_root.join("demo-app");
    fs::create_dir_all(&sample_proj).unwrap();
    fs::write(sample_proj.join("package.json"), r#"{"name": "demo-app"}"#).unwrap();

    let obs = NewEvent {
        occurred_at: "2026-11-26T20:00:00Z",
        recorded_at: "2026-11-26T20:00:00Z",
        event_type: "os_snapshot",
        category: "os",
        subject: "test-host",
        source: "lifecycle-test",
        observation_type: "poll",
        confidence: "high",
        before_state: None,
        after_state: Some(&json!({"kernel": "6.8.0-test"})),
        details: Some(&json!({"arch": "x86_64"})),
        event_key: None,
    };
    record_event(&db_path, obs).expect("record v1 event");

    let event = NewV2Event {
        occurred_at: "2026-11-26T20:00:00Z",
        recorded_at: "2026-11-26T20:00:00Z",
        event_type: "project_discovered",
        category: "developer_project",
        subject: "demo-app",
        source: "lifecycle-test",
        confidence: "high",
        before_state: None,
        after_state: Some(&json!({"name": "demo-app", "status": "active"})),
        details: Some(&json!({"framework": "node"})),
    };
    record_v2_event(&db_path, event).expect("record v2 event");

    statememory::v2_storage::put_v2_state(
        &db_path,
        "developer_project",
        "demo-app",
        "2026-11-26T20:00:00Z",
        &json!({"name": "demo-app", "status": "active"}),
    )
    .expect("put v2 state");

    let states = list_all_v2_states(&db_path).expect("list v2 states");
    assert!(
        !states.is_empty(),
        "database should contain observed states"
    );

    // =========================================================================
    // Step 5: Vault Provisioning with Manifest
    // =========================================================================
    let provision_res = provision_vault(&vault_root, Some(&config.profiles), false)
        .expect("provision vault structure");
    assert_eq!(provision_res.status, "success");

    let manifest_path = generated_root.join(".statememory-manifest.json");
    assert!(
        manifest_path.exists(),
        "manifest file must be written during provisioning"
    );

    // Verify bases and canvases exist and are recorded in manifest
    let manifest_content: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    assert_eq!(manifest_content["manifest_version"], 1);
    assert!(manifest_content["generator"]
        .as_str()
        .unwrap()
        .contains("statememory"));
    assert!(manifest_content["files"]
        .get("Views/StateMemory.base")
        .is_some());
    assert!(manifest_content["files"]
        .get("Computer Map.canvas")
        .is_some());
    assert!(manifest_content["files"].get("Start Here.md").is_some());

    // =========================================================================
    // Step 6: Resident Operation Startup
    // =========================================================================
    let resident_lock = acquire_resident_lock(&db_path).expect("acquire resident lock");

    // Second lock attempt must fail
    let second_lock_res = acquire_resident_lock(&db_path);
    assert!(
        matches!(
            second_lock_res,
            Err(DatabaseLockError::ResidentAlreadyRunning(_))
        ),
        "concurrent resident lock must fail with ResidentAlreadyRunning"
    );

    // Start control socket server
    let sock_path = runtime_dir.join("control.sock");
    let paused_flag = Arc::new(AtomicBool::new(false));
    let mut control_server = ControlServer::new(sock_path.clone(), Arc::clone(&paused_flag));
    control_server.start().expect("start control server");
    assert!(sock_path.exists(), "control socket must exist on disk");

    // =========================================================================
    // Step 7: Scheduled Reconcile
    // =========================================================================
    let reconcile_res = run_reconciliation(&db_path, &config, "2026-11-26T20:05:00Z", None)
        .expect("run reconciliation");
    assert!(
        reconcile_res.v2_snapshot.is_healthy(),
        "reconciliation v2_snapshot must be healthy"
    );
    let snapshot_file = config.export_root().join("current-v2.json");
    assert!(
        snapshot_file.exists(),
        "snapshot current-v2.json must exist"
    );

    // =========================================================================
    // Step 8: Pause via Control Socket
    // =========================================================================
    let pause_reply =
        send_control_command(&sock_path, "pause").expect("send pause command to socket");
    assert_eq!(pause_reply["status"], "ok");
    assert_eq!(pause_reply["paused"], true);

    let status_reply =
        send_control_command(&sock_path, "status").expect("query status from socket");
    assert_eq!(status_reply["paused"], true);

    // =========================================================================
    // Step 9: Resume via Control Socket
    // =========================================================================
    let resume_reply =
        send_control_command(&sock_path, "resume").expect("send resume command to socket");
    assert_eq!(resume_reply["status"], "ok");
    assert_eq!(resume_reply["paused"], false);

    let status_reply2 =
        send_control_command(&sock_path, "status").expect("query status from socket");
    assert_eq!(status_reply2["paused"], false);

    // Stop control server and drop resident lock for maintenance steps
    control_server.close();
    drop(resident_lock);

    // =========================================================================
    // Step 10: Backup via VACUUM INTO
    // =========================================================================
    let backup_dir = root.join("backups");
    let backup_file = backup_dir.join("statememory-backup.db");
    let backup_res = backup_database(&db_path, &backup_file, false).expect("backup database");
    assert_eq!(backup_res["status"], "success");
    assert_eq!(backup_res["integrity"], "ok");
    assert!(backup_file.exists(), "backup database file must exist");

    // =========================================================================
    // Step 11: Restore to Separate Instance with Sidecar Cleanup and fsync
    // =========================================================================
    let restore_target = root.join("restored/statememory.db");
    let restore_res =
        restore_database(&backup_file, &restore_target, false).expect("restore database");
    assert_eq!(restore_res["status"], "success");
    assert!(restore_target.exists(), "restored database must exist");

    // Verify restored database integrity and data matches
    let source_states = list_all_v2_states(&db_path).expect("list source states");
    let restored_states = list_all_v2_states(&restore_target).expect("list restored states");
    assert!(!source_states.is_empty(), "source states must not be empty");
    assert_eq!(
        restored_states, source_states,
        "restored database must contain identical state records to source at backup time"
    );

    // =========================================================================
    // Step 12: Schema Upgrade Verification
    // =========================================================================
    let v1_only_db = root.join("v1_only.db");
    initialize_database(&v1_only_db).expect("create v1 database");
    record_event(
        &v1_only_db,
        NewEvent {
            occurred_at: "2026-11-26T20:10:00Z",
            recorded_at: "2026-11-26T20:10:00Z",
            event_type: "v1_test_event",
            category: "memory",
            subject: "test-host",
            source: "v1-source",
            observation_type: "poll",
            confidence: "high",
            before_state: None,
            after_state: Some(&json!({"total_mb": 16384})),
            details: None,
            event_key: None,
        },
    )
    .expect("record v1 event in pure v1 db");

    // Run V2 schema upgrade on v1 database
    initialize_v2_extension(&v1_only_db).expect("upgrade database to v2 extension");
    let conn = Connection::open_with_flags(&v1_only_db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let schema_ver: i64 = conn
        .query_row("SELECT version FROM v2_schema_version LIMIT 1", [], |r| {
            r.get(0)
        })
        .expect("get v2 schema version");
    assert_eq!(
        schema_ver, V2_EXTENSION_SCHEMA_VERSION,
        "upgraded database must report current V2 schema version"
    );

    // V1 events must remain readable
    let event_count: i64 = conn
        .query_row("SELECT count(*) FROM events;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(event_count, 1, "v1 event must be preserved across upgrade");
    drop(conn);

    // =========================================================================
    // Step 13: Daemon Restart Recovery
    // =========================================================================
    {
        // Start resident daemon session 1
        let lock1 = acquire_resident_lock(&db_path).expect("restart recovery: lock 1");
        drop(lock1); // Daemon terminates cleanly
    }
    {
        // Re-acquire immediately without error or hang
        let lock2 = acquire_resident_lock(&db_path).expect("restart recovery: lock 2");
        drop(lock2);
    }

    // =========================================================================
    // Step 14: Uninstall Preserving Data
    // =========================================================================
    // Simulate uninstall: remove runtime control socket and configuration file
    if sock_path.exists() {
        let _ = fs::remove_file(&sock_path);
    }
    if config_path.exists() {
        let _ = fs::remove_file(&config_path);
    }

    // Verify database and vault data remain intact
    assert!(db_path.exists(), "database must persist after uninstall");
    assert!(generated_root.exists(), "vault generated root must persist");

    // =========================================================================
    // Step 15: Reinstall with Existing History
    // =========================================================================
    // New installation reconnects to existing database
    let reinstalled_states = list_all_v2_states(&db_path).expect("query existing history");
    assert_eq!(
        reinstalled_states, source_states,
        "reinstallation must preserve all historical state records"
    );

    // =========================================================================
    // Step 16: Explicit Purge with Manifest Protection
    // =========================================================================
    // 1. Add an unmanifested human note
    let human_note = generated_root.join("HumanResearch.md");
    fs::write(
        &human_note,
        "# Human Notes\n\nAuthored by engineer directly in Obsidian.",
    )
    .unwrap();

    // 2. Modify one generated note so its hash no longer matches the manifest
    let start_here_path = generated_root.join("Start Here.md");
    let mut start_content = fs::read_to_string(&start_here_path).unwrap();
    start_content.push_str("\n\n<!-- Custom human annotation appended -->\n");
    fs::write(&start_here_path, start_content).unwrap();

    // 3. Run safe purge
    let _purged_files = safe_purge_generated_directory(&generated_root).expect("run safe purge");

    // Verify unmodified generated files were purged
    assert!(
        !generated_root.join("Computer Map.canvas").exists(),
        "unmodified generated canvas should be purged"
    );
    assert!(
        !generated_root.join("Views/StateMemory.base").exists(),
        "unmodified generated base should be purged"
    );

    // Verify human note and modified generated note were strictly preserved
    assert!(
        human_note.exists(),
        "human notes must NEVER be deleted during purge"
    );
    assert!(
        start_here_path.exists(),
        "human-modified generated note must be preserved because sha256 changed"
    );

    // =========================================================================
    // Step 17: Verify Sandbox Isolation and Production Safeguards
    // =========================================================================
    // Verify all test paths reside strictly within the temporary sandbox directory
    assert!(
        db_path.starts_with(root),
        "database must reside within test sandbox"
    );
    assert!(
        restore_target.starts_with(root),
        "restore target must reside within test sandbox"
    );
    assert!(
        backup_file.starts_with(root),
        "backup file must reside within test sandbox"
    );
    assert!(
        generated_root.starts_with(root),
        "generated root must reside within test sandbox"
    );

    // Verify assert_dev_isolation allows sandbox paths and rejects production path
    std::env::set_var("STATEMEMORY_DEV", "1");
    let prod_path = PathBuf::from(std::env::var_os("HOME").expect("HOME must be set"))
        .join(".local/state/logiclab/statememory/statememory.db");
    assert!(
        statememory::config::is_production_path(&prod_path),
        "must detect production DB as production"
    );
    assert!(
        !statememory::config::is_production_path(&db_path),
        "sandbox DB must not be identified as production"
    );
    assert!(statememory::config::assert_dev_isolation(&db_path).is_ok());
    assert!(statememory::config::assert_dev_isolation(&restore_target).is_ok());
    assert!(statememory::config::assert_dev_isolation(&generated_root).is_ok());
    assert!(
        statememory::config::assert_dev_isolation(&prod_path).is_err(),
        "assert_dev_isolation must strictly reject production database path"
    );
}
