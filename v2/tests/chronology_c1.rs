//! Owner-authorized C1 chronology qualification; synthetic disposable data only.
use rusqlite::{params, Connection};
use serde_json::json;
use statememory::{
    checkpoints::{
        first_project_checkpoint_after, latest_project_checkpoint, record_project_checkpoint,
        CheckpointSuccessSource, ProjectCheckpointRequest,
    },
    correlation::diagnose_project_since_checkpoint_with_window_scoped,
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
use std::path::Path;
use tempfile::{tempdir, TempDir};
const BASE: &str = "2026-09-20T20:00:00Z";
const SCOPE: &[Profile] = &[Profile::Core, Profile::Developer];
fn seed() -> (TempDir, std::path::PathBuf) {
    let root = tempdir().unwrap();
    let db = root.path().join("state.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    put_observed_state(&db, "project", "demo", BASE, &json!({"name":"demo"})).unwrap();
    (root, db)
}
fn checkpoint(db: &Path, at: &str) -> String {
    record_project_checkpoint(
        db,
        ProjectCheckpointRequest {
            project_id: "demo",
            observed_at: at,
            success_source: CheckpointSuccessSource::TestsPassed,
        },
    )
    .unwrap()
    .checkpoint_id
}
fn failure(db: &Path, at: &str) -> i64 {
    record_project_outcome(
        db,
        ProjectOutcomeRequest {
            project_id: "demo",
            observed_at: at,
            kind: ProjectOutcomeKind::Tests,
            status: ProjectOutcomeStatus::Failed,
            source_label: "synthetic-tests",
        },
    )
    .unwrap()
    .event_id
}
fn event(db: &Path, at: &str, subject: &str) {
    let state = json!({"name": subject});
    record_event(
        db,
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
            after_state: Some(&state),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
}
fn v2_event(db: &Path, at: &str, subject: &str) {
    record_v2_event(
        db,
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
fn report(
    db: &Path,
    anchor: &str,
    limit: usize,
    window: Option<u64>,
) -> statememory::correlation::ProjectDiagnosticReport {
    diagnose_project_since_checkpoint_with_window_scoped(db, "demo", anchor, limit, window, SCOPE)
        .unwrap()
        .unwrap()
}
#[test]
fn c1_latest_checkpoint_reversed_fractional_insertion() {
    let (_root, db) = seed();
    let latest = checkpoint(&db, "2026-09-20T20:00:00.900000001Z");
    checkpoint(&db, "2026-09-20T20:00:00.100000001Z");
    assert_eq!(
        latest_project_checkpoint(&db, "demo")
            .unwrap()
            .unwrap()
            .checkpoint_id,
        latest
    );
}
#[test]
fn c1_strict_checkpoint_nanosecond_and_equivalent_offsets() {
    let (_root, db) = seed();
    checkpoint(&db, "2026-09-20T16:00:00.100000001-04:00");
    let next = checkpoint(&db, "2026-09-20T20:00:00.100000002Z");
    assert_eq!(
        first_project_checkpoint_after(&db, "demo", "2026-09-20T20:00:00.100000001Z")
            .unwrap()
            .unwrap()
            .checkpoint_id,
        next
    );
    assert!(
        first_project_checkpoint_after(&db, "demo", "2026-09-20T20:00:00.100000002+00:00")
            .unwrap()
            .is_none()
    );
}
#[test]
fn c1_valid_offsets_outside_sqlite_range() {
    let (_root, db) = seed();
    let id = checkpoint(&db, "2026-09-21T19:00:00.000000001+23:00");
    assert_eq!(
        first_project_checkpoint_after(&db, "demo", BASE)
            .unwrap()
            .unwrap()
            .checkpoint_id,
        id
    );
}
#[test]
fn c1_equal_instant_checkpoint_ties_follow_row_id() {
    let (_root, db) = seed();
    let first = checkpoint(&db, "2026-09-20T20:00:00.1Z");
    let last = checkpoint(&db, "2026-09-20T16:00:00.100000000-04:00");
    assert_eq!(
        latest_project_checkpoint(&db, "demo")
            .unwrap()
            .unwrap()
            .checkpoint_id,
        last
    );
    assert_eq!(
        first_project_checkpoint_after(&db, "demo", "2026-09-20T19:59:59Z")
            .unwrap()
            .unwrap()
            .checkpoint_id,
        first
    );
}
#[test]
fn c1_incident_same_second_earliest_failure_and_recovery() {
    let (_root, db) = seed();
    let recovery = checkpoint(&db, "2026-09-20T20:00:00.900Z");
    let anchor = checkpoint(&db, "2026-09-20T20:00:00.100Z");
    failure(&db, "2026-09-20T20:00:00.800Z");
    let earliest = failure(&db, "2026-09-20T20:00:00.200Z");
    failure(&db, "2026-09-20T20:00:00.100Z"); // strict anchor excluded
    failure(&db, "2026-09-20T20:00:00.900Z"); // recovery boundary excluded
    let index = list_project_incidents(&db, "demo", 20).unwrap();
    assert_eq!(index.incidents.len(), 1);
    let incident = &index.incidents[0];
    assert_eq!(incident.anchor.checkpoint_id, anchor);
    assert_eq!(incident.failure.event_id, earliest);
    assert_eq!(incident.observed_outcome_count, 2);
    assert_eq!(incident.recovery.as_ref().unwrap().checkpoint_id, recovery);
}
#[test]
fn c1_diagnostic_dense_same_second_limits_and_first_failure() {
    let (_root, db) = seed();
    let anchor = checkpoint(&db, "2026-09-20T20:00:00.100Z");
    for n in (200..800).rev() {
        event(
            &db,
            &format!("2026-09-20T20:00:00.{n:03}Z"),
            &format!("synthetic-{n}"),
        );
    }
    failure(&db, "2026-09-20T20:00:00.900Z");
    let first = failure(&db, "2026-09-20T20:00:00.850Z");
    let result = report(&db, &anchor, 3, None);
    assert!(result.truncated);
    assert_eq!(result.candidates.len(), 3);
    assert_eq!(result.candidates[0].subject, "synthetic-200");
    assert_eq!(result.candidates[2].subject, "synthetic-202");
    assert_eq!(result.first_failure_or_degradation.unwrap().event_id, first);
}
#[test]
fn c1_diagnostic_strict_and_inclusive_interval_edges() {
    let (_root, db) = seed();
    let anchor = checkpoint(&db, "2026-09-20T19:59:00Z");
    event(&db, "2026-09-20T19:59:00.500Z", "inclusive-start");
    event(&db, "2026-09-20T20:00:00.499999999Z", "before-failure");
    let failed = failure(&db, "2026-09-20T20:00:00.500Z");
    event(&db, "2026-09-20T16:00:00.500-04:00", "equal-failure");
    event(&db, "2026-09-20T20:00:00.500000001Z", "inside-recovery");
    event(&db, "2026-09-20T20:00:00.900Z", "equal-recovery");
    checkpoint(&db, "2026-09-20T20:00:00.900Z");
    let result = report(&db, &anchor, 40, Some(1));
    assert_eq!(
        result
            .first_failure_or_degradation
            .as_ref()
            .unwrap()
            .event_id,
        failed
    );
    let before = &result
        .pre_failure_evidence_window
        .as_ref()
        .unwrap()
        .candidate_event_refs;
    let recovery = &result
        .recovery_evidence_interval
        .as_ref()
        .unwrap()
        .candidate_event_refs;
    for subject in ["inclusive-start", "before-failure"] {
        let candidate = result
            .candidates
            .iter()
            .find(|c| c.subject == subject)
            .unwrap();
        assert!(before
            .iter()
            .any(|r| r.source_stream == "v1" && r.event_id == candidate.event_id));
    }
    for subject in ["equal-failure", "equal-recovery"] {
        let candidate = result
            .candidates
            .iter()
            .find(|c| c.subject == subject)
            .unwrap();
        assert!(!recovery
            .iter()
            .any(|r| r.source_stream == "v1" && r.event_id == candidate.event_id));
    }
    let inside = result
        .candidates
        .iter()
        .find(|c| c.subject == "inside-recovery")
        .unwrap();
    assert!(recovery
        .iter()
        .any(|r| r.source_stream == "v1" && r.event_id == inside.event_id));
    let equal = result
        .candidates
        .iter()
        .find(|c| c.subject == "equal-failure")
        .unwrap();
    assert!(!result
        .candidate_event_refs_before_failure
        .iter()
        .any(|r| r.source_stream == "v1" && r.event_id == equal.event_id));
}
#[test]
fn c1_history_mixed_offsets_summaries_limits_and_stored_dates() {
    let (_root, db) = seed();
    let times = [
        "2026-09-20T23:00:00.000000002+23:00",
        "2026-09-19T23:00:00.000000001-01:00",
        "2026-09-20T00:00:00Z",
    ];
    for (n, at) in times.iter().enumerate() {
        event(&db, at, &format!("synthetic-{n}"));
        v2_event(&db, at, &format!("synthetic-{n}"));
    }
    let events = list_events_with_profiles(&db, 2, Some(SCOPE)).unwrap();
    assert_eq!(events[0].occurred_at, times[0]);
    assert_eq!(events[1].occurred_at, times[1]);
    assert_eq!(
        list_events_by_types_with_profiles(&db, &["software_installed".into()], 1, Some(SCOPE))
            .unwrap()[0]
            .occurred_at,
        times[0]
    );
    let day = list_events_for_date_with_profiles(&db, "2026-09-20", Some(SCOPE)).unwrap();
    assert_eq!(day.len(), 2);
    assert_eq!(day[0].occurred_at, times[2]);
    let v1 = summarize_history_with_profiles(&db, Some(SCOPE)).unwrap();
    let v2 = summarize_v2_history_with_profiles(&db, Some(SCOPE)).unwrap();
    for (first, last) in [
        (v1.first_occurred_at, v1.last_occurred_at),
        (v2.first_occurred_at, v2.last_occurred_at),
    ] {
        assert_eq!(first.as_deref(), Some(times[2]));
        assert_eq!(last.as_deref(), Some(times[0]));
    }
}
#[test]
fn c1_hidden_malformed_rows_do_not_change_visible_history_or_diagnostics() {
    let (_root, db) = seed();
    let anchor = checkpoint(&db, BASE);
    event(&db, "2026-09-20T20:00:00.1Z", "visible");
    let history_before = list_events_with_profiles(&db, 1, Some(SCOPE)).unwrap();
    let summary_before = summarize_history_with_profiles(&db, Some(SCOPE)).unwrap();
    let report_before = report(&db, &anchor, 1, None);
    event(&db, "2026-09-20T20:00:00.2Z", "hidden");
    v2_event(&db, BASE, "hidden");
    let conn = Connection::open(&db).unwrap();
    for table in ["events", "v2_events"] {
        conn.execute(&format!("UPDATE {table} SET attribution_profile='personal-desktop', occurred_at=X'FF', after_state='{{' WHERE subject=?"), params!["hidden"]).unwrap();
    }
    assert_eq!(
        list_events_with_profiles(&db, 1, Some(SCOPE)).unwrap(),
        history_before
    );
    assert_eq!(
        summarize_history_with_profiles(&db, Some(SCOPE)).unwrap(),
        summary_before
    );
    assert_eq!(report(&db, &anchor, 1, None), report_before);
}
#[test]
fn c1_dense_pre_failure_and_recovery_windows_limit_after_exact_ordering() {
    let (_root, db) = seed();
    let anchor = checkpoint(&db, "2026-09-20T19:59:00Z");
    for n in (1..=600).rev() {
        event(
            &db,
            &format!("2026-09-20T20:00:00.000000{n:03}Z"),
            &format!("pre-{n}"),
        );
        v2_event(
            &db,
            &format!("2026-09-20T16:00:00.600000{n:03}-04:00"),
            &format!("recovery-{n}"),
        );
    }
    failure(&db, "2026-09-20T20:00:00.500Z");
    checkpoint(&db, "2026-09-20T20:00:00.900Z");
    let result = report(&db, &anchor, 3, Some(1));
    let pre = result.pre_failure_evidence_window.unwrap();
    let recovery = result.recovery_evidence_interval.unwrap();
    assert!(pre.truncated && recovery.truncated);
    assert_eq!(pre.candidate_event_refs.len(), 512);
    assert_eq!(recovery.candidate_event_refs.len(), 512);
    let conn = Connection::open(&db).unwrap();
    for (table, stream, refs, prefix) in [
        ("events", "v1", pre.candidate_event_refs, "pre"),
        ("v2_events", "v2", recovery.candidate_event_refs, "recovery"),
    ] {
        for (offset, reference) in refs.iter().enumerate() {
            let expected: i64 = conn
                .query_row(
                    &format!("SELECT id FROM {table} WHERE subject=?"),
                    [format!("{prefix}-{}", offset + 89)],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(reference.source_stream, stream);
            assert_eq!(reference.event_id, expected);
        }
    }
}
#[test]
fn c1_equal_instant_diagnostic_limits_use_stream_and_id() {
    let (_root, db) = seed();
    let anchor = checkpoint(&db, BASE);
    for n in (0..20).rev() {
        event(&db, "2026-09-20T20:00:00.1Z", &format!("synthetic-{n:02}"));
        v2_event(
            &db,
            "2026-09-20T16:00:00.100000000-04:00",
            &format!("synthetic-{n:02}"),
        );
    }
    let result = report(&db, &anchor, 3, None);
    assert!(result.truncated);
    assert_eq!(
        result
            .candidates
            .iter()
            .map(|c| c.subject.as_str())
            .collect::<Vec<_>>(),
        ["synthetic-19", "synthetic-18", "synthetic-17"]
    );
    assert!(result.candidates.iter().all(|c| c.source_stream == "v1"));
}
#[test]
fn c1_legacy_hidden_malformed_payload_does_not_affect_limited_history() {
    let (_root, db) = seed();
    event(&db, BASE, "visible");
    event(&db, "2026-09-20T20:00:00.1Z", "hidden");
    let conn = Connection::open(&db).unwrap();
    conn.execute("UPDATE events SET event_type='ai_observed', category='ai', source='bear', after_state='{' WHERE subject='hidden'", []).unwrap();
    conn.execute_batch("ALTER TABLE events DROP COLUMN attribution_profile; ALTER TABLE events DROP COLUMN attribution_status;").unwrap();
    let scope = Some(&[Profile::Core][..]);
    assert_eq!(
        list_events_with_profiles(&db, 1, scope).unwrap()[0].subject,
        "visible"
    );
    assert_eq!(
        list_events_for_date_with_profiles(&db, "2026-09-20", scope)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        list_events_by_types_with_profiles(
            &db,
            &["software_installed".into(), "ai_observed".into()],
            1,
            scope
        )
        .unwrap()[0]
            .subject,
        "visible"
    );
    assert_eq!(
        summarize_history_with_profiles(&db, scope).unwrap().total,
        1
    );
}
#[test]
fn c1_read_queries_preserve_database_bytes_schema_and_checkpoint_hash() {
    let (_root, db) = seed();
    let anchor = checkpoint(&db, BASE);
    failure(&db, "2026-09-20T20:00:00.000000001Z");
    checkpoint(&db, "2026-09-20T20:00:00.000000002Z");
    let original = latest_project_checkpoint(&db, "demo").unwrap().unwrap();
    let before = std::fs::read(&db).unwrap();
    report(&db, &anchor, 2, Some(1));
    list_project_incidents(&db, "demo", 2).unwrap();
    summarize_history_with_profiles(&db, Some(SCOPE)).unwrap();
    summarize_v2_history_with_profiles(&db, Some(SCOPE)).unwrap();
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert_eq!(
        latest_project_checkpoint(&db, "demo").unwrap().unwrap(),
        original
    );
}
#[test]
fn c1_accepted_extended_fractions_remain_queryable_without_truncation() {
    let (_root, db) = seed();
    let anchor = checkpoint(&db, "2026-09-20T20:00:00.1000000000Z");
    let first = failure(&db, "2026-09-20T20:00:00.10000000001Z");
    let recovery = checkpoint(&db, "2026-09-20T20:00:00.10000000002Z");
    assert_eq!(
        latest_project_checkpoint(&db, "demo")
            .unwrap()
            .unwrap()
            .checkpoint_id,
        recovery
    );
    assert_eq!(
        first_project_checkpoint_after(&db, "demo", "2026-09-20T20:00:00.10000000000Z")
            .unwrap()
            .unwrap()
            .checkpoint_id,
        recovery
    );
    let result = report(&db, &anchor, 5, Some(1));
    assert_eq!(result.first_failure_or_degradation.unwrap().event_id, first);
    assert_eq!(
        result.first_known_good_after_failure.unwrap().checkpoint_id,
        recovery
    );
    let pre = result.pre_failure_evidence_window.unwrap();
    assert_eq!(
        statememory::chronology::parse(&pre.start_at),
        statememory::chronology::parse("2026-09-20T19:59:00.10000000001Z")
    );
    let incidents = list_project_incidents(&db, "demo", 5).unwrap();
    assert_eq!(incidents.incidents.len(), 1);
    assert_eq!(incidents.incidents[0].failure.event_id, first);
}
