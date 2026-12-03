use serde_json::json;
use statememory::computer_map::build_computer_map;
use statememory::history::{event_to_json, list_events};
use statememory::snapshot::build_current_snapshot;
use statememory::storage::{
    get_event_by_id, get_observed_state, initialize_database, put_observed_state, record_event,
    NewEvent,
};
use tempfile::tempdir;

#[test]
fn retained_git_failure_is_suppressed_in_ordinary_map_and_history_without_db_changes() {
    let tmp = tempdir().unwrap();
    let db = tmp.path().join("state.db");
    initialize_database(&db).unwrap();
    let state = json!({"name":"demo","path":"/synthetic/demo","types":[],"git":{"is_repo":null,"probe_status":"failed","probe_error":"f03b03-retained-private-canary"}});
    let time = "2026-12-01T00:00:00Z";
    put_observed_state(&db, "project", "demo", time, &state).unwrap();
    let id = record_event(
        &db,
        NewEvent {
            event_key: None,
            occurred_at: time,
            recorded_at: time,
            event_type: "project_state_changed",
            category: "project",
            subject: "demo",
            source: "statememory",
            observation_type: "observed",
            confidence: "direct",
            before_state: Some(&state),
            after_state: Some(&state),
            details: Some(&json!({"git":{"probe_error":"f03b03-retained-private-canary"}})),
        },
    )
    .unwrap();
    let bytes = std::fs::read(&db).unwrap();
    let map = build_computer_map(&db).unwrap();
    assert!(!map.to_string().contains("f03b03-retained-private-canary"));
    let history = list_events(&db, 10).unwrap();
    assert!(!event_to_json(&history[0])
        .to_string()
        .contains("f03b03-retained-private-canary"));
    assert!(!build_current_snapshot(&db, time)
        .unwrap()
        .to_string()
        .contains("f03b03-retained-private-canary"));
    assert!(get_observed_state(&db, "project", "demo")
        .unwrap()
        .unwrap()
        .to_string()
        .contains("f03b03-retained-private-canary"));
    assert!(get_event_by_id(&db, id)
        .unwrap()
        .after_state
        .unwrap()
        .to_string()
        .contains("f03b03-retained-private-canary"));
    assert_eq!(std::fs::read(&db).unwrap(), bytes);
}

#[test]
fn git_subprocess_canaries_are_private_for_nonzero_and_malformed_success() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    if let Some(root) = std::env::var_os("SM_03B03_GIT_FIXTURE") {
        let state = statememory::collectors::project::git_state(std::path::Path::new(&root));
        assert!(!state
            .to_string()
            .contains("f03b03-subprocess-private-canary"));
        return;
    }
    for malformed in [false, true] {
        let tmp = tempdir().unwrap();
        let script = if malformed {
            "#!/bin/sh\ncase \"$*\" in *--is-inside-work-tree*) printf true;; *) printf 'f03b03-subprocess-private-canary\\nmalformed';; esac\n"
        } else {
            "#!/bin/sh\nprintf f03b03-subprocess-private-canary; printf f03b03-subprocess-private-canary >&2; exit 7\n"
        };
        let git = tmp.path().join("git");
        std::fs::write(&git, script).unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "git_subprocess_canaries_are_private_for_nonzero_and_malformed_success",
                    "--test-threads=1"
                ])
                .env("SM_03B03_GIT_FIXTURE", tmp.path())
                .env("PATH", tmp.path())
                .status()
                .unwrap()
                .success(),
            "malformed={malformed}"
        );
    }
}

