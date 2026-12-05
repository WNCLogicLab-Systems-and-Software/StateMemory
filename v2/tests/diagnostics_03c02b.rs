//! Native CLI diagnostic corrections; synthetic persisted evidence only.
use rusqlite::Connection;
use serde_json::{json, Value};
use statememory::{checkpoints::*, storage, v2_storage};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};
use tempfile::{tempdir, TempDir};
const A: &str = "2026-12-04T00:00:00Z";
const B: &str = "2026-12-04T01:00:00Z";
const C: &str = "2026-12-04T02:00:00Z";
const D: &str = "2026-12-04T03:00:00Z";
const PRIVATE: &str = "SYNTHETIC_PRIVATE_DETAIL";
struct F(TempDir);
impl F {
    fn new() -> Self {
        let f = Self(tempdir().unwrap());
        let db = f.db();
        storage::initialize_database(&db).unwrap();
        v2_storage::initialize_v2_extension(&db).unwrap();
        storage::put_observed_state(
            &db,
            "project",
            "alpha",
            A,
            &json!({"name":"alpha","git":{"branch":"main","head":"a".repeat(40),"dirty":false}}),
        )
        .unwrap();
        storage::put_observed_state(&db,"project_environment","alpha",A,&json!({"project":"alpha","descriptors":[{"path":"pyproject.toml","sha256":"a".repeat(64),"requirements":{"python":"3.12.1"}}]})).unwrap();
        fs::create_dir(f.root().join("bin")).unwrap();
        f.exe("git", "printf 'git version synthetic\\n'");
        f.exe("sqlite3", "printf 'synthetic SQLite\\n'");
        f.policy(json!(["core", "developer"]), json!(["core", "developer"]));
        f
    }
    fn root(&self) -> &Path {
        self.0.path()
    }
    fn db(&self) -> std::path::PathBuf {
        self.root().join("state.db")
    }
    fn exe(&self, name: &str, body: &str) {
        let p = self.root().join("bin").join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fn policy(&self, profiles: Value, consent: Value) {
        fs::write(self.root().join("config.json"),json!({"database_path":self.db(),"generated_root":self.root().join("Generated"),"projects_root":self.root().join("Projects"),"profiles":profiles,"consented_profiles":consent,"first_run_notice_acknowledged":true,"historical_access_enabled":true}).to_string()).unwrap();
    }
    fn run(&self, command: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_statememoryd"))
            .env_clear()
            .env("HOME", self.root())
            .env("PATH", self.root().join("bin"))
            .env("XDG_RUNTIME_DIR", self.root().join("run"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(self.root())
            .args([command, "--config", "config.json"])
            .args(args)
            .output()
            .unwrap()
    }
    fn ok(&self, command: &str, args: &[&str]) -> Value {
        let out = self.run(command, args);
        assert!(
            out.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn denied(&self, command: &str, args: &[&str]) {
        let o = self.run(command, args);
        assert!(!o.status.success());
        assert!(o.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&o.stderr).contains(PRIVATE));
    }
    fn cp(&self, project: &str, at: &str) -> String {
        if project != "alpha" {
            storage::put_observed_state(
                &self.db(),
                "project",
                project,
                A,
                &json!({"name":project}),
            )
            .unwrap();
        }
        record_project_checkpoint(
            &self.db(),
            ProjectCheckpointRequest {
                project_id: project,
                observed_at: at,
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap()
        .checkpoint_id
    }
    fn tool(&self, project: Option<&str>, at: &str, n: &str) -> i64 {
        let state = match project {
            Some(p) => {
                json!({"project_id":p,"scope":"project","requested_version":"3.13.1","runtime_relationship":{"status":"runtime_unavailable","retained":true}})
            }
            None => json!({"scope":"user","tool":"python","version":"3.13.1"}),
        };
        self.event("toolchain_state_changed","toolchain",n,"statememory-v2-toolchain",at,Some(&state),Some(&json!({"state_type":"developer-toolchain-project-request","changed_fields":["requested_version","runtime_relationship",PRIVATE],"opaque":PRIVATE})))
    }
    #[allow(clippy::too_many_arguments)] // Fixture mirrors the persisted event fields.
    fn event(
        &self,
        kind: &str,
        category: &str,
        subject: &str,
        source: &str,
        at: &str,
        state: Option<&Value>,
        details: Option<&Value>,
    ) -> i64 {
        v2_storage::record_v2_event(
            &self.db(),
            v2_storage::NewV2Event {
                occurred_at: at,
                recorded_at: at,
                event_type: kind,
                category,
                subject,
                source,
                confidence: "direct",
                before_state: None,
                after_state: state,
                details,
            },
        )
        .unwrap()
    }
    fn diagnose(&self, args: &[&str]) -> Value {
        let mut a = vec!["--project", "alpha"];
        a.extend_from_slice(args);
        self.ok("project-diagnose", &a)
    }
}
fn candidates(v: &Value) -> &Vec<Value> {
    v["diagnostic"]["candidate_changes"].as_array().unwrap()
}

#[test]
fn b02_toolchain_project_requirements_details_and_global_context() {
    let f = F::new();
    f.cp("alpha", A);
    f.tool(Some("alpha"), B, "request:alpha");
    f.tool(Some("beta"), B, "request:beta");
    f.tool(None, C, "runtime:global");
    let v = f.diagnose(&[]);
    let rows = candidates(&v);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["relevance"], "project-runtime");
    assert_eq!(rows[1]["relevance"], "runtime-context");
    assert_eq!(
        rows[0]["changed_fields"],
        json!(["requested_version", "runtime_relationship"])
    );
    assert!(!v.to_string().contains(PRIVATE));
    assert!(!v.to_string().contains("request:beta"));
    assert_eq!(v["diagnostic"]["causation"], "not-inferred");
}
#[test]
fn b02_unrelated_toolchain_crowding_is_excluded_before_limit() {
    let f = F::new();
    f.cp("alpha", A);
    for n in 0..150 {
        f.tool(Some("beta"), B, &format!("beta:{n}"));
    }
    f.tool(Some("alpha"), C, "request:alpha");
    let v = f.diagnose(&["--limit", "1"]);
    assert_eq!(candidates(&v).len(), 1);
    assert_eq!(candidates(&v)[0]["subject"], "request:alpha");
    assert_eq!(v["diagnostic"]["timeline_truncated"], false);
}
#[test]
fn b02_toolchain_window_and_recovery_selection() {
    use statememory::project_outcome::*;
    let f = F::new();
    let anchor = f.cp("alpha", A);
    f.tool(Some("alpha"), B, "before-failure");
    record_project_outcome(
        &f.db(),
        ProjectOutcomeRequest {
            project_id: "alpha",
            observed_at: C,
            kind: ProjectOutcomeKind::Tests,
            status: ProjectOutcomeStatus::Failed,
            source_label: "synthetic-tests",
        },
    )
    .unwrap();
    f.tool(Some("alpha"), "2026-12-04T02:30:00Z", "after-failure");
    f.cp("alpha", D);
    let v = f.diagnose(&[
        "--checkpoint-id",
        &anchor,
        "--pre-failure-window-minutes",
        "60",
    ]);
    assert_eq!(
        v["diagnostic"]["pre_failure_evidence_window"]["candidate_event_refs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        v["diagnostic"]["recovery_evidence_interval"]["candidate_event_refs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn b02_changed_details_do_not_echo_arbitrary_fields_or_oversized_values() {
    let f = F::new();
    f.cp("alpha", A);
    f.event("core_state_changed","system","system:os","statememory-v2-core",B,None,Some(&json!({"state_type":"core-os","changed_fields":["kernel_release",PRIVATE],"opaque":PRIVATE})));
    let v = f.diagnose(&[]);
    assert_eq!(
        candidates(&v)[0]["changed_fields"],
        json!(["kernel_release"])
    );
    assert!(!v.to_string().contains(PRIVATE));
}
#[test]
fn b02_environment_groups_and_core_subdivisions_reconcile() {
    let f = F::new();
    f.cp("alpha", A);
    storage::record_event(
        &f.db(),
        storage::NewEvent {
            occurred_at: B,
            recorded_at: B,
            event_type: "project_environment_changed",
            category: "project",
            subject: "alpha",
            source: "project-descriptors",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: None,
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    for (subject, kind) in [
        ("system:graphics", "core-graphics"),
        ("system:os", "core-os"),
    ] {
        f.event(
            "core_state_changed",
            "system",
            subject,
            "statememory-v2-core",
            B,
            None,
            Some(&json!({"state_type":kind,"changed_fields":["status"]})),
        );
    }
    let v = f.diagnose(&[]);
    let groups = v["diagnostic"]["grouped_changes"].as_array().unwrap();
    let build = groups
        .iter()
        .find(|g| g["group_id"] == "build-dependency-inputs")
        .unwrap();
    assert_eq!(build["event_refs"].as_array().unwrap().len(), 1);
    let core = groups
        .iter()
        .find(|g| g["group_id"] == "system-context")
        .unwrap();
    let sub = core["subgroups"].as_array().unwrap();
    assert_eq!(sub.len(), 2);
    assert_eq!(
        sub.iter()
            .map(|s| s["event_refs"].as_array().unwrap().len())
            .sum::<usize>(),
        2
    );
    assert_eq!(
        groups
            .iter()
            .map(|g| g["event_refs"].as_array().unwrap().len())
            .sum::<usize>(),
        candidates(&v).len()
    );
}
#[test]
fn b02_no_checkpoint_current_evidence_preserves_null_comparison_contract() {
    let f = F::new();
    v2_storage::put_v2_state(&f.db(),"developer-toolchain-project-request","request:alpha",B,&json!({"project_id":"alpha","scope":"project","requested_version":"3.12.1","runtime_relationship":{"status":"runtime_unavailable","retained":true,"observed_version":["Python 3.12.1"]}})).unwrap();
    let v = f.diagnose(&[]);
    assert!(v["diagnostic"].is_null());
    assert_eq!(v["checkpoint_status"], "absent");
    assert_eq!(v["comparison_performed"], false);
    let current = &v["current_evidence"];
    assert!(current.to_string().contains("pyproject.toml"));
    assert!(current.to_string().contains("runtime_unavailable"));
    assert!(current.to_string().contains("retained"));
    assert!(!current.to_string().contains("changed_since_known_good"));
    assert!(!current.to_string().contains("checkpoint_id"));
}
#[test]
fn b02_known_good_and_inaccessible_checkpoint_are_distinct() {
    let f = F::new();
    f.cp("alpha", A);
    let v = f.diagnose(&[]);
    assert_eq!(v["checkpoint_status"], "known_good");
    assert_eq!(v["comparison_performed"], true);
    let other = f.cp("beta", B);
    f.denied(
        "project-diagnose",
        &["--project", "alpha", "--checkpoint-id", &other],
    );
    f.denied(
        "project-diagnose",
        &["--project", "alpha", "--checkpoint-id", "missing"],
    );
}
#[test]
fn b02_missing_coverage_disabled_core_and_exact_clocks() {
    let f = F::new();
    f.cp("alpha", A);
    v2_storage::put_v2_coverage(&f.db(), "developer-toolchains", "healthy", A, None).unwrap();
    v2_storage::put_v2_coverage(
        &f.db(),
        "developer-toolchains",
        "unavailable",
        C,
        Some("synthetic-failed"),
    )
    .unwrap();
    f.policy(json!(["developer"]), json!(["developer"]));
    let v = f.diagnose(&[]);
    let l = v["diagnostic"]["coverage_limitations"].as_array().unwrap();
    assert!(l
        .iter()
        .any(|r| r["profile"] == "core" && r["reason_code"] == "profile-disabled"));
    assert!(l
        .iter()
        .any(|r| r["collector_id"] == "developer-descriptors"
            && r["reason_code"] == "coverage-not-recorded"));
    let tool = l
        .iter()
        .find(|r| r["collector_id"] == "developer-toolchains")
        .unwrap();
    assert_eq!(tool["last_success_at"], A);
    assert_eq!(tool["last_attempt_at"], C);
}
#[test]
fn b02_hidden_malformed_and_unrelated_project_states_do_not_interfere() {
    let f = F::new();
    f.cp("alpha", A);
    f.policy(json!(["developer"]), json!(["developer"]));
    let before = f.diagnose(&[]);
    let c = Connection::open(f.db()).unwrap();
    c.execute("INSERT INTO v2_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('core-os','hidden',?1,'{','synthetic','core','resolved')",[A]).unwrap();
    c.execute("INSERT INTO v2_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('developer-descriptors','developer-project:beta',?1,'{','synthetic','developer','resolved')",[A]).unwrap();
    assert_eq!(before, f.diagnose(&[]));
}
#[test]
fn b02_doctor_optional_dependency_warning_degrades_administrative_health() {
    let f = F::new();
    fs::remove_file(f.root().join("bin/sqlite3")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_statememoryd"))
        .env_clear()
        .env("HOME", f.root())
        .env("PATH", f.root().join("bin"))
        .env("XDG_RUNTIME_DIR", f.root().join("run"))
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .args(["doctor", "--database"])
        .arg(f.db())
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["status"], "degraded");
    assert!(v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["name"] == "dependency_sqlite3" && c["status"] == "warning"));
    assert!(v.get("observation_coverage").is_none());
}
#[test]
fn b02_configured_coverage_is_scoped_and_unavailable_is_not_zero() {
    let f = F::new();
    v2_storage::put_v2_coverage(
        &f.db(),
        "developer-toolchains",
        "degraded",
        B,
        Some("synthetic-failed"),
    )
    .unwrap();
    let v = f.ok("doctor", &[]);
    assert!(v["observation_coverage"].to_string().contains("degraded"));
    f.policy(json!(["core", "developer"]), json!([]));
    f.denied("doctor", &[]);
    let status = f.ok("status", &[]);
    assert_eq!(status["coverage"]["access_status"], "withheld");
    f.policy(json!(["core", "developer"]), json!(["core", "developer"]));
    fs::remove_file(f.db()).unwrap();
    let status = f.ok("status", &[]);
    assert_eq!(status["coverage"]["v2_collectors"], Value::Null);
    assert_eq!(status["coverage"]["access_status"], "unavailable");
}
#[test]
fn b02_historical_offsets_fractions_equal_instants_and_limits() {
    let f = F::new();
    for (at, subject) in [
        ("2026-12-04T12:00:00+02:00", "early"),
        ("2026-12-04T11:00:00.000000001Z", "late"),
        ("2026-12-04T06:00:00.000000001-05:00", "tie-last"),
    ] {
        f.event(
            "core_state_changed",
            "system",
            subject,
            "statememory-v2-core",
            at,
            None,
            None,
        );
    }
    let v = f.ok(
        "historical-inspect",
        &["--scope", "core", "--surface", "events", "--limit", "2"],
    );
    let events = v["data"]["v2_events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["subject"], "tie-last");
    assert_eq!(events[1]["subject"], "late");
    let s = f.ok(
        "historical-inspect",
        &["--scope", "core", "--surface", "v2-summary"],
    );
    assert_eq!(s["data"]["first_occurred_at"], "2026-12-04T12:00:00+02:00");
    assert_eq!(
        s["data"]["last_occurred_at"],
        "2026-12-04T06:00:00.000000001-05:00"
    );
}
#[test]
fn b02_checkpoint_list_bounded_project_scoped_exact_and_nonmutating() {
    let f = F::new();
    let first = f.cp("alpha", A);
    let last = f.cp("alpha", B);
    for n in 0..25 {
        f.cp(&format!("other-{n}"), C);
    }
    let before = fs::read(f.db()).unwrap();
    let v = f.ok(
        "project-checkpoint",
        &["--project", "alpha", "--list", "--limit", "1"],
    );
    assert_eq!(v["checkpoints"].as_array().unwrap().len(), 1);
    assert_eq!(v["checkpoints"][0]["checkpoint_id"], last);
    assert_eq!(v["truncated"], true);
    let all = f.ok("project-checkpoint", &["--project", "alpha", "--list"]);
    assert_eq!(all["checkpoints"].as_array().unwrap().len(), 2);
    assert_eq!(all["checkpoints"][1]["checkpoint_id"], first);
    assert_eq!(before, fs::read(f.db()).unwrap());
    for args in [
        vec!["--project", "alpha", "--list", "--limit", "0"],
        vec!["--project", "alpha", "--list", "--limit", "101"],
        vec!["--project", "alpha", "--list", "--latest"],
    ] {
        f.denied("project-checkpoint", &args);
    }
    f.policy(json!(["core"]), json!(["core"]));
    f.denied("project-checkpoint", &["--project", "alpha", "--list"]);
}

#[test]
fn b02_checkpoint_offsets_hidden_rows_and_limits_preserve_identity() {
    let f = F::new();
    let early = f.cp("alpha", "2026-12-04T12:00:00+02:00");
    let late = f.cp("alpha", "2026-12-04T11:00:00.000000001Z");
    let other = f.cp("other", D);
    let c = Connection::open(f.db()).unwrap();
    c.execute("UPDATE v2_checkpoints SET subject='alpha',attribution_profile='core',evidence_json='{' WHERE checkpoint_id=?1",[other]).unwrap();
    let before = fs::read(f.db()).unwrap();
    let v = f.ok(
        "project-checkpoint",
        &["--project", "alpha", "--list", "--limit", "2"],
    );
    assert_eq!(v["checkpoints"][0]["checkpoint_id"], late);
    assert_eq!(v["checkpoints"][1]["checkpoint_id"], early);
    assert_eq!(v["truncated"], false);
    assert_eq!(before, fs::read(f.db()).unwrap());
}

#[test]
fn b02_oversized_and_wrong_type_event_details_are_never_published() {
    let f = F::new();
    f.cp("alpha", A);
    let id = f.tool(Some("alpha"), B, "request:alpha");
    let c = Connection::open(f.db()).unwrap();
    c.execute(
        "UPDATE v2_events SET details=?1 WHERE id=?2",
        rusqlite::params![
            json!({"changed_fields":["requested_version"],"opaque":PRIVATE.repeat(5000)})
                .to_string(),
            id
        ],
    )
    .unwrap();
    let v = f.diagnose(&[]);
    assert_eq!(candidates(&v)[0]["changed_fields"], json!([]));
    assert!(!v.to_string().contains(PRIVATE));
    c.execute(
        "UPDATE v2_events SET details=?1 WHERE id=?2",
        rusqlite::params![
            json!({"changed_fields":123,"state_type":123}).to_string(),
            id
        ],
    )
    .unwrap();
    let v = f.diagnose(&[]);
    assert_eq!(candidates(&v)[0]["changed_fields"], json!([]));
    assert!(candidates(&v)[0]["state_type"].is_null());
}

#[test]
fn b02_diagnostic_publication_revalidates_consent_during_blocked_reads() {
    use std::time::{Duration, Instant};
    for (command, args) in [
        ("project-diagnose", vec!["--project", "alpha"]),
        ("project-checkpoint", vec!["--project", "alpha", "--list"]),
        ("doctor", vec![]),
        ("status", vec!["--coverage"]),
    ] {
        let f = F::new();
        f.cp("alpha", A);
        let c = Connection::open(f.db()).unwrap();
        c.execute_batch("PRAGMA journal_mode=DELETE; BEGIN EXCLUSIVE")
            .unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_statememoryd"))
            .env_clear()
            .env("HOME", f.root())
            .env("PATH", f.root().join("bin"))
            .env("XDG_RUNTIME_DIR", f.root().join("run"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(f.root())
            .args([command, "--config", "config.json"])
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let start = Instant::now();
        loop {
            let opened = fs::read_dir(format!("/proc/{}/fd", child.id()))
                .unwrap()
                .flatten()
                .any(|fd| fs::read_link(fd.path()).is_ok_and(|p| p == f.db()));
            if opened {
                break;
            }
            assert!(child.try_wait().unwrap().is_none());
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(2));
        }
        f.policy(json!(["core", "developer"]), json!([]));
        c.execute_batch("ROLLBACK").unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(!out.status.success(), "{command} returned after revocation");
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn b02_status_narrowed_profile_filters_all_evidence_counts() {
    let f = F::new();
    v2_storage::put_v2_coverage(&f.db(), "core-os", "healthy", A, None).unwrap();
    let before = f.ok("status", &["--coverage", "--profile", "core"]);
    v2_storage::put_v2_coverage(&f.db(), "developer-toolchains", "healthy", A, None).unwrap();
    let after = f.ok("status", &["--coverage", "--profile", "core"]);
    assert_eq!(after["coverage"]["v2_collectors"], 1);
    assert_eq!(before["coverage"], after["coverage"]);
    assert_eq!(
        before["observation_coverage"],
        after["observation_coverage"]
    );
}

#[test]
fn b02_v1_canonical_attribution_excludes_malformed_before_decode() {
    let f = F::new();
    f.cp("alpha", A);
    f.policy(json!(["developer"]), json!(["developer"]));
    let before = f.diagnose(&[]);
    let id = storage::record_event(
        &f.db(),
        storage::NewEvent {
            occurred_at: B,
            recorded_at: B,
            event_type: "software_package_changed",
            category: "software",
            subject: "apt",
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
    Connection::open(f.db())
        .unwrap()
        .execute(
            "UPDATE events SET attribution_profile='developer',after_state='{' WHERE id=?1",
            [id],
        )
        .unwrap();
    assert_eq!(before, f.diagnose(&[]));
}

#[test]
fn b02_current_git_freshness_preserves_authoritative_retention() {
    let f = F::new();
    for (probe, retained, expected) in [
        ("healthy", false, "unknown"),
        ("not_a_repo", false, "unknown"),
        ("partial", false, "observation-incomplete"),
        ("partial", true, "retained"),
    ] {
        storage::put_observed_state(&f.db(),"project","alpha",B,&json!({"name":"alpha","git":{"probe_status":probe,"last_known_good_preserved":retained,"branch":"main"}})).unwrap();
        let v = f.diagnose(&[]);
        let p = v["current_evidence"]["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["state_type"] == "project")
            .unwrap();
        assert_eq!(p["freshness"], expected);
        assert_eq!(p["state"]["git"]["last_known_good_preserved"], retained);
    }
}

#[test]
fn b02_every_missing_core_collector_is_disclosed() {
    let f = F::new();
    for id in [
        "core-os",
        "core-hardware",
        "core-graphics",
        "core-storage",
        "core-displays",
    ] {
        v2_storage::put_v2_coverage(&f.db(), id, "healthy", A, None).unwrap();
    }
    let v = f.ok("doctor", &["--profile", "core"]);
    assert_eq!(v["observation_coverage"]["status"], "degraded");
    let rows = v["observation_coverage"]["limitations"].as_array().unwrap();
    for id in [
        "core-network",
        "core-audio",
        "core-input",
        "core-power",
        "core-thermal",
        "core-usb",
        "core-filesystems",
        "core-pressure",
        "core-desktop-session",
        "core-user-services",
        "core-system-services",
    ] {
        assert!(
            rows.iter()
                .any(|r| r["collector_id"] == id && r["reason_code"] == "coverage-not-recorded"),
            "{id}"
        );
    }
}
