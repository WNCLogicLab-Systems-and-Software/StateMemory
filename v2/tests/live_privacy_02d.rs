//! Synthetic live privacy regressions. No operational workstation data.
use serde_json::{json, Value};
use statememory::authorization::SharedPolicyState;
use statememory::config::load_observer_config;
use statememory::live_server::LiveEventServer;
use statememory::profile::Profile;
use statememory::protocol::{validate_live_event, LIVE_SCHEMA_VERSION};
use statememory::storage::{initialize_database, record_event, visible_v1_revision, NewEvent};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn event(db: &Path, kind: &str, category: &str, subject: &str) -> i64 {
    record_event(
        db,
        NewEvent {
            occurred_at: "2026-01-01T00:00:00Z",
            recorded_at: "2026-01-01T00:00:00Z",
            event_type: kind,
            category,
            subject,
            source: "statememory",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: None,
            details: None,
            event_key: None,
        },
    )
    .unwrap()
}

#[test]
fn ordinary_revision_does_not_reveal_hidden_predecessor() {
    let root = tempdir().unwrap();
    let db = root.path().join("state.db");
    initialize_database(&db).unwrap();
    event(&db, "project_discovered", "project", "hidden");
    event(&db, "hardware_discovered", "hardware", "visible");
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection.execute("UPDATE events SET attribution_profile='developer', attribution_status='resolved' WHERE subject='hidden'", []).unwrap();
    connection.execute("UPDATE events SET attribution_profile='core', attribution_status='resolved' WHERE subject='visible'", []).unwrap();
    assert_eq!(visible_v1_revision(&db, &[Profile::Core]).unwrap(), 1);
}

fn config(root: &Path) -> Value {
    json!({
        "database_path": root.join("state.db"),
        "projects_root": root.join("projects"),
        "generated_root": root.join("generated"),
        "project_metadata_path": root.join("projects.json"),
        "profiles": ["developer"],
        "first_run_notice_acknowledged": true,
        "consented_profiles": ["developer"]
    })
}

fn wait_for_clients(server: &LiveEventServer, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while server.client_count() != count && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(server.client_count(), count);
}

fn read_wire(reader: &mut BufReader<UnixStream>) -> Value {
    let mut line = String::new();
    assert!(reader.read_line(&mut line).unwrap() > 0);
    let wire: Value = serde_json::from_str(&line).unwrap();
    validate_live_event(&wire).unwrap();
    wire
}

#[test]
fn actual_listener_filters_hidden_rows_and_revokes_existing_subscriptions() {
    let root = tempdir().unwrap();
    let db = root.path().join("state.db");
    initialize_database(&db).unwrap();
    let first = event(
        &db,
        "project_discovered",
        "project",
        "synthetic-visible-first",
    );
    let hidden = event(&db, "software_installed", "software", "synthetic-hidden");
    let second = event(
        &db,
        "project_discovered",
        "project",
        "synthetic-visible-second",
    );
    assert!(second > first + 1);
    let cfg_path = root.path().join("config.json");
    let mut cfg = config(root.path());
    fs::write(&cfg_path, cfg.to_string()).unwrap();
    let admitted = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
    let policy = Arc::new(SharedPolicyState::new(admitted, false, None, None, None).unwrap());
    let (_, _, generation) = policy.authorized_snapshot().unwrap();
    let socket = root.path().join("runtime/live.sock");
    let mut server = LiveEventServer::with_policy(&socket, Arc::clone(&policy));
    server.start().unwrap();
    let client = UnixStream::connect(&socket).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut reader = BufReader::new(client);
    wait_for_clients(&server, 1);
    server
        .publish_authorized_event_ids(&db, &[first, hidden, second], generation)
        .unwrap();
    let a = read_wire(&mut reader);
    let b = read_wire(&mut reader);
    assert_eq!(a["schema_version"], LIVE_SCHEMA_VERSION);
    assert_eq!(a["revision"], 1);
    assert_eq!(b["revision"], 2);
    assert_eq!(b["event_id"], "sm-visible-2");
    assert_eq!(b["subject"], "synthetic-visible-second");
    assert!(
        server.publish(&a).is_err(),
        "raw publication must not bypass policy"
    );

    // The live server itself notices a policy change even with no producer or
    // observation activity. An idle client is disconnected too.
    cfg["profiles"] = json!([]);
    fs::write(&cfg_path, cfg.to_string()).unwrap();
    wait_for_clients(&server, 0);
    let mut byte = [0];
    assert_eq!(reader.read(&mut byte).unwrap(), 0);

    cfg["profiles"] = json!(["developer"]);
    fs::write(&cfg_path, cfg.to_string()).unwrap();
    let (_, _, restored) = policy.authorized_snapshot().unwrap();
    assert_ne!(restored, generation);
    let client = UnixStream::connect(&socket).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut fresh = BufReader::new(client);
    wait_for_clients(&server, 1);
    server
        .publish_authorized_event_ids(&db, &[first], generation)
        .unwrap();
    server
        .publish_authorized_event_ids(&db, &[second], restored)
        .unwrap();
    assert_eq!(read_wire(&mut fresh)["subject"], "synthetic-visible-second");

    // Invalid config also revokes the existing subscription.
    fs::write(&cfg_path, "{ invalid").unwrap();
    wait_for_clients(&server, 0);
    assert_eq!(fresh.read(&mut byte).unwrap(), 0);
    assert!(policy.authorized_snapshot().is_err());
    server.close();
}

#[test]
fn unreadable_source_recovers_without_reusing_admission_generation() {
    let root = tempdir().unwrap();
    let cfg_path = root.path().join("config.json");
    let bytes = config(root.path()).to_string();
    fs::write(&cfg_path, &bytes).unwrap();
    let admitted = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
    let policy = SharedPolicyState::new(admitted, false, None, None, None).unwrap();
    let (_, _, original) = policy.authorized_snapshot().unwrap();
    fs::remove_file(&cfg_path).unwrap();
    fs::create_dir(&cfg_path).unwrap(); // deterministic unreadable-as-file, even as root
    assert!(policy.reload_if_changed());
    assert!(policy.authorized_snapshot().is_err());
    fs::remove_dir(&cfg_path).unwrap();
    fs::write(&cfg_path, &bytes).unwrap();
    let (_, auth, restored) = policy.authorized_snapshot().unwrap();
    assert_ne!(original, restored);
    assert_eq!(auth.authorized_profiles(), &[Profile::Developer]);
}