#[test]
fn retained_runtime_output_is_projected_without_changing_raw_identity() {
    let tmp = tempdir().unwrap();
    let db = tmp.path().join("state.db");
    initialize_database(&db).unwrap();
    let state = json!({"name":"python3","source":"uv","version":"Python 3.12.1 f03b03-retained-runtime-canary","probe_status":"f03b03-retained-runtime-canary","active_on_path":false});
    let time = "2026-12-01T00:00:00Z";
    put_observed_state(&db, "runtime", "python", time, &state).unwrap();
    let id = record_event(
        &db,
        NewEvent {
            event_key: None,
            occurred_at: time,
            recorded_at: time,
            event_type: "runtime_state_changed",
            category: "runtime",
            subject: "python",
            source: "statememory",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&state),
            details: None,
        },
    )
    .unwrap();
    let bytes = std::fs::read(&db).unwrap();
    for ordinary in [
        build_computer_map(&db).unwrap(),
        build_current_snapshot(&db, time).unwrap(),
        event_to_json(&list_events(&db, 10).unwrap()[0]),
    ] {
        assert!(!ordinary
            .to_string()
            .contains("f03b03-retained-runtime-canary"));
        assert!(ordinary.to_string().contains("Python 3.12.1"));
    }
    assert_eq!(get_event_by_id(&db, id).unwrap().after_state, Some(state));
    assert_eq!(std::fs::read(&db).unwrap(), bytes);
}

