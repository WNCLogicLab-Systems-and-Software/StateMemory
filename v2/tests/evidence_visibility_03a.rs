//! Isolated synthetic regressions for residual evidence visibility.
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use statememory::{
    checkpoints::{record_project_checkpoint, CheckpointSuccessSource, ProjectCheckpointRequest},
    history::{
        list_events_by_types_with_profiles, list_events_for_date_with_profiles,
        list_events_with_profiles, summarize_history_with_profiles,
    },
    incidents::list_project_incidents,
    profile::Profile,
    project_outcome::{
        record_project_outcome, ProjectOutcomeKind, ProjectOutcomeRequest, ProjectOutcomeStatus,
    },
    storage::{initialize_database, put_observed_state, record_event, NewEvent},
    v2_history::summarize_v2_history_with_profiles,
    v2_storage::{initialize_v2_extension, record_v2_event, NewV2Event},
};
use std::{path::Path, process::Command};
use tempfile::tempdir;

const BASE: &str = "2026-09-20T20:00:00Z";

fn checkpoint(database: &Path, at: &str) -> String {
    record_project_checkpoint(
        database,
        ProjectCheckpointRequest {
            project_id: "demo",
            observed_at: at,
            success_source: CheckpointSuccessSource::TestsPassed,
        },
    )
    .unwrap()
    .checkpoint_id
}

#[test]
fn evidence_visibility_incidents_require_qualified_boundaries() {
    let root = tempdir().unwrap();
    let db = root.path().join("statememory.db");
    initialize_database(&db).unwrap();
    put_observed_state(&db, "project", "demo", BASE, &json!({"name":"demo"})).unwrap();
    let anchor = checkpoint(&db, "2026-09-20T20:01:00Z");
    record_project_outcome(
        &db,
        ProjectOutcomeRequest {
            project_id: "demo",
            observed_at: "2026-09-20T20:02:00Z",
            kind: ProjectOutcomeKind::Tests,
            status: ProjectOutcomeStatus::Failed,
            source_label: "cargo-test",
        },
    )
    .unwrap();
    let conn = Connection::open(&db).unwrap();
    for (id, at, payload) in [
        ("legacy-anchor", "2026-09-20T20:00:30Z", "{}"),
        ("legacy-recovery", "2026-09-20T20:03:00Z", "{"),
    ] {
        conn.execute(
            "INSERT INTO v2_checkpoints (checkpoint_id, checkpoint_type, subject, observed_at,
             status, success_source, v1_revision, v2_revision, evidence_json, evidence_hash,
             attribution_profile, attribution_status)
             VALUES (?, 'project', 'demo', ?, 'known_good', 'tests-passed', 0, 0, ?,
                     'legacy-hash', 'developer', 'resolved')",
            params![id, at, payload],
        )
        .unwrap();
    }
    let index = list_project_incidents(&db, "demo", 20).unwrap();
    assert_eq!(index.incidents.len(), 1);
    assert_eq!(index.incidents[0].anchor.checkpoint_id, anchor);
    assert_eq!(index.incidents[0].state, "open");
    assert!(index.incidents[0].recovery.is_none());
    let recovery = checkpoint(&db, "2026-09-20T20:04:00Z");
    let index = list_project_incidents(&db, "demo", 20).unwrap();
    assert_eq!(index.incidents[0].state, "recovered");
    assert_eq!(
        index.incidents[0].recovery.as_ref().unwrap().checkpoint_id,
        recovery
    );
    conn.execute(
        "UPDATE v2_checkpoints SET evidence_hash='mismatch' WHERE checkpoint_id=?",
        [&recovery],
    )
    .unwrap();
    assert!(list_project_incidents(&db, "demo", 20).is_err());
    let retained: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM v2_checkpoints WHERE checkpoint_id LIKE 'legacy-%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(retained, 2);
}

