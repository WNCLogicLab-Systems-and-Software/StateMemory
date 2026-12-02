//! Deterministic constructor-to-run policy transitions using synthetic evidence only.
use serde_json::{json, Value};
use statememory::authorization::SharedPolicyState;
use statememory::config::load_observer_config;
use statememory::generated_manifest::publish_manifest_file;
use statememory::resident_observer::ResidentObserver;
use statememory::v2_snapshot::publish_v2_snapshot_with_profiles;
use statememory::v2_storage::{initialize_v2_extension, put_v2_state};
use std::fs;
use std::sync::{atomic::AtomicBool, Arc};
use tempfile::tempdir;

const AT: &str = "2026-11-01T12:00:00Z";
const CANARY: &str = "SYNTHETIC_03B02_STARTUP_CANARY";

fn assert_startup_transition(replacement: Option<Value>, malformed: bool, consumed: bool) {
    let root = tempdir().unwrap();
    let path = root.path().join("config.json");
    let config = json!({
        "database_path": root.path().join("state/statememory.db"),
        "projects_root": root.path().join("Projects"),
        "generated_root": root.path().join("Generated"),
        "project_metadata_path": root.path().join("projects.json"),
        "profiles": ["developer"],
        "first_run_notice_acknowledged": true,
        "consented_profiles": ["developer"],
        "provenance": {"nvm_enabled": false, "uv_enabled": false,
            "rustup_enabled": false, "project_environments_enabled": false,
            "project_descriptors": false}
    });
    fs::create_dir(root.path().join("Projects")).unwrap();
    fs::write(&path, config.to_string()).unwrap();
    let cfg = load_observer_config(Some(&path), None, None, None, None).unwrap();
    statememory::storage::initialize_database(&cfg.database_path).unwrap();
    initialize_v2_extension(&cfg.database_path).unwrap();
    put_v2_state(
        &cfg.database_path,
        "developer-descriptors",
        CANARY,
        AT,
        &json!({"project": CANARY}),
    )
    .unwrap();
    let export = cfg.export_root().join("current-v2.json");
    publish_v2_snapshot_with_profiles(&cfg.database_path, &export, AT, Some(&cfg.profiles))
        .unwrap();
    let view = std::path::Path::new("Projects/Details/synthetic.md");
    publish_manifest_file(
        &cfg.generated_root,
        view,
        CANARY.as_bytes(),
        "synthetic",
        "developer",
        AT,
    )
    .unwrap();
    assert!(fs::read_to_string(&export).unwrap().contains(CANARY));
    let policy = Arc::new(SharedPolicyState::new(cfg.clone(), false, None, None, None).unwrap());
    let mut observer = ResidentObserver::new_with_policy(policy.clone(), 0);
    // The observer has already cached the admitted developer configuration.
    if malformed {
        fs::write(&path, "{ malformed synthetic policy").unwrap();
    } else if let Some(profiles) = replacement {
        let mut next = config;
        next["profiles"] = profiles;
        fs::write(&path, next.to_string()).unwrap();
    } else {
        fs::remove_file(&path).unwrap();
    }
    if consumed {
        policy.reload_if_changed();
    }
    if !path.exists() {
        let denied = policy.current_config();
        assert_eq!(
            denied.database_path, cfg.database_path,
            "missing admitted policy cannot redirect database access to defaults"
        );
        assert_eq!(denied.projects_root, cfg.projects_root);
        assert_eq!(denied.generated_root, cfg.generated_root);
        assert!(
            denied.profiles.is_empty(),
            "missing admitted policy cannot restore default Core collection"
        );
        assert!(policy.authorized_snapshot().is_err());
    }
    // A stopped observer still must apply the current visibility policy before returning.
    observer.run(&AtomicBool::new(true), None).unwrap();
    assert!(!fs::read_to_string(&export).unwrap().contains(CANARY));
    assert!(!cfg.generated_root.join(view).exists());
    let conn = rusqlite::Connection::open(&cfg.database_path).unwrap();
    let retained: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM v2_states WHERE subject=?",
            [CANARY],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        retained, 1,
        "startup invalidation must retain historical evidence"
    );
    assert!(policy.authorized_snapshot().is_err() || policy.current_config().profiles.is_empty());
}

#[test]
fn startup_reduced_policy_after_constructor_is_admitted_before_stop() {
    assert_startup_transition(Some(json!([])), false, false);
}
#[test]
fn startup_consumed_reduced_policy_after_constructor_is_admitted_before_stop() {
    assert_startup_transition(Some(json!([])), false, true);
}
#[test]
fn startup_malformed_policy_invalidates_before_stop() {
    assert_startup_transition(None, true, true);
}
#[test]
fn startup_missing_policy_invalidates_before_stop() {
    assert_startup_transition(None, false, true);
}
