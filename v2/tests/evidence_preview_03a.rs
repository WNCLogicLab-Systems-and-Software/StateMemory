//! Executable-level ordinary evidence query tests; synthetic state only.
use rusqlite::Connection;
use serde_json::{json, Value};
use statememory::profile::Profile;
use statememory::storage::initialize_database;
use statememory::v2_storage::{initialize_v2_extension, put_v2_coverage, put_v2_state};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

const STAMP: &str = "2026-09-20T20:00:00Z";
const HIDDEN: &str = "synthetic-disabled-canary";

fn write_policy(root: &Path, profiles: &[&str], consented: &[&str]) {
    fs::write(
        root.join("config.json"),
        json!({
            "database_path": root.join("state.db"),
            "generated_root": root.join("Generated"),
            "profiles": profiles,
            "first_run_notice_acknowledged": true,
            "consented_profiles": consented,
            "historical_access_enabled": true,
        })
        .to_string(),
    )
    .unwrap();
}

fn invoke(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_statememoryd"))
        .env_clear()
        .env("HOME", root)
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .current_dir(root)
        .args(["evidence-preview", "--config", "config.json"])
        .args(args)
        .output()
        .unwrap()
}

fn allowed(root: &Path, args: &[&str], profiles: &[Profile]) -> Value {
    let output = invoke(root, args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    assert!(output.stdout.len() <= statememory::evidence_protocol::MAX_EVIDENCE_BYTES);
    let value = serde_json::from_slice(&output.stdout).unwrap();
    statememory::evidence_protocol::validate_evidence_preview(&value, profiles).unwrap();
    value
}

fn denied(root: &Path, args: &[&str]) {
    let output = invoke(root, args);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains(HIDDEN));
}

fn seed(root: &Path) {
    let db = root.join("state.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    put_v2_state(
        &db,
        "core-os",
        "system:os",
        STAMP,
        &json!({"kernel_release": "synthetic-kernel"}),
    )
    .unwrap();
    put_v2_state(
        &db,
        "developer-descriptors",
        "project:synthetic",
        STAMP,
        &json!({"name": HIDDEN}),
    )
    .unwrap();
    put_v2_coverage(&db, "core-os", "healthy", STAMP, None).unwrap();
    put_v2_coverage(
        &db,
        "developer-descriptors",
        "unavailable",
        STAMP,
        Some(HIDDEN),
    )
    .unwrap();
    let connection = Connection::open(&db).unwrap();
    connection
        .execute(
            "UPDATE v2_states SET last_changed_at = NULL WHERE state_type = 'core-os'",
            [],
        )
        .unwrap();
}

#[test]
fn evidence_preview_cli_enforces_scope_and_preserves_database() {
    let root = tempdir().unwrap();
    seed(root.path());
    write_policy(root.path(), &["core"], &["core", "developer"]);
    let db = root.path().join("state.db");
    let before = fs::read(&db).unwrap();
    let config_before = fs::read(root.path().join("config.json")).unwrap();
    let core = allowed(root.path(), &[], &[Profile::Core]);
    assert_eq!(core["states"].as_array().unwrap().len(), 1);
    assert_eq!(core["coverage"].as_array().unwrap().len(), 1);
    assert_eq!(
        core["states"][0]["last_changed_at"],
        json!({"value": null, "basis": "unknown"})
    );
    assert!(!core.to_string().contains(HIDDEN));
    denied(root.path(), &["--profile", "developer"]);
    denied(root.path(), &["--include-historical-disabled"]);
    denied(root.path(), &["--acknowledge-privacy"]);
    denied(root.path(), &["--database", "alternate.db"]);
    let empty = allowed(root.path(), &["--profile", ""], &[]);
    assert_eq!(empty["states"], json!([]));
    assert_eq!(empty["coverage"], json!([]));
    assert_eq!(fs::read(&db).unwrap(), before);
    assert_eq!(
        fs::read(root.path().join("config.json")).unwrap(),
        config_before
    );
    assert!(!root.path().join("Generated").exists());
    assert!(!root.path().join("alternate.db").exists());
    write_policy(root.path(), &["core", "developer"], &["core", "developer"]);
    let both = allowed(root.path(), &[], &[Profile::Core, Profile::Developer]);
    assert!(both.to_string().contains(HIDDEN));
    assert_eq!(both["states"].as_array().unwrap().len(), 2);
    let mut narrowed = allowed(root.path(), &["--profile", "core"], &[Profile::Core]);
    narrowed["generated_at"] = core["generated_at"].clone();
    assert_eq!(narrowed, core);
    write_policy(root.path(), &[], &[]);
    assert_eq!(allowed(root.path(), &[], &[])["states"], json!([]));
    denied(root.path(), &["--profile", "core"]);
    assert_eq!(fs::read(db).unwrap(), before);
}

#[test]
fn evidence_preview_cli_rejects_unconsented_invalid_and_missing_policy() {
    let root = tempdir().unwrap();
    seed(root.path());
    denied(root.path(), &[]);
    write_policy(root.path(), &["developer"], &["core"]);
    denied(root.path(), &[]);
    fs::write(root.path().join("config.json"), "{").unwrap();
    denied(root.path(), &[]);
    write_policy(root.path(), &["not-a-profile"], &["core"]);
    denied(root.path(), &[]);
    assert!(!root.path().join("Generated").exists());
}

#[test]
fn evidence_preview_cli_rejects_missing_legacy_and_malformed_visible_evidence() {
    let root = tempdir().unwrap();
    write_policy(root.path(), &["core"], &["core"]);
    denied(root.path(), &[]);
    let db = root.path().join("state.db");
    assert!(!db.exists());
    initialize_database(&db).unwrap();
    let before = fs::read(&db).unwrap();
    denied(root.path(), &[]);
    assert_eq!(fs::read(&db).unwrap(), before);
    seed(root.path());
    let connection = Connection::open(&db).unwrap();
    connection
        .execute("UPDATE v2_schema_version SET version = 3", [])
        .unwrap();
    let legacy = fs::read(&db).unwrap();
    denied(root.path(), &[]);
    assert_eq!(fs::read(&db).unwrap(), legacy);
    connection
        .execute("UPDATE v2_schema_version SET version = 4", [])
        .unwrap();
    connection
        .execute(
            "UPDATE v2_states SET state_json = ? WHERE state_type = 'developer-descriptors'",
            [HIDDEN],
        )
        .unwrap();
    // Disabled malformed payload is never parsed; visible malformed payload fails closed.
    allowed(root.path(), &[], &[Profile::Core]);
    connection
        .execute(
            "UPDATE v2_states SET state_json = ? WHERE state_type = 'core-os'",
            [HIDDEN],
        )
        .unwrap();
    drop(connection);
    let before = fs::read(&db).unwrap();
    denied(root.path(), &[]);
    assert_eq!(fs::read(db).unwrap(), before);
    assert!(!root.path().join("Generated").exists());
}

#[test]
fn evidence_preview_cli_rejects_protected_database_path() {
    let root = tempdir().unwrap();
    write_policy(root.path(), &["core"], &["core"]);
    let config_path = root.path().join("config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
    let protected = root
        .path()
        .join(".local/state/logiclab/statememory/statememory.db");
    config["database_path"] = json!(protected);
    fs::write(&config_path, config.to_string()).unwrap();
    denied(root.path(), &[]);
    assert!(!protected.exists());
    assert!(!root.path().join("Generated").exists());
}