#[test]
fn evidence_visibility_modern_history_filters_before_decoding() {
    let root = tempdir().unwrap();
    let db = root.path().join("statememory.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    for (at, subject) in [
        (BASE, "visible"),
        ("2026-09-20T20:01:00Z", "hidden"),
        ("2026-09-20T20:02:00Z", "unknown"),
    ] {
        record_event(
            &db,
            NewEvent {
                occurred_at: at,
                recorded_at: at,
                event_type: "software_installed",
                category: "software",
                subject,
                source: "apt",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: None,
                details: None,
                event_key: None,
            },
        )
        .unwrap();
        record_v2_event(
            &db,
            NewV2Event {
                occurred_at: at,
                recorded_at: at,
                event_type: "core_state_discovered",
                category: "system",
                subject,
                source: "statememory-v2-core",
                confidence: "direct",
                before_state: None,
                after_state: None,
                details: None,
            },
        )
        .unwrap();
    }
    let conn = Connection::open(&db).unwrap();
    for table in ["events", "v2_events"] {
        conn.execute(&format!("UPDATE {table} SET attribution_profile='developer', source=X'FF', after_state='{{' WHERE subject='hidden'"), []).unwrap();
        conn.execute(&format!("UPDATE {table} SET attribution_profile='unknown', attribution_status='unresolved', source=X'FF', after_state='{{' WHERE subject='unknown'"), []).unwrap();
    }
    let profiles = [Profile::Core];
    let scope = Some(profiles.as_slice());
    let events = list_events_with_profiles(&db, 1, scope).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].subject, "visible");
    assert_eq!(
        list_events_for_date_with_profiles(&db, "2026-09-20", scope)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        list_events_by_types_with_profiles(&db, &["software_installed".to_owned()], 1, scope)
            .unwrap()[0]
            .subject,
        "visible"
    );
    assert_eq!(
        summarize_history_with_profiles(&db, scope).unwrap().total,
        1
    );
    assert_eq!(
        summarize_v2_history_with_profiles(&db, scope)
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        summarize_history_with_profiles(&db, Some(&[]))
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        summarize_v2_history_with_profiles(&db, Some(&[]))
            .unwrap()
            .total,
        0
    );
    assert!(summarize_history_with_profiles(&db, Some(&[Profile::Developer])).is_err());
    assert!(summarize_v2_history_with_profiles(&db, Some(&[Profile::Developer])).is_err());
    assert!(list_events_with_profiles(&db, 10, None).is_err());
    for table in ["events", "v2_events"] {
        let retained: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(retained, 3);
    }
}

#[test]
fn evidence_visibility_administrative_outputs_are_labeled() {
    let root = tempdir().unwrap();
    let db = root.path().join("statememory.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    for command in ["status", "doctor"] {
        let output = Command::new(env!("CARGO_BIN_EXE_statememoryd"))
            .env_clear()
            .env("HOME", root.path())
            .env("STATEMEMORY_GENERATED_ROOT", root.path().join("Generated"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(root.path())
            .arg(command)
            .arg("--database")
            .arg(&db)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{} failed: {}",
            command,
            String::from_utf8_lossy(&output.stderr)
        );
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["access_mode"], "administrative");
        assert_eq!(value["metadata_scope"], "whole-database");
    }
}

#[test]
fn restore_database_rejects_protected_production_path() {
    let root = tempdir().unwrap();
    let home = root.path().join("synthetic-home");
    let target = home.join(".local/state/logiclab/statememory/statememory.db");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, b"synthetic-protected-sentinel").unwrap();
    let db = root.path().join("source.db");
    let backup = root.path().join("backup.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    statememory::doctor::backup_database(&db, &backup, false).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_statememoryd"))
        .env_clear()
        .env("HOME", &home)
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .current_dir(root.path())
        .arg("restore")
        .arg("--backup-path")
        .arg(&backup)
        .arg("--database")
        .arg(&target)
        .arg("--allow-replace")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("protected production path"));
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"synthetic-protected-sentinel"
    );
}
