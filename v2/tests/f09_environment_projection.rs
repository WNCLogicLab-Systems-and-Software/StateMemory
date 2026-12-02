use serde_json::{json, Value};
use statememory::computer_map::{
    build_computer_map, build_computer_map_with_options, render_computer_map_canvas,
    ComputerMapOptions,
};
use statememory::evidence_protocol::{build_evidence_preview, validate_evidence_preview};
use statememory::profile::{Profile, ALL_PROFILES};
use statememory::storage::initialize_database;
use statememory::v2_history::{summarize_v2_history, v2_history_summary_to_json};
use statememory::v2_snapshot::{
    build_v2_snapshot, build_v2_snapshot_with_profiles, publish_v2_snapshot,
};
use statememory::v2_storage::{
    get_v2_state, initialize_v2_extension, put_v2_coverage, put_v2_state, read_scoped_v2_evidence,
    record_v2_event, NewV2Event,
};
use tempfile::tempdir;
const TIME: &str = "2026-12-01T00:00:00Z";
const LATER: &str = "2026-12-01T01:00:00Z";
const CANARY: &str = "f09-retained-canary";

fn fixture(db: &std::path::Path) {
    initialize_database(db).unwrap();
    initialize_v2_extension(db).unwrap();
    let state = json!({"current_desktop": CANARY, "session_desktop": CANARY,
        "session_type": CANARY, "desktop_session": CANARY, "kde_session_version": CANARY,
        "kde_full_session": true, "unexpected_retained_field": CANARY});
    put_v2_state(db, "core-desktop-session", "session:desktop", TIME, &state).unwrap();
    put_v2_coverage(db, "core-desktop-session", "healthy", TIME, None).unwrap();
    record_v2_event(
        db,
        NewV2Event {
            occurred_at: TIME,
            recorded_at: TIME,
            event_type: "core_state_discovered",
            category: "system",
            subject: "session:desktop",
            source: "statememory-v2-core",
            confidence: "direct",
            before_state: None,
            after_state: Some(&state),
            details: Some(&json!({"collector_id": "core-desktop-session"})),
        },
    )
    .unwrap();
}