#[test]
fn review03b03_retained_derived_v2_snapshot_uses_ordinary_projection() {
    use statememory::v2_storage::{
        get_v2_state, initialize_v2_extension, list_all_v2_states, put_v2_state,
    };
    let tmp = tempdir().unwrap();
    let db = tmp.path().join("state.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    let time = "2026-12-01T00:00:00Z";
    let state = json!({"name":"python3","version":"Python 3.12.1 review03b03-v2-private-canary","probe_status":"review03b03-v2-private-canary"});
    for state_type in [
        "developer-toolchain-path-active",
        "developer-toolchain-manager-installed",
        "developer-toolchain-project-environment",
    ] {
        put_v2_state(&db, state_type, "fixture", time, &state).unwrap();
    }
    let raw = list_all_v2_states(&db).unwrap();
    let bytes = std::fs::read(&db).unwrap();
    let snapshot = statememory::v2_snapshot::build_v2_snapshot(&db, time).unwrap();
    assert!(!snapshot
        .to_string()
        .contains("review03b03-v2-private-canary"));
    assert!(snapshot.to_string().contains("Python 3.12.1"));
    assert_eq!(list_all_v2_states(&db).unwrap(), raw);
    assert_eq!(
        get_v2_state(&db, "developer-toolchain-path-active", "fixture").unwrap(),
        Some(state)
    );
    assert_eq!(std::fs::read(&db).unwrap(), bytes);
}

#[test]
fn review03b03_actual_software_runtime_history_is_projected() {
    let tmp = tempdir().unwrap();
    let db = tmp.path().join("state.db");
    initialize_database(&db).unwrap();
    let state = json!({"name":"python3","source":"uv","version":"Python 3.12.1 review03b03-history-private-canary","cargo_version":"cargo 1.90.0 review03b03-history-private-canary","probe_status":"review03b03-history-private-canary"});
    let time = "2026-12-01T00:00:00Z";
    let result = statememory::observation::record_observation(
        &db,
        "runtime",
        "python3",
        &state,
        time,
        "software",
        "runtime_discovered",
        "runtime_state_changed",
        "statememory",
        &["active_on_path"],
    )
    .unwrap();
    let bytes = std::fs::read(&db).unwrap();
    let event = list_events(&db, 10).unwrap().remove(0);
    assert_eq!(event.category, "software");
    assert!(!event
        .after_state
        .as_ref()
        .unwrap()
        .to_string()
        .contains("review03b03-history-private-canary"));
    assert!(!event_to_json(&event)
        .to_string()
        .contains("review03b03-history-private-canary"));
    assert_eq!(
        get_event_by_id(&db, result.event_id.unwrap())
            .unwrap()
            .after_state,
        Some(state)
    );
    assert_eq!(std::fs::read(&db).unwrap(), bytes);
}

#[test]
fn review03b03_actual_toolchain_event_serializer_projects_runtime_domain() {
    use statememory::history::HistoryEvent;
    let tmp = tempdir().unwrap();
    let db = tmp.path().join("state.db");
    initialize_database(&db).unwrap();
    statememory::v2_storage::initialize_v2_extension(&db).unwrap();
    let state = json!({"name":"python3","version":"Python 3.12.1 review03b03-toolchain-private-canary","probe_status":"review03b03-toolchain-private-canary"});
    let time = "2026-12-01T00:00:00Z";
    let result = statememory::v2_observation::record_v2_observation(
        &db,
        "developer-toolchain-path-active",
        "fixture",
        &state,
        time,
        "toolchain",
        "toolchain_state_discovered",
        "toolchain_state_changed",
        "statememory-v2-toolchain",
        &[],
    )
    .unwrap();
    let bytes = std::fs::read(&db).unwrap();
    let conn = rusqlite::Connection::open(&db).unwrap();
    let event = conn.query_row("SELECT id,occurred_at,recorded_at,event_type,category,subject,source,confidence,before_state,after_state,details FROM v2_events WHERE id=?",[result.event_id.unwrap()],|row| {
        let event_type: String = row.get(3)?;
        let category: String = row.get(4)?;
        let source: String = row.get(6)?;
        let before: Option<String> = row.get(8)?;
        let after: Option<String> = row.get(9)?;
        let details: Option<String> = row.get(10)?;
        let parse = |value: Option<String>| value.map(|value| serde_json::from_str(&value).unwrap());
        let attribution = statememory::attribution::classify_v2_event(&event_type,&category,&source);
        Ok(HistoryEvent{id:row.get(0)?,occurred_at:row.get(1)?,recorded_at:row.get(2)?,event_type,category,subject:row.get(5)?,source,confidence:row.get(7)?,observation_type:"observed".into(),before_state:parse(before),after_state:parse(after),details:parse(details),attribution})
    }).unwrap();
    assert_eq!(event.category, "toolchain");
    assert!(event
        .after_state
        .as_ref()
        .unwrap()
        .to_string()
        .contains("review03b03-toolchain-private-canary"));
    assert!(!event_to_json(&event)
        .to_string()
        .contains("review03b03-toolchain-private-canary"));
    assert_eq!(std::fs::read(&db).unwrap(), bytes);
}

#[test]
fn review03b03_incomplete_discovery_cannot_refresh_retained_clean_derived_clocks() {
    use statememory::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
    use statememory::storage::put_collector_coverage;
    use statememory::v2_storage::list_all_v2_states;
    let tmp = tempdir().unwrap();
    let db = tmp.path().join("state.db");
    initialize_database(&db).unwrap();
    let time = "2026-12-01T00:00:00Z";
    let later = "2026-12-01T01:00:00Z";
    let collectors = [
        "projects",
        "path",
        "nvm",
        "uv",
        "rustup",
        "project-python-environments",
        "project-descriptors",
    ];
    for collector in collectors {
        put_collector_coverage(
            &db,
            &CoverageRecord::new(
                collector,
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some(time.into()),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    }
    for (subject, source, active) in [
        ("path", "path", true),
        ("nvm", "nvm", false),
        ("uv", "uv", false),
        ("rustup", "rustup", false),
        ("venv", "project-venv", false),
    ] {
        put_observed_state(&db,"runtime",subject,time,&json!({"name":"python3","source":source,"manager":source,"version":"Python 3.12.1","active_on_path":active,"project":"demo"})).unwrap();
    }
    let missing_mise = tmp.path().join("missing-mise");
    statememory::toolchain_scan::run_toolchain_scan_deferred_snapshot(
        &db,
        time,
        Some(&missing_mise),
    )
    .unwrap();
    let before = list_all_v2_states(&db).unwrap();
    assert!(!before.is_empty());
    for collector in ["path", "nvm", "uv", "rustup", "project-python-environments"] {
        put_collector_coverage(
            &db,
            &CoverageRecord::new(
                collector,
                DeliveryMode::Periodic,
                CoverageStatus::Degraded,
                Some(time.into()),
                Some("not-readable".into()),
            )
            .unwrap(),
        )
        .unwrap();
    }
    let outcome = statememory::toolchain_scan::run_toolchain_scan_deferred_snapshot(
        &db,
        later,
        Some(&missing_mise),
    )
    .unwrap();
    assert_eq!(outcome.changes, 0);
    assert_eq!(outcome.removals, 0);
    assert_eq!(
        list_all_v2_states(&db).unwrap(),
        before,
        "retained clean rows under failed discovery must not gain fresh clocks"
    );
}
