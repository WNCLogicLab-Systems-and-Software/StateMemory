//! Ordinary diagnostic coverage must agree with accepted snapshot/evidence semantics.
use serde_json::json;
use statememory::{
    checkpoints::{record_project_checkpoint, CheckpointSuccessSource, ProjectCheckpointRequest},
    correlation::diagnose_project_since_checkpoint_with_window_scoped,
    profile::Profile,
    storage::{initialize_database, put_observed_state},
    v2_snapshot::build_v2_snapshot_with_profiles,
    v2_storage::{initialize_v2_extension, put_v2_coverage},
};
use tempfile::tempdir;
const AT: &str = "2026-12-02T00:00:00Z";
#[test]
fn diagnostic_reports_unavailable_session_even_when_retained_coverage_is_healthy() {
    let root = tempdir().unwrap();
    let db = root.path().join("state.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    put_observed_state(&db, "project", "demo", AT, &json!({"name":"demo"})).unwrap();
    let checkpoint = record_project_checkpoint(
        &db,
        ProjectCheckpointRequest {
            project_id: "demo",
            observed_at: AT,
            success_source: CheckpointSuccessSource::TestsPassed,
        },
    )
    .unwrap();
    put_v2_coverage(&db, "core-desktop-session", "healthy", AT, None).unwrap();
    let bytes = std::fs::read(&db).unwrap();
    let profiles = &[Profile::Core, Profile::Developer];
    let snapshot = build_v2_snapshot_with_profiles(&db, AT, Some(profiles)).unwrap();
    assert_eq!(
        snapshot["coverage"]["core-desktop-session"]["coverage_status"],
        "unavailable"
    );
    let report = diagnose_project_since_checkpoint_with_window_scoped(
        &db,
        "demo",
        &checkpoint.checkpoint_id,
        32,
        None,
        profiles,
    )
    .unwrap()
    .unwrap();
    let limitations = report.coverage_limitations;
    assert!(
        limitations
            .iter()
            .any(|v| v["collector_id"] == "core-desktop-session"
                && v["coverage_status"] == "unavailable"
                && v["reason_code"] == "environment-values-not-collected"),
        "{limitations:?}"
    );
    let developer = diagnose_project_since_checkpoint_with_window_scoped(
        &db,
        "demo",
        &checkpoint.checkpoint_id,
        32,
        None,
        &[Profile::Developer],
    )
    .unwrap()
    .unwrap();
    assert!(!developer
        .coverage_limitations
        .iter()
        .any(|v| v["collector_id"] == "core-desktop-session"));
    assert_eq!(
        std::fs::read(&db).unwrap(),
        bytes,
        "ordinary projection must preserve retained bytes"
    );
}

fn seeded_checkpoint() -> (tempfile::TempDir, std::path::PathBuf, String) {
    let root = tempdir().unwrap();
    let db = root.path().join("state.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    put_observed_state(&db, "project", "demo", AT, &json!({"name":"demo"})).unwrap();
    let checkpoint = record_project_checkpoint(
        &db,
        ProjectCheckpointRequest {
            project_id: "demo",
            observed_at: AT,
            success_source: CheckpointSuccessSource::TestsPassed,
        },
    )
    .unwrap();
    (root, db, checkpoint.checkpoint_id)
}
#[test]
fn diagnostic_does_not_decode_misattributed_session_reason() {
    let (_root, db, checkpoint) = seeded_checkpoint();
    put_v2_coverage(&db, "core-desktop-session", "healthy", AT, None).unwrap();
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute("UPDATE v2_collector_coverage SET attribution_profile='developer', reason_code=X'FF' WHERE collector_id='core-desktop-session'",[]).unwrap();
    drop(c);
    let report = diagnose_project_since_checkpoint_with_window_scoped(
        &db,
        "demo",
        &checkpoint,
        32,
        None,
        &[Profile::Developer],
    )
    .unwrap()
    .unwrap();
    assert!(!report
        .coverage_limitations
        .iter()
        .any(|v| v["collector_id"] == "core-desktop-session"));
}
#[test]
fn diagnostic_suppresses_legacy_command_coverage_canary_without_rewriting_history() {
    let (_root, db, checkpoint) = seeded_checkpoint();
    let coverage = statememory::coverage::CoverageRecord::new(
        "projects",
        statememory::coverage::DeliveryMode::LiveWatched,
        statememory::coverage::CoverageStatus::Degraded,
        None,
        Some("SYNTHETIC_PRIVATE_COMMAND_COVERAGE_CANARY".into()),
    )
    .unwrap();
    statememory::storage::put_collector_coverage(&db, &coverage).unwrap();
    let before = std::fs::read(&db).unwrap();
    let report = diagnose_project_since_checkpoint_with_window_scoped(
        &db,
        "demo",
        &checkpoint,
        32,
        None,
        &[Profile::Developer],
    )
    .unwrap()
    .unwrap();
    assert!(!serde_json::to_string(&report.coverage_limitations)
        .unwrap()
        .contains("SYNTHETIC_PRIVATE_COMMAND_COVERAGE_CANARY"));
    assert_eq!(std::fs::read(&db).unwrap(), before);
}