fn retained_rows(db: &std::path::Path) -> Vec<(String, String)> {
    let conn = rusqlite::Connection::open(db).unwrap();
    let mut stmt = conn.prepare("SELECT state_json, state_hash FROM v2_states UNION ALL SELECT after_state, event_key FROM v2_events").unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn f09_retained_session_canary_is_not_published_before_rescan() {
    let root = tempdir().unwrap();
    let db = root.path().join("state.db");
    fixture(&db);
    let before = retained_rows(&db);
    let original_database_bytes = std::fs::read(&db).unwrap();
    let snapshot = build_v2_snapshot(&db, LATER).unwrap();
    assert!(!snapshot.to_string().contains(CANARY));
    assert_eq!(
        snapshot["coverage"]["core-desktop-session"]["coverage_status"],
        "unavailable"
    );
    assert_eq!(
        snapshot["coverage"]["core-desktop-session"]["reason_code"],
        "environment-values-not-collected"
    );
    let state = &snapshot["states"]["core-desktop-session"][0]["state"];
    assert_eq!(state.as_object().unwrap().len(), 6);
    assert!(state.as_object().unwrap().values().all(Value::is_null));
    assert!(!build_computer_map(&db)
        .unwrap()
        .to_string()
        .contains(CANARY));
    let evidence = build_evidence_preview(
        read_scoped_v2_evidence(&db, ALL_PROFILES).unwrap(),
        ALL_PROFILES,
        LATER,
    )
    .unwrap();
    validate_evidence_preview(&evidence, ALL_PROFILES).unwrap();
    assert!(!evidence.to_string().contains(CANARY));
    let export = root.path().join("exports/current-v2.json");
    publish_v2_snapshot(&db, &export, LATER).unwrap();
    assert!(!std::fs::read_to_string(export).unwrap().contains(CANARY));
    let canvas = render_computer_map_canvas(&root.path().join("generated")).unwrap();
    assert!(!std::fs::read_to_string(canvas).unwrap().contains(CANARY));
    let summary = summarize_v2_history(&db).unwrap();
    assert_eq!(summary.total, 1);
    assert!(!v2_history_summary_to_json(&summary)
        .to_string()
        .contains(CANARY));
    assert_eq!(retained_rows(&db), before);
    assert_eq!(
        std::fs::read(&db).unwrap(),
        original_database_bytes,
        "ordinary readers must preserve entire DB, including schema and provenance"
    );
    assert!(before.iter().all(|(raw, _)| raw.contains(CANARY)));
    assert!(get_v2_state(&db, "core-desktop-session", "session:desktop")
        .unwrap()
        .unwrap()
        .to_string()
        .contains(CANARY));
}

#[test]
fn f09_every_profile_scope_and_revocation_uses_same_projection() {
    let root = tempdir().unwrap();
    let db = root.path().join("state.db");
    fixture(&db);
    let before = retained_rows(&db);
    // All supported combinations, including empty and Core disabled.
    for bits in 0..(1 << ALL_PROFILES.len()) {
        let profiles: Vec<_> = ALL_PROFILES
            .iter()
            .enumerate()
            .filter(|(n, _)| bits & (1 << n) != 0)
            .map(|(_, p)| *p)
            .collect();
        let snapshot = build_v2_snapshot_with_profiles(&db, LATER, Some(&profiles)).unwrap();
        let map = build_computer_map_with_options(
            &db,
            &ComputerMapOptions {
                profiles: Some(profiles.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        let evidence = build_evidence_preview(
            read_scoped_v2_evidence(&db, &profiles).unwrap(),
            &profiles,
            LATER,
        )
        .unwrap();
        validate_evidence_preview(&evidence, &profiles).unwrap();
        for value in [&snapshot, &map, &evidence] {
            assert!(!value.to_string().contains(CANARY));
        }
        if !profiles.contains(&Profile::Core) {
            assert!(snapshot["states"].get("core-desktop-session").is_none());
            assert!(evidence["states"].as_array().unwrap().is_empty());
        }
    }
    assert_eq!(retained_rows(&db), before);
}

#[test]
fn f09_retained_malformed_session_is_projected_before_decode() {
    let root = tempdir().unwrap();
    let db = root.path().join("state.db");
    fixture(&db);
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE v2_states SET state_json = ?",
        ["malformed f09-retained-canary"],
    )
    .unwrap();
    let before = retained_rows(&db);
    for profiles in [
        vec![Profile::Core],
        vec![Profile::Developer],
        vec![],
        ALL_PROFILES.to_vec(),
    ] {
        let snapshot = build_v2_snapshot_with_profiles(&db, LATER, Some(&profiles)).unwrap();
        let map = build_computer_map_with_options(
            &db,
            &ComputerMapOptions {
                profiles: Some(profiles.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        let evidence = build_evidence_preview(
            read_scoped_v2_evidence(&db, &profiles).unwrap(),
            &profiles,
            LATER,
        )
        .unwrap();
        for value in [&snapshot, &map, &evidence] {
            assert!(!value.to_string().contains(CANARY));
        }
    }
    // Unresolved/misattributed session records remain excluded from ordinary scoped output.
    conn.execute(
        "UPDATE v2_states SET attribution_profile = 'developer', attribution_status = 'unresolved'",
        [],
    )
    .unwrap();
    for profiles in [
        vec![Profile::Core],
        vec![Profile::Developer],
        vec![],
        ALL_PROFILES.to_vec(),
    ] {
        let evidence = build_evidence_preview(
            read_scoped_v2_evidence(&db, &profiles).unwrap(),
            &profiles,
            LATER,
        )
        .unwrap();
        assert!(evidence["states"].as_array().unwrap().is_empty());
    }
    assert_eq!(retained_rows(&db), before);
}

#[test]
fn f09_direct_evidence_records_are_projected_too() {
    let root = tempdir().unwrap();
    let db = root.path().join("state.db");
    fixture(&db);
    let mut records = read_scoped_v2_evidence(&db, ALL_PROFILES).unwrap();
    records.states[0].state = json!({"current_desktop": CANARY});
    let evidence = build_evidence_preview(records, ALL_PROFILES, LATER).unwrap();
    validate_evidence_preview(&evidence, ALL_PROFILES).unwrap();
    assert!(!evidence.to_string().contains(CANARY));
}
