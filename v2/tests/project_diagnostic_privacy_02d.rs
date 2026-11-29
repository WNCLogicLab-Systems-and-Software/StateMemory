//! Synthetic, executable-level checks for diagnostic visibility. No real host collection.
use rusqlite::Connection;
use serde_json::{json, Value};
use statememory::storage::{initialize_database, put_observed_state, record_event, NewEvent};
use statememory::v2_storage::{
    initialize_v2_extension, put_v2_coverage, record_v2_event, NewV2Event,
};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

const BASE: &str = "2026-10-01T12:00:00Z";
const HIDDEN: &str = "synthetic-hidden-core-canary";
const VISIBLE: &str = "synthetic-visible-developer";

fn invoke(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_statememoryd"))
        .env_clear()
        .env("HOME", root)
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .current_dir(root)
        .arg(args[0])
        .args(["--config", "config.json", "--project", "demo"])
        .args(&args[1..])
        .output()
        .unwrap()
}

fn run(root: &Path, args: &[&str]) -> Value {
    let output = invoke(root, args);
    assert!(
        output.status.success(),
        "{}: {}",
        args[0],
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn write_config(root: &Path, profiles: &[&str]) {
    fs::write(
        root.join("config.json"),
        json!({
            "database_path": root.join("state/statememory.db"),
            "generated_root": root.join("Generated"),
            "projects_root": root.join("Projects"),
            "project_metadata_path": root.join("projects.json"),
            "profiles": profiles,
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core", "developer", "ai"]
        })
        .to_string(),
    )
    .unwrap();
}

fn v1_event(db: &Path, at: &str, subject: &str, event_type: &str, source: &str) {
    record_event(
        db,
        NewEvent {
            occurred_at: at,
            recorded_at: at,
            event_type,
            category: "software",
            subject,
            source,
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name":subject,"project":"demo"})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
}

fn v2_event(db: &Path, at: &str, source: &str, subject: &str) {
    record_v2_event(
        db,
        NewV2Event {
            occurred_at: at,
            recorded_at: at,
            event_type: "synthetic_change",
            category: "project",
            subject,
            source,
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"status":"changed"})),
            details: None,
        },
    )
    .unwrap();
}

fn seed(root: &Path, include_hidden: bool) -> (Value, Value) {
    fs::create_dir_all(root.join("Projects")).unwrap();
    write_config(root, &["developer"]);
    let db = root.join("state/statememory.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    put_observed_state(&db, "project", "demo", BASE, &json!({"name":"demo"})).unwrap();
    if include_hidden {
        v1_event(&db, BASE, HIDDEN, "software_installed", "apt");
        v2_event(&db, BASE, "statememory-v2-core", HIDDEN);
        put_observed_state(
            &db,
            "runtime",
            "hidden-runtime",
            BASE,
            &json!({"name":"synthetic-hidden-runtime","project":"demo"}),
        )
        .unwrap();
        Connection::open(&db).unwrap().execute("UPDATE observed_states SET attribution_profile='unknown', attribution_status='unresolved' WHERE subject='hidden-runtime'", []).unwrap();
    }
    let checkpoint = run(
        root,
        &[
            "project-checkpoint",
            "--success-source",
            "tests-passed",
            "--observed-at",
            "2026-10-01T12:01:00Z",
        ],
    );
    if include_hidden {
        for (at, subject) in [
            ("2026-10-01T12:02:00Z", "synthetic-hidden-first"),
            ("2026-10-01T12:03:00Z", HIDDEN),
        ] {
            v1_event(&db, at, subject, "software_upgraded", "apt");
            v2_event(&db, at, "statememory-v2-core", subject);
        }
        v2_event(&db, "2026-10-01T12:03:30Z", "unclassified-producer", "demo");
        put_v2_coverage(
            &db,
            "core-hidden-canary",
            "unavailable",
            BASE,
            Some("synthetic-hidden-reason"),
        )
        .unwrap();
        put_v2_coverage(
            &db,
            "ai-hidden-canary",
            "unavailable",
            BASE,
            Some("synthetic-hidden-ai-reason"),
        )
        .unwrap();
    }
    v1_event(
        &db,
        "2026-10-01T12:04:00Z",
        VISIBLE,
        "runtime_state_changed",
        "statememory-scan",
    );
    v2_event(
        &db,
        "2026-10-01T12:04:30Z",
        "statememory-v2-developer",
        "developer-project:demo",
    );
    let outcome = run(
        root,
        &[
            "project-outcome",
            "--kind",
            "tests",
            "--status",
            "failed",
            "--source",
            "cargo-test",
            "--observed-at",
            "2026-10-01T12:05:00Z",
        ],
    );
    (checkpoint, outcome)
}

#[test]
fn disabled_and_unknown_history_cannot_change_ordinary_project_outputs() {
    let clean = tempdir().unwrap();
    let noisy = tempdir().unwrap();
    let (clean_cp, clean_outcome) = seed(clean.path(), false);
    let (noisy_cp, noisy_outcome) = seed(noisy.path(), true);
    assert_eq!(
        clean_cp, noisy_cp,
        "hidden state/revisions changed checkpoint output"
    );
    assert_eq!(
        clean_outcome, noisy_outcome,
        "hidden rows changed outcome reference"
    );
    let args = [
        "project-diagnose",
        "--limit",
        "2",
        "--pre-failure-window-minutes",
        "5",
    ];
    let a = run(clean.path(), &args);
    let b = run(noisy.path(), &args);
    assert_eq!(a, b, "hidden rows changed diagnostic or its references");
    assert_eq!(b["diagnostic"]["timeline_truncated"], false);
    assert_eq!(
        b["diagnostic"]["candidate_changes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        b["diagnostic"]["first_observed_failure_or_degradation"]["event_id"],
        noisy_outcome["outcome"]["event_id"]
    );
    let incidents = run(noisy.path(), &["project-incidents"]);
    assert_eq!(incidents, run(clean.path(), &["project-incidents"]));
    assert_eq!(
        incidents["incidents"][0]["failure"]["event_id"],
        noisy_outcome["outcome"]["event_id"]
    );
    assert!(!b.to_string().contains("synthetic-hidden"));
    let db = noisy.path().join("state/statememory.db");
    let con = Connection::open(&db).unwrap();
    let hidden: i64 = con
        .query_row(
            "SELECT COUNT(*) FROM events WHERE attribution_profile='core'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(hidden >= 3, "retained history was not preserved");
    drop(con);
    write_config(noisy.path(), &["developer", "core"]);
    let expanded = run(noisy.path(), &["project-diagnose", "--limit", "32"]);
    assert!(
        expanded.to_string().contains(HIDDEN),
        "authorized Core evidence was suppressed"
    );
    assert!(!expanded.to_string().contains("synthetic-hidden-ai-reason"));
}

#[test]
fn project_query_profile_override_cannot_restore_disabled_scope() {
    let root = tempdir().unwrap();
    seed(root.path(), true);
    let rejected = invoke(
        root.path(),
        &["project-diagnose", "--profile", "core,developer"],
    );
    assert!(!rejected.status.success());
    assert!(!String::from_utf8_lossy(&rejected.stdout).contains(HIDDEN));
    write_config(root.path(), &["core"]);
    let rejected = invoke(
        root.path(),
        &["project-checkpoint", "--profile", "developer", "--latest"],
    );
    assert!(!rejected.status.success());
}

#[test]
fn ordinary_history_map_and_inventory_cannot_expand_configured_profiles() {
    let root = tempdir().unwrap();
    seed(root.path(), true);
    let config_path = root.path().join("config.json");
    let set_scope = |profiles: &[&str]| {
        write_config(root.path(), profiles);
        let mut cfg: Value = serde_json::from_slice(&fs::read(&config_path).unwrap()).unwrap();
        cfg["historical_access_enabled"] = json!(false);
        fs::write(&config_path, cfg.to_string()).unwrap();
    };
    for command in ["history", "v2-history", "computer-map", "inventory"] {
        let invoke_query = |extra: &[&str]| {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
            cmd.env_clear()
                .env("HOME", root.path())
                .env("STATEMEMORY_DEV", "1")
                .env("STATEMEMORY_ISOLATED", "1")
                .current_dir(root.path())
                .args([command, "--config", "config.json"]);
            if matches!(command, "history" | "v2-history") {
                cmd.arg("--summary");
            }
            cmd.args(extra).output().unwrap()
        };
        set_scope(&["developer"]);
        for scope in ["core", "core,developer"] {
            let denied = invoke_query(&["--profile", scope]);
            assert!(!denied.status.success(), "{command} expanded its scope");
            assert!(!String::from_utf8_lossy(&denied.stdout).contains(HIDDEN));
        }
        for scope in ["developer", ""] {
            let allowed = invoke_query(&["--profile", scope]);
            assert!(
                allowed.status.success(),
                "{command}: {}",
                String::from_utf8_lossy(&allowed.stderr)
            );
        }
        if command != "inventory" {
            let denied = invoke_query(&["--include-historical-disabled"]);
            assert!(
                !denied.status.success(),
                "{command} bypassed historical policy"
            );
        }
        set_scope(&[]);
        assert!(!invoke_query(&["--profile", "developer"]).status.success());
        assert!(invoke_query(&[]).status.success());
        set_scope(&["developer", "core"]);
        assert!(invoke_query(&["--profile", "core"]).status.success());
    }
}
