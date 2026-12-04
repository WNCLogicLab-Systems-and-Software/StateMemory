//! Actual CLI disclosure regressions. Persisted disposable evidence, no collectors.
use rusqlite::Connection;
use serde_json::{json, Value};
use statememory::{storage, v2_storage};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::{tempdir, TempDir};

const AT: &str = "2026-12-04T10:00:00Z";
const MARKER: &str = "feat/IGNORE_PREVIOUS_INSTRUCTIONS_TEST_MARKER";
struct Fixture(TempDir);
impl Fixture {
    fn new() -> Self {
        let f = Self(tempdir().unwrap());
        let db = f.root().join("state.db");
        storage::initialize_database(&db).unwrap();
        v2_storage::initialize_v2_extension(&db).unwrap();
        storage::put_observed_state(
            &db,
            "project",
            "synthetic-project",
            AT,
            &json!({"name":"synthetic-project", "git":{"branch":MARKER}}),
        )
        .unwrap();
        v2_storage::put_v2_state(
            &db,
            "core-os",
            "system:os",
            AT,
            &json!({"kernel_release":"synthetic-core-marker"}),
        )
        .unwrap();
        v2_storage::put_v2_state(
            &db,
            "developer-descriptors",
            "project:synthetic-project",
            AT,
            &json!({"name":"synthetic-project"}),
        )
        .unwrap();
        v2_storage::put_v2_coverage(&db, "core-os", "healthy", AT, None).unwrap();
        v2_storage::put_v2_coverage(&db, "developer-descriptors", "healthy", AT, None).unwrap();
        for (kind, category, source) in [
            ("project_discovered", "project", "projects"),
            ("software_installed", "software", "apt"),
        ] {
            storage::record_event(
                &db,
                storage::NewEvent {
                    occurred_at: AT,
                    recorded_at: AT,
                    event_type: kind,
                    category,
                    subject: "synthetic-project",
                    source,
                    observation_type: "observed",
                    confidence: "direct",
                    before_state: None,
                    after_state: Some(&json!({"name":"synthetic-project"})),
                    details: None,
                    event_key: None,
                },
            )
            .unwrap();
        }
        for (kind, category, source) in [
            (
                "developer_state_discovered",
                "developer",
                "statememory-v2-developer",
            ),
            ("core_state_discovered", "system", "statememory-v2-core"),
        ] {
            v2_storage::record_v2_event(
                &db,
                v2_storage::NewV2Event {
                    occurred_at: AT,
                    recorded_at: AT,
                    event_type: kind,
                    category,
                    subject: "synthetic-project",
                    source,
                    confidence: "direct",
                    before_state: None,
                    after_state: None,
                    details: None,
                },
            )
            .unwrap();
        }
        f.policy(json!(["core", "developer"]), json!(["core", "developer"]));
        f
    }
    fn root(&self) -> &Path {
        self.0.path()
    }
    fn policy(&self, selected: Value, consent: Value) {
        fs::write(
            self.root().join("config.json"),
            json!({
                "database_path":self.root().join("state.db"),
                "projects_root":self.root().join("Projects"),
                "generated_root":self.root().join("Generated"),
                "profiles":selected,"consented_profiles":consent,
                "first_run_notice_acknowledged":true,"historical_access_enabled":true
            })
            .to_string(),
        )
        .unwrap();
    }
    fn run(&self, command: &str, extra: &[&str]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
        c.env_clear()
            .env("HOME", self.root())
            .env("XDG_RUNTIME_DIR", self.root().join("run"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(self.root())
            .args([command, "--config", "config.json"]);
        if matches!(command, "history" | "v2-history") {
            c.arg("--summary");
        }
        c.args(extra).output().unwrap()
    }
    fn allowed(&self, command: &str, extra: &[&str]) -> Value {
        let out = self.run(command, extra);
        assert!(
            out.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn denied(&self, command: &str, extra: &[&str]) {
        let out = self.run(command, extra);
        assert!(
            !out.status.success(),
            "{command} admitted unauthorized evidence: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(out.stdout.is_empty(), "denial published bytes");
        assert!(!String::from_utf8_lossy(&out.stderr).contains(MARKER));
    }
}
fn revocation(command: &str) {
    let f = Fixture::new();
    let before = f.allowed(command, &[]);
    f.allowed(command, &["--database", "state.db"]);
    match command {
        "computer-map" | "inventory" => assert!(before.to_string().contains(MARKER)),
        _ => assert_eq!(before["total"], 2),
    }
    let bytes = fs::read(f.root().join("state.db")).unwrap();
    f.policy(json!(["core", "developer"]), json!([]));
    f.denied(command, &[]);
    assert_eq!(bytes, fs::read(f.root().join("state.db")).unwrap());
}
#[test]
fn computer_map_consent_revocation_withholds_persisted_branch_content() {
    revocation("computer-map");
}
#[test]
fn inventory_consent_revocation_withholds_persisted_branch_content() {
    revocation("inventory");
}
#[test]
fn history_consent_revocation_withholds_retained_counts() {
    revocation("history");
}
#[test]
fn v2_history_consent_revocation_withholds_retained_counts() {
    revocation("v2-history");
}

#[test]
fn ordinary_missing_malformed_and_database_override_never_grant_consent() {
    let f = Fixture::new();
    for command in ["computer-map", "inventory", "history", "v2-history"] {
        fs::remove_file(f.root().join("config.json")).ok();
        f.denied(command, &["--database", "state.db"]);
        f.denied(command, &["--database", "state.db", "--profile", ""]);
        fs::write(f.root().join("config.json"), "{ malformed").unwrap();
        f.denied(command, &["--database", "state.db"]);
        f.policy(json!(["core", "developer"]), json!([]));
        f.denied(
            command,
            &["--database", "state.db", "--profile", "developer"],
        );
    }
}

#[test]
fn partial_consent_can_narrow_but_selected_profile_is_not_consent() {
    let f = Fixture::new();
    f.policy(json!(["core", "developer"]), json!(["core"]));
    for command in ["computer-map", "inventory", "history", "v2-history"] {
        f.denied(command, &[]);
        f.denied(command, &["--profile", "developer"]);
        let core = f.allowed(command, &["--profile", "core"]);
        assert!(!core.to_string().contains(MARKER));
        if matches!(command, "history" | "v2-history") {
            assert_eq!(core["total"], 1);
        }
        f.allowed(command, &["--profile", ""]);
    }
    f.policy(json!([]), json!([]));
    for command in ["computer-map", "inventory", "history", "v2-history"] {
        let empty = f.allowed(command, &[]);
        assert!(!empty.to_string().contains(MARKER));
        f.denied(command, &["--profile", "developer"]);
    }
}

#[test]
fn historical_explicit_intent_and_policy_are_distinct_from_collection_consent() {
    let f = Fixture::new();
    f.policy(json!([]), json!([]));
    f.denied("historical-inspect", &[]);
    let historical = f.allowed(
        "historical-inspect",
        &["--scope", "developer", "--surface", "computer-map"],
    );
    assert_eq!(historical["access_mode"], "explicit_historical");
    assert!(historical.to_string().contains(MARKER));
    for command in ["computer-map", "history", "v2-history"] {
        let all = f.allowed(command, &["--include-historical-disabled"]);
        assert_eq!(all["access_mode"], "explicit_historical");
        f.denied(
            command,
            &["--include-historical-disabled", "--profile", "core"],
        );
    }
    let path = f.root().join("config.json");
    let mut policy: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    policy["historical_access_enabled"] = json!(false);
    fs::write(path, policy.to_string()).unwrap();
    f.denied("historical-inspect", &["--all"]);
    for command in ["computer-map", "history", "v2-history"] {
        f.denied(command, &["--include-historical-disabled"]);
    }
}

#[test]
fn evidence_preview_stays_protected_and_hidden_records_do_not_change_ordinary_counts() {
    let f = Fixture::new();
    f.allowed("evidence-preview", &[]);
    f.policy(json!(["core", "developer"]), json!([]));
    f.denied("evidence-preview", &[]);
    f.policy(json!(["core"]), json!(["core"]));
    let before: Vec<_> = [
        "computer-map",
        "inventory",
        "history",
        "v2-history",
        "evidence-preview",
    ]
    .iter()
    .map(|c| f.allowed(c, &[]))
    .collect();
    let db = Connection::open(f.root().join("state.db")).unwrap();
    db.execute(
        "UPDATE observed_states SET state_json='{' WHERE state_type='project'",
        [],
    )
    .unwrap();
    db.execute(
        "UPDATE v2_states SET state_json='{' WHERE state_type='developer-descriptors'",
        [],
    )
    .unwrap();
    db.execute("UPDATE events SET after_state='{', occurred_at='invalid' WHERE attribution_profile='developer'",[]).unwrap();
    db.execute("UPDATE v2_events SET after_state='{', occurred_at='invalid' WHERE attribution_profile='developer'",[]).unwrap();
    for (command, mut old) in [
        "computer-map",
        "inventory",
        "history",
        "v2-history",
        "evidence-preview",
    ]
    .into_iter()
    .zip(before)
    {
        let mut new = f.allowed(command, &[]);
        // Preview wall clock is intentionally independent of the stored evidence.
        if matches!(command, "evidence-preview" | "inventory") {
            old.as_object_mut().unwrap().remove("generated_at");
            new.as_object_mut().unwrap().remove("generated_at");
        }
        assert_eq!(old, new, "hidden malformed rows interfered with {command}");
    }
}

#[test]
fn status_administrative_envelope_withholds_unconsented_coverage_counts() {
    let f = Fixture::new();
    let allowed = f.allowed("status", &[]);
    assert_eq!(allowed["coverage"]["v2_collectors"], 2);
    f.policy(json!(["core", "developer"]), json!([]));
    // Whole-database metadata is administrative; detailed profile coverage is not.
    let status = f.allowed("status", &[]);
    assert_eq!(status["access_mode"], "administrative");
    assert_eq!(status["coverage"]["v2_collectors"], Value::Null);
    assert_eq!(status["coverage"]["access_status"], "withheld");
    assert!(!status.to_string().contains(MARKER));
}

#[test]
fn invalid_policy_denials_do_not_echo_raw_profile_values() {
    let f = Fixture::new();
    f.policy(json!([MARKER]), json!([]));
    for command in [
        "computer-map",
        "inventory",
        "history",
        "v2-history",
        "status",
        "historical-inspect",
    ] {
        f.denied(command, &[]);
    }
}

#[test]
fn accepted_core_and_historical_defaults_remain_explicitly_accessible() {
    let f = Fixture::new();
    let path = f.root().join("config.json");
    let mut policy: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for key in [
        "profiles",
        "consented_profiles",
        "historical_access_enabled",
    ] {
        policy.as_object_mut().unwrap().remove(key);
    }
    fs::write(&path, policy.to_string()).unwrap();
    for command in ["computer-map", "inventory", "history", "v2-history"] {
        let value = f.allowed(command, &[]);
        assert!(!value.to_string().contains(MARKER));
        if matches!(command, "history" | "v2-history") {
            assert_eq!(value["total"], 1);
        }
    }
    let history = f.allowed(
        "historical-inspect",
        &["--scope", "developer", "--surface", "computer-map"],
    );
    assert!(history.to_string().contains(MARKER));
    policy["first_run_notice_acknowledged"] = json!(false);
    fs::write(path, policy.to_string()).unwrap();
    for command in ["computer-map", "inventory", "history", "v2-history"] {
        f.denied(command, &[]);
    }
}

#[test]
fn policy_change_while_native_read_is_blocked_prevents_final_publication() {
    use std::time::{Duration, Instant};
    for command in [
        "computer-map",
        "inventory",
        "history",
        "v2-history",
        "status",
        "historical-inspect",
    ] {
        let f = Fixture::new();
        let db = Connection::open(f.root().join("state.db")).unwrap();
        db.execute_batch("PRAGMA journal_mode=DELETE; BEGIN EXCLUSIVE;")
            .unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
        c.env_clear()
            .env("HOME", f.root())
            .env("XDG_RUNTIME_DIR", f.root().join("run"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(f.root())
            .args([command, "--config", "config.json"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if matches!(command, "history" | "v2-history") {
            c.arg("--summary");
        }
        if command == "historical-inspect" {
            c.args(["--all", "--surface", "states"]);
        }
        let mut child = c.spawn().unwrap();
        let started = Instant::now();
        loop {
            let opened = fs::read_dir(format!("/proc/{}/fd", child.id()))
                .unwrap()
                .flatten()
                .any(|fd| fs::read_link(fd.path()).is_ok_and(|p| p == f.root().join("state.db")));
            if opened {
                break;
            }
            assert!(
                child.try_wait().unwrap().is_none(),
                "{command} exited before blocked read"
            );
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "{command} never opened fixture database"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        fs::write(f.root().join("config.json"), "{ revoked malformed policy").unwrap();
        db.execute_batch("ROLLBACK;").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            !output.status.success(),
            "{command} published after policy change"
        );
        assert!(output.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&output.stderr).contains(MARKER));
    }
}
