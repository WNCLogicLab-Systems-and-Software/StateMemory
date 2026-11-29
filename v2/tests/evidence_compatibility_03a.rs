//! Cross-interface Developer Preview qualification with synthetic evidence only.
use rusqlite::Connection;
use serde_json::{json, Value};
use statememory::evidence_protocol::{build_evidence_preview, validate_evidence_preview};
use statememory::profile::Profile;
use statememory::storage::initialize_database;
use statememory::v2_storage::{
    initialize_v2_extension, put_v2_coverage, put_v2_state, read_scoped_v2_evidence,
};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

const FIRST: &str = "2026-09-20T19:00:00Z";
const ATTEMPT: &str = "2026-09-20T20:00:00Z";
const GENERATED: &str = "2026-09-20T21:00:00Z";
const CORE: &[Profile] = &[Profile::Core];
const HIDDEN: &str = "synthetic-private-evidence-canary";

fn seed(root: &Path) {
    let db = root.join("state.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    put_v2_state(
        &db,
        "core-os",
        "system:os",
        FIRST,
        &json!({"kernel_release": "synthetic"}),
    )
    .unwrap();
    put_v2_coverage(&db, "core-os", "healthy", FIRST, None).unwrap();
    put_v2_coverage(
        &db,
        "core-os",
        "unavailable",
        ATTEMPT,
        Some("synthetic-unavailable"),
    )
    .unwrap();
    put_v2_coverage(&db, "core-storage", "healthy", ATTEMPT, None).unwrap();
    let connection = Connection::open(&db).unwrap();
    connection.execute("UPDATE v2_states SET first_observed_at = NULL, last_changed_at = NULL WHERE state_type = 'core-os'", []).unwrap();
    fs::write(
        root.join("config.json"),
        json!({
            "database_path": db,
            "generated_root": root.join("Generated"),
            "profiles": ["core"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core"],
            "historical_access_enabled": false
        })
        .to_string(),
    )
    .unwrap();
}

fn preview(root: &Path) -> Value {
    build_evidence_preview(
        read_scoped_v2_evidence(&root.join("state.db"), CORE).unwrap(),
        CORE,
        GENERATED,
    )
    .unwrap()
}

fn cli_preview(root: &Path) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_statememoryd"))
        .env_clear()
        .env("HOME", root)
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .current_dir(root)
        .args(["evidence-preview", "--config", "config.json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    assert!(output.stdout.len() <= statememory::evidence_protocol::MAX_EVIDENCE_BYTES);
    let mut value: Value = serde_json::from_slice(&output.stdout).unwrap();
    validate_evidence_preview(&value, CORE).unwrap();
    // These historical fixture clocks precede both generation instants; no
    // chronological classification changes when normalizing the envelope clock.
    value["generated_at"] = json!(GENERATED);
    validate_evidence_preview(&value, CORE).unwrap();
    value
}

#[test]
fn evidence_compatibility_fixed_fixture_and_coverage_semantics() {
    let root = tempdir().unwrap();
    seed(root.path());
    let expected = json!({
        "protocol": "logiclab-statememory-evidence", "schema_version": 1,
        "generated_at": GENERATED, "access_mode": "ordinary", "profiles": ["core"],
        "exporter": {"engine_version": statememory::BUILD_INFO.version, "build_id": null},
        "states": [{
            "state_type": "core-os", "subject": "system:os", "profile": "core",
            "kind": "unknown", "producer_id": null, "producer_build_id": null,
            "observed_at": {"value": FIRST, "basis": "legacy_unqualified"},
            "first_observed_at": {"value": null, "basis": "unknown"},
            "last_changed_at": {"value": null, "basis": "unknown"},
            "last_verified_at": {"value": FIRST, "basis": "legacy_unqualified"},
            "chronology": "unknown", "state": {"kernel_release": "synthetic"}
        }],
        "coverage": [
            {"collector_id": "core-os", "profile": "core", "coverage_status": "unavailable",
             "reason_code": "synthetic-unavailable", "chronology": "unknown",
             "observed_at": {"value": ATTEMPT, "basis": "legacy_unqualified"},
             "last_success_at": {"value": FIRST, "basis": "legacy_unqualified"},
             "last_attempt_at": {"value": ATTEMPT, "basis": "legacy_unqualified"}},
            {"collector_id": "core-storage", "profile": "core", "coverage_status": "healthy",
             "reason_code": null, "chronology": "unknown",
             "observed_at": {"value": ATTEMPT, "basis": "legacy_unqualified"},
             "last_success_at": {"value": ATTEMPT, "basis": "legacy_unqualified"},
             "last_attempt_at": {"value": ATTEMPT, "basis": "legacy_unqualified"}}
        ]
    });
    assert_eq!(preview(root.path()), expected);
    assert_eq!(cli_preview(root.path()), expected);
    // Healthy empty storage coverage is not equivalent to missing hardware coverage.
    assert!(expected["coverage"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["collector_id"] != "core-hardware"));
}

#[test]
fn evidence_compatibility_hidden_rows_do_not_change_complete_output() {
    let clean = tempdir().unwrap();
    let hidden = tempdir().unwrap();
    seed(clean.path());
    seed(hidden.path());
    let db = hidden.path().join("state.db");
    for (state_type, subject) in [
        ("developer-descriptors", "project:disabled"),
        ("core-os", "system:unresolved"),
        ("developer-descriptors", "project:conflicting"),
    ] {
        put_v2_state(&db, state_type, subject, ATTEMPT, &json!({"name": HIDDEN})).unwrap();
    }
    put_v2_coverage(
        &db,
        "developer-descriptors",
        "unavailable",
        ATTEMPT,
        Some(HIDDEN),
    )
    .unwrap();
    let connection = Connection::open(&db).unwrap();
    connection.execute("UPDATE v2_states SET attribution_status = 'unresolved', attribution_profile = 'unknown', state_json = ? WHERE subject = 'system:unresolved'", [HIDDEN]).unwrap();
    connection.execute("UPDATE v2_states SET attribution_profile = 'core', state_json = ? WHERE subject = 'project:conflicting'", [HIDDEN]).unwrap();
    connection
        .execute(
            "UPDATE v2_states SET state_json = ? WHERE subject = 'project:disabled'",
            [HIDDEN],
        )
        .unwrap();
    drop(connection);
    let before = fs::read(&db).unwrap();
    let clean_value = preview(clean.path());
    assert_eq!(preview(hidden.path()), clean_value);
    assert_eq!(cli_preview(clean.path()), clean_value);
    assert_eq!(cli_preview(hidden.path()), clean_value);
    assert!(!clean_value.to_string().contains(HIDDEN));
    assert_eq!(fs::read(db).unwrap(), before);
    assert!(!hidden.path().join("Generated").exists());
}

#[test]
fn evidence_compatibility_existing_snapshots_and_live_contracts() {
    let root = tempdir().unwrap();
    seed(root.path());
    let db = root.path().join("state.db");
    let before = fs::read(&db).unwrap();
    let v1 =
        statememory::snapshot::build_current_snapshot_with_profiles(&db, GENERATED, Some(CORE))
            .unwrap();
    let v2 = statememory::v2_snapshot::build_v2_snapshot_with_profiles(&db, GENERATED, Some(CORE))
        .unwrap();
    statememory::protocol::validate_snapshot(&v1).unwrap();
    statememory::v2_protocol::validate_v2_snapshot(&v2).unwrap();
    assert_eq!(v1["schema_version"], 1);
    assert_eq!(v2["schema_version"], 1);
    let evidence = cli_preview(root.path());
    assert!(statememory::v2_protocol::validate_v2_snapshot(&evidence).is_err());
    assert!(validate_evidence_preview(&v2, CORE).is_err());
    assert_eq!(
        statememory::snapshot::build_current_snapshot_with_profiles(&db, GENERATED, Some(CORE))
            .unwrap(),
        v1
    );
    assert_eq!(
        statememory::v2_snapshot::build_v2_snapshot_with_profiles(&db, GENERATED, Some(CORE))
            .unwrap(),
        v2
    );
    assert_eq!(fs::read(db).unwrap(), before);
    assert!(!root.path().join("Generated").exists());

    let mut event = json!({"protocol": "logiclab-statememory-event", "schema_version": 1,
        "event_id": "legacy-fixture-1", "revision": 1, "origin": "statememory",
        "occurred_at": FIRST, "observed_at": FIRST, "category": "project",
        "event_type": "project_observed", "subject": "synthetic-project",
        "confidence": "observed", "before": null, "after": null});
    statememory::protocol::validate_live_event(&event).unwrap();
    event["schema_version"] = json!(2);
    assert!(statememory::protocol::validate_live_event(&event).is_err());
    event["event_id"] = json!("sm-visible-1");
    statememory::protocol::validate_live_event(&event).unwrap();
    assert!(validate_evidence_preview(&event, CORE).is_err());
}
