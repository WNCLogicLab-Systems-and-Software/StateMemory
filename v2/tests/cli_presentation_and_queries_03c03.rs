//! Native CLI presentation, bounded ordinary history timeline, and Computer Map/Inventory bounds acceptance controls (03C-03).
//! Uses disposable synthetic fixtures and offline seccomp guards only; no AI, BEAR, Obsidian, network, or owner paths.
use rusqlite::Connection;
use serde_json::{json, Value};
use statememory::{checkpoints::*, storage, v2_storage};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::{tempdir, TempDir};

const T0: &str = "2026-12-04T00:00:00.100000000Z";
const T1_OFFSET: &str = "2026-12-03T19:00:00.200000001-05:00"; // 00:00:00.200000001Z
const T2_OFFSET: &str = "2026-12-04T02:00:00.300000002+02:00"; // 00:00:00.300000002Z
const T3: &str = "2026-12-04T00:00:00.400000003Z";
const T4: &str = "2026-12-04T00:00:00.500000004Z";
const PRIVATE_CANARY: &str = "SYNTHETIC_03C03_PRIVATE_CANARY";

// Child-only seccomp BPF filter: denies AF_UNIX/AF_INET socket creation and connect without host changes.
unsafe fn deny_network() -> std::io::Result<()> {
    let mut filter = [
        libc::sock_filter {
            code: 0x20,
            jt: 0,
            jf: 0,
            k: 0,
        },
        libc::sock_filter {
            code: 0x15,
            jt: 0,
            jf: 1,
            k: libc::SYS_socket as u32,
        },
        libc::sock_filter {
            code: 0x06,
            jt: 0,
            jf: 0,
            k: 0x00050000 | libc::EPERM as u32,
        },
        libc::sock_filter {
            code: 0x15,
            jt: 0,
            jf: 1,
            k: libc::SYS_connect as u32,
        },
        libc::sock_filter {
            code: 0x06,
            jt: 0,
            jf: 0,
            k: 0x00050000 | libc::EPERM as u32,
        },
        libc::sock_filter {
            code: 0x06,
            jt: 0,
            jf: 0,
            k: 0x7fff0000,
        },
    ];
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };
    if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
        || libc::prctl(libc::PR_SET_SECCOMP, 2, &program) != 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

struct Fixture {
    _tmp: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let f = Self {
            _tmp: tempdir().unwrap(),
        };
        let db = f.db();
        storage::initialize_database(&db).unwrap();
        v2_storage::initialize_v2_extension(&db).unwrap();
        fs::create_dir_all(f.root().join("bin")).unwrap();
        fs::create_dir_all(f.root().join("run")).unwrap();
        fs::set_permissions(f.root().join("run"), fs::Permissions::from_mode(0o700)).unwrap();
        f.exe("git", "printf 'git version synthetic\\n'");
        f.exe("sqlite3", "printf 'synthetic SQLite\\n'");
        f.policy(
            json!(["core", "developer", "ai"]),
            json!(["core", "developer", "ai"]),
        );
        storage::put_observed_state(
            &db,
            "project",
            "alpha",
            T0,
            &json!({
                "name": "alpha",
                "language": "python",
                "git": {
                    "is_repo": true,
                    "branch": "main",
                    "head": "1".repeat(40),
                    "dirty": false,
                    "probe_status": "healthy"
                }
            }),
        )
        .unwrap();
        storage::put_observed_state(
            &db,
            "project_environment",
            "alpha",
            T0,
            &json!({
                "project": "alpha",
                "descriptors": [{"path": "pyproject.toml", "sha256": "a".repeat(64)}],
                "requirements": {"python": "==3.12.1"}
            }),
        )
        .unwrap();
        v2_storage::put_v2_state(
            &db,
            "core-os",
            "system:os",
            T0,
            &json!({"kernel_release": "1.0-synthetic", "distro": "Synthetic Linux"}),
        )
        .unwrap();
        v2_storage::put_v2_state(
            &db,
            "developer-descriptors",
            "developer-project:alpha",
            T0,
            &json!({"project_id": "alpha", "descriptors": [{"path": "pyproject.toml", "sha256": "a".repeat(64)}]}),
        )
        .unwrap();
        v2_storage::put_v2_state(
            &db,
            "developer-toolchain-project-request",
            "project-request:alpha",
            T0,
            &json!({
                "project_id": "alpha",
                "tool": "python",
                "requested_version": "3.12.1",
                "runtime_relationship": {
                    "status": "observed_compatible",
                    "observed_version": "3.12.1",
                    "retained": false,
                    "causation": "not-inferred"
                }
            }),
        )
        .unwrap();
        v2_storage::put_v2_state(
            &db,
            "ai-ollama-model",
            "synthetic-model:latest",
            T0,
            &json!({"name": "synthetic-model:latest", "digest": "sha256:0000"}),
        )
        .unwrap();
        v2_storage::put_v2_coverage(&db, "core-os", "healthy", T0, None).unwrap();
        v2_storage::put_v2_coverage(&db, "core-hardware", "healthy", T0, None).unwrap();
        v2_storage::put_v2_coverage(&db, "developer-descriptors", "healthy", T0, None).unwrap();
        v2_storage::put_v2_coverage(&db, "developer-toolchains", "healthy", T0, None).unwrap();
        v2_storage::put_v2_coverage(&db, "ai-ollama-installed", "healthy", T0, None).unwrap();
        storage::put_collector_coverage(
            &db,
            &statememory::coverage::CoverageRecord::new(
                "projects",
                statememory::coverage::DeliveryMode::Periodic,
                statememory::coverage::CoverageStatus::Healthy,
                Some(T0.to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();
        f
    }

    fn root(&self) -> &Path {
        self._tmp.path()
    }

    fn db(&self) -> PathBuf {
        self.root().join("state.db")
    }

    fn exe(&self, name: &str, body: &str) {
        let p = self.root().join("bin").join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn policy(&self, profiles: Value, consent: Value) {
        fs::write(
            self.root().join("config.json"),
            json!({
                "database_path": self.db(),
                "generated_root": self.root().join("Generated"),
                "projects_root": self.root().join("Projects"),
                "profiles": profiles,
                "consented_profiles": consent,
                "first_run_notice_acknowledged": true,
                "historical_access_enabled": true
            })
            .to_string(),
        )
        .unwrap();
    }

    fn run_offline(&self, command: &str, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
        cmd.env_clear()
            .env("HOME", self.root())
            .env("PATH", self.root().join("bin"))
            .env("XDG_RUNTIME_DIR", self.root().join("run"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(self.root())
            .args([command, "--config", "config.json"])
            .args(args);
        unsafe {
            cmd.pre_exec(|| deny_network());
        }
        cmd.output().unwrap()
    }

    fn ok_json(&self, command: &str, args: &[&str]) -> Value {
        let out = self.run_offline(command, args);
        assert!(
            out.status.success(),
            "{command} {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn ok_text(&self, command: &str, args: &[&str]) -> String {
        let out = self.run_offline(command, args);
        assert!(
            out.status.success(),
            "{command} {args:?} text failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            serde_json::from_str::<Value>(&text).is_err(),
            "{command} --format text unexpectedly emitted JSON: {text}"
        );
        text
    }

    fn denied(&self, command: &str, args: &[&str]) -> String {
        let out = self.run_offline(command, args);
        assert!(
            !out.status.success(),
            "{command} {args:?} unexpectedly succeeded: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(out.stdout.is_empty());
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!err.contains(PRIVATE_CANARY));
        err
    }

    fn record_checkpoint(&self, project: &str, at: &str) -> String {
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

    fn seed_events_both_streams(&self) {
        let db = self.db();
        storage::record_event(
            &db,
            storage::NewEvent {
                occurred_at: T0,
                recorded_at: T0,
                event_type: "project_discovered",
                category: "project",
                subject: "alpha",
                source: "projects",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"name": "alpha"})),
                details: None,
                event_key: Some("v1-alpha-0"),
            },
        )
        .unwrap();
        storage::record_event(
            &db,
            storage::NewEvent {
                occurred_at: T1_OFFSET,
                recorded_at: T1_OFFSET,
                event_type: "project_state_changed",
                category: "project",
                subject: "beta",
                source: "projects",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"name": "beta"})),
                details: None,
                event_key: Some("v1-beta-1"),
            },
        )
        .unwrap();
        storage::record_event(
            &db,
            storage::NewEvent {
                occurred_at: T2_OFFSET,
                recorded_at: T2_OFFSET,
                event_type: "software_upgraded",
                category: "software",
                subject: "openssl",
                source: "apt",
                observation_type: "reconstructed",
                confidence: "direct",
                before_state: Some(&json!({"name": "openssl", "version": "3.0.1"})),
                after_state: Some(&json!({"name": "openssl", "version": "3.0.2"})),
                details: None,
                event_key: Some("v1-global-apt-2"),
            },
        )
        .unwrap();
        storage::record_event(
            &db,
            storage::NewEvent {
                occurred_at: T3,
                recorded_at: T3,
                event_type: "project_environment_changed",
                category: "project",
                subject: "alpha",
                source: "statememory-scan",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(
                    &json!({"project": "alpha", "requirements": {"python": "==3.13.0"}}),
                ),
                details: None,
                event_key: Some("v1-alpha-3"),
            },
        )
        .unwrap();

        v2_storage::record_v2_event(
            &db,
            v2_storage::NewV2Event {
                occurred_at: T0,
                recorded_at: T0,
                event_type: "developer_state_changed",
                category: "developer",
                subject: "developer-project:alpha",
                source: "statememory-v2-developer",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"project_id": "alpha"})),
                details: Some(&json!({"state_type": "developer-descriptors", "changed_fields": ["descriptors"]})),
            },
        )
        .unwrap();
        v2_storage::record_v2_event(
            &db,
            v2_storage::NewV2Event {
                occurred_at: T1_OFFSET,
                recorded_at: T1_OFFSET,
                event_type: "developer_state_changed",
                category: "developer",
                subject: "developer-project:beta",
                source: "statememory-v2-developer",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"project_id": "beta"})),
                details: Some(&json!({"state_type": "developer-descriptors", "changed_fields": ["descriptors"]})),
            },
        )
        .unwrap();
        v2_storage::record_v2_event(
            &db,
            v2_storage::NewV2Event {
                occurred_at: T2_OFFSET,
                recorded_at: T2_OFFSET,
                event_type: "core_state_changed",
                category: "system",
                subject: "graphics:card0",
                source: "statememory-v2-core",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"driver": "amdgpu-new"})),
                details: Some(
                    &json!({"state_type": "core-graphics", "changed_fields": ["driver"]}),
                ),
            },
        )
        .unwrap();
        v2_storage::record_v2_event(
            &db,
            v2_storage::NewV2Event {
                occurred_at: T3,
                recorded_at: T3,
                event_type: "developer_toolchain_changed",
                category: "toolchain",
                subject: "project-request:alpha",
                source: "statememory-v2-toolchain",
                confidence: "direct",
                before_state: Some(&json!({"project_id": "alpha", "scope": "project"})),
                after_state: Some(&json!({"project_id": "alpha", "scope": "project", "status": "observed_incompatible"})),
                details: Some(&json!({"state_type": "developer-toolchain-project-request", "changed_fields": ["runtime_relationship"]})),
            },
        )
        .unwrap();
    }
}

#[test]
fn c03_default_and_explicit_json_preserve_existing_contracts() {
    let f = Fixture::new();
    f.record_checkpoint("alpha", T1_OFFSET);
    f.seed_events_both_streams();

    for (cmd, args) in [
        ("project-diagnose", vec!["--project", "alpha"]),
        ("project-incidents", vec!["--project", "alpha"]),
        ("doctor", vec![]),
        ("status", vec!["--coverage"]),
        ("computer-map", vec![]),
        ("project-checkpoint", vec!["--project", "alpha", "--list"]),
        ("history", vec!["--summary"]),
        ("v2-history", vec!["--summary"]),
    ] {
        let mut explicit_args = args.clone();
        explicit_args.extend(["--format", "json"]);
        let out_default = f.run_offline(cmd, &args);
        let out_explicit = f.run_offline(cmd, &explicit_args);
        assert!(out_default.status.success(), "{cmd} default failed");
        assert!(out_explicit.status.success(), "{cmd} --format json failed");
        assert_eq!(
            out_default.stdout, out_explicit.stdout,
            "{cmd} default JSON and --format json diverged"
        );
    }

    let inv_default = f.ok_json("inventory", &[]);
    let inv_explicit = f.ok_json("inventory", &["--format", "json"]);
    assert_eq!(inv_default["authority"], inv_explicit["authority"]);
    assert_eq!(inv_default["inventory"], inv_explicit["inventory"]);
}

#[test]
fn c03_human_readable_text_reports_equivalent_facts_known_good_and_no_checkpoint() {
    let f = Fixture::new();
    // 1. No-checkpoint project-diagnose --format text
    let no_ckpt_json = f.ok_json("project-diagnose", &["--project", "alpha"]);
    let no_ckpt_text = f.ok_text(
        "project-diagnose",
        &["--project", "alpha", "--format", "text"],
    );
    assert_eq!(no_ckpt_json["checkpoint_status"], "absent");
    assert!(no_ckpt_text.contains("alpha"));
    assert!(
        no_ckpt_text
            .to_ascii_lowercase()
            .contains("no historical comparison"),
        "expected explicit no historical comparison message:\n{no_ckpt_text}"
    );
    assert!(no_ckpt_text.contains("not-inferred"));
    assert!(no_ckpt_text.contains("pyproject.toml"));
    assert!(no_ckpt_text.contains("Suggested Next Inspections"));

    // 2. Known-good checkpoint + changes + degraded/missing/retained coverage + failure
    let cp_id = f.record_checkpoint("alpha", T1_OFFSET);
    f.seed_events_both_streams();
    v2_storage::put_v2_coverage(
        &f.db(),
        "core-storage",
        "degraded",
        T4,
        Some("udev-partial"),
    )
    .unwrap();
    v2_storage::put_v2_state(
        &f.db(),
        "developer-toolchain-project-request",
        "project-request:alpha",
        T4,
        &json!({
            "project_id": "alpha",
            "tool": "python",
            "requested_version": "3.13.0",
            "runtime_relationship": {
                "status": "observed_incompatible",
                "observed_version": "3.12.1",
                "retained": true,
                "causation": "not-inferred"
            }
        }),
    )
    .unwrap();
    f.ok_json(
        "project-outcome",
        &[
            "--project",
            "alpha",
            "--kind",
            "tests",
            "--status",
            "failed",
            "--source",
            "pytest",
            "--observed-at",
            T4,
        ],
    );

    let diag_json = f.ok_json("project-diagnose", &["--project", "alpha"]);
    let diag_text = f.ok_text(
        "project-diagnose",
        &["--project", "alpha", "--format", "text"],
    );
    assert_eq!(diag_json["checkpoint_status"], "known_good");
    for expected in [
        "alpha",
        cp_id.as_str(),
        "Historical comparison performed: yes",
        "causation: not-inferred",
        "core-storage",
        "degraded",
        "retained",
        "observed_incompatible",
        "Suggested Next Inspections",
        T4,
        "pytest",
        "[v2]",
    ] {
        assert!(
            diag_text.contains(expected),
            "missing '{expected}' in project-diagnose text:\n{diag_text}"
        );
    }
    assert_eq!(
        diag_text.matches("Coverage & Retained Evidence:").count(),
        1,
        "unexpected duplicate Coverage & Retained Evidence section:\n{diag_text}"
    );

    // 3. Remaining 8 commands --format text match admitted JSON facts
    let inc_text = f.ok_text(
        "project-incidents",
        &["--project", "alpha", "--format", "text"],
    );
    assert!(
        inc_text.contains("alpha")
            && inc_text.contains("open")
            && inc_text.contains("not-inferred")
    );

    let doc_text = f.ok_text("doctor", &["--format", "text"]);
    assert!(
        doc_text.contains("degraded")
            && doc_text.contains("administrative")
            && doc_text.contains("core-storage"),
        "unexpected doctor text:\n{doc_text}"
    );

    let status_text = f.ok_text("status", &["--coverage", "--format", "text"]);
    assert!(
        status_text.contains("core-storage")
            && status_text.contains("degraded")
            && status_text.contains("coverage:")
            && status_text.contains("v1_collectors"),
        "unexpected status text:\n{status_text}"
    );

    let cm_text = f.ok_text(
        "computer-map",
        &[
            "--domain",
            "core,development",
            "--limit",
            "5",
            "--format",
            "text",
        ],
    );
    assert!(cm_text.contains("alpha") && cm_text.contains("system:os"));

    let inv_text = f.ok_text(
        "inventory",
        &[
            "--domain",
            "development",
            "--limit",
            "5",
            "--format",
            "text",
        ],
    );
    assert!(inv_text.contains("alpha") && inv_text.contains("generated_at"));

    let cp_list_text = f.ok_text(
        "project-checkpoint",
        &["--project", "alpha", "--list", "--format", "text"],
    );
    assert!(cp_list_text.contains(&cp_id) && cp_list_text.contains("alpha"));
    let cp_create_text = f.ok_text(
        "project-checkpoint",
        &[
            "--project",
            "alpha",
            "--success-source",
            "build-passed",
            "--observed-at",
            T4,
            "--format",
            "text",
        ],
    );
    assert!(
        cp_create_text.contains("# StateMemory Project Checkpoints: alpha")
            && !cp_create_text.contains("# StateMemory Project Checkpoints: unknown"),
        "unexpected checkpoint create heading:\n{cp_create_text}"
    );

    let h_sum_text = f.ok_text("history", &["--summary", "--format", "text"]);
    assert!(h_sum_text.contains("total") || h_sum_text.contains("Total"));

    let v2h_sum_text = f.ok_text("v2-history", &["--summary", "--format", "text"]);
    assert!(v2h_sum_text.contains("total") || v2h_sum_text.contains("Total"));

    let h_ev_text = f.ok_text(
        "history",
        &["--events", "--project", "alpha", "--format", "text"],
    );
    assert!(h_ev_text.contains("alpha") && !h_ev_text.contains("beta"));

    let v2h_ev_text = f.ok_text(
        "v2-history",
        &["--events", "--project", "alpha", "--format", "text"],
    );
    assert!(v2h_ev_text.contains("alpha") && !v2h_ev_text.contains("beta"));
}

#[test]
fn c03_adversarial_terminal_control_metadata_cannot_manipulate_text_output() {
    let f = Fixture::new();
    let hostile = "proj\x1b[31mRED\x1b]8;;https://evil.invalid\x07LINK\x07\rOVERWRITE\n## Fake Heading\u{009B}2J\u{202E}rtl";
    // Clean project name + checkpoint at T0 so project-diagnose correlates system-context v2_event carrying hostile metadata.
    let _ = f.record_checkpoint("alpha", T0);
    // Pre-existing legacy state with hostile subject + branch name for computer-map sanitization coverage.
    storage::put_observed_state(
        &f.db(),
        "project",
        hostile,
        T0,
        &json!({
            "name": "map-hostile",
            "git": {"is_repo": true, "branch": "feat\x1b[1m/bad", "head": "2".repeat(40), "dirty": false}
        }),
    )
    .unwrap();
    // Simulate legacy/pre-existing SQLite control characters in V1 and V2 event subjects without hitting live insert rejection.
    let conn = Connection::open(f.db()).unwrap();
    conn.execute(
        "INSERT INTO events (
            occurred_at, recorded_at, event_type, category, subject, source,
            observation_type, confidence, details, event_key,
            attribution_profile, attribution_status
        ) VALUES (?1, ?1, 'project_changed', 'project', ?2, 'statememory-core', 'current', 'direct', ?3, 'hostile-v1', 'developer', 'resolved')",
        rusqlite::params![
            T1_OFFSET,
            hostile,
            json!({"note": "v1\x1b[2J"}).to_string(),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO v2_events (
            occurred_at, recorded_at, event_type, category, subject, source,
            confidence, details, event_key, attribution_profile, attribution_status
        ) VALUES (?1, ?1, 'core_state_changed', 'system', ?2, 'statememory-v2-core', 'direct', ?3, 'hostile-v2', 'core', 'resolved')",
        rusqlite::params![
            T1_OFFSET,
            hostile,
            json!({"state_type": "core-os", "changed_fields": ["k\x1b[2J"]}).to_string(),
        ],
    )
    .unwrap();

    let diag_text = f.ok_text(
        "project-diagnose",
        &["--project", "alpha", "--format", "text"],
    );
    let cm_text = f.ok_text("computer-map", &["--format", "text"]);
    let v1_hist_text = f.ok_text("history", &["--events", "--format", "text"]);
    let v2_hist_text = f.ok_text("v2-history", &["--events", "--format", "text"]);

    for rendered in [&diag_text, &cm_text, &v1_hist_text, &v2_hist_text] {
        assert!(!rendered.contains('\x1b'), "raw ESC leaked:\n{rendered}");
        assert!(!rendered.contains('\x07'), "raw BEL leaked:\n{rendered}");
        assert!(!rendered.contains('\r'), "raw CR leaked:\n{rendered}");
        assert!(
            !rendered.contains('\u{009B}'),
            "raw C1 CSI leaked:\n{rendered}"
        );
        assert!(
            !rendered.contains('\u{202E}'),
            "raw Bidi RLO leaked:\n{rendered}"
        );
        assert!(
            !rendered.contains("\n## Fake Heading"),
            "injected Markdown heading:\n{rendered}"
        );
        assert!(
            rendered.contains("\\x1b"),
            "expected visible escape placeholder in:\n{rendered}"
        );
    }

    // Canonical JSON & SQLite unchanged
    let raw_subj: String = conn
        .query_row(
            "SELECT subject FROM v2_events WHERE event_key = 'hostile-v2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw_subj, hostile);
}

#[test]
fn c03_invalid_cli_options_and_conflicts_fail_with_bounded_diagnostics() {
    let f = Fixture::new();
    let _ = f.record_checkpoint("alpha", T1_OFFSET);
    for (cmd, args) in [
        ("doctor", vec!["--format", "xml"]),
        ("status", vec!["--format", ""]),
        ("computer-map", vec!["--domain", "unknown-domain"]),
        ("computer-map", vec!["--domain", ""]),
        ("inventory", vec!["--domain", "not-a-domain"]),
        ("computer-map", vec!["--limit", "0"]),
        ("computer-map", vec!["--limit", "501"]),
        ("inventory", vec!["--limit", "999"]),
        ("history", vec!["--summary", "--events"]),
        ("v2-history", vec!["--summary", "--events"]),
        ("history", vec!["--events", "--include-historical-disabled"]),
        (
            "v2-history",
            vec!["--events", "--include-historical-disabled"],
        ),
        ("history", vec!["--events", "--limit", "0"]),
        ("history", vec!["--events", "--limit", "201"]),
        ("v2-history", vec!["--events", "--limit", "201"]),
        ("history", vec!["--events", "--since", "not-a-time"]),
        ("history", vec!["--events", "--since", T3, "--until", T0]),
        ("history", vec!["--events", "--include-global-context"]),
        ("history", vec!["--summary", "--project", "alpha"]),
    ] {
        f.denied(cmd, &args);
    }
}

#[test]
fn c03_ordinary_history_and_v2_history_timelines_chronology_limits_and_project_isolation() {
    let f = Fixture::new();
    f.seed_events_both_streams();

    // Exact fractional & mixed-offset descending ordering (T3 > T2_OFFSET > T1_OFFSET > T0)
    let v1_all = f.ok_json("history", &["--events", "--limit", "10"]);
    assert_eq!(v1_all["mode"], "events");
    assert_eq!(v1_all["stream"], "v1");
    assert_eq!(v1_all["causation"], "not-inferred");
    assert_eq!(v1_all["reference_scope"], "visible-profile-prefix");
    assert_eq!(v1_all["truncated"], false);
    let v1_times: Vec<&str> = v1_all["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["occurred_at"].as_str().unwrap())
        .collect();
    assert_eq!(v1_times, vec![T3, T2_OFFSET, T1_OFFSET, T0]);
    // No arbitrary raw payload exposure
    assert!(v1_all["events"][0].get("before_state").is_none());
    assert!(v1_all["events"][0].get("after_state").is_none());

    let v2_all = f.ok_json("v2-history", &["--events", "--limit", "10"]);
    let v2_times: Vec<&str> = v2_all["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["occurred_at"].as_str().unwrap())
        .collect();
    assert_eq!(v2_times, vec![T3, T2_OFFSET, T1_OFFSET, T0]);
    assert_eq!(
        v2_all["events"][0]["changed_fields"],
        json!(["runtime_relationship"])
    );

    // Equal-instant deterministic tie-breaking (id DESC)
    for key in ["eq-a", "eq-b"] {
        storage::record_event(
            &f.db(),
            storage::NewEvent {
                occurred_at: T4,
                recorded_at: T4,
                event_type: "project_state_changed",
                category: "project",
                subject: "alpha",
                source: "projects",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: None,
                details: None,
                event_key: Some(key),
            },
        )
        .unwrap();
    }
    let tied = f.ok_json("history", &["--events", "--since", T4, "--until", T4]);
    let ids: Vec<i64> = tied["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(
        ids[0] > ids[1],
        "equal instants must break ties deterministically by id DESC"
    );

    // Project filtering without unrelated crowding before LIMIT, plus optional --include-global-context
    for idx in 0..25 {
        let ts = format!("2026-12-04T01:{idx:02}:00Z");
        v2_storage::record_v2_event(
            &f.db(),
            v2_storage::NewV2Event {
                occurred_at: &ts,
                recorded_at: &ts,
                event_type: "developer_state_changed",
                category: "developer",
                subject: "developer-project:beta",
                source: "statememory-v2-developer",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"project_id": "beta"})),
                details: None,
            },
        )
        .unwrap();
        // Substring trap subject 'alpha-extra' must NEVER match --project alpha
        v2_storage::record_v2_event(
            &f.db(),
            v2_storage::NewV2Event {
                occurred_at: &ts,
                recorded_at: &ts,
                event_type: "developer_state_changed",
                category: "developer",
                subject: "developer-project:alpha-extra",
                source: "statememory-v2-developer",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"project_id": "alpha-extra"})),
                details: None,
            },
        )
        .unwrap();
    }

    // Core event with subject == project at T1_OFFSET must NOT match --project without --include-global-context
    v2_storage::record_v2_event(
        &f.db(),
        v2_storage::NewV2Event {
            occurred_at: T1_OFFSET,
            recorded_at: T1_OFFSET,
            event_type: "core_state_changed",
            category: "system",
            subject: "alpha",
            source: "statememory-v2-core",
            confidence: "direct",
            before_state: None,
            after_state: None,
            details: Some(&json!({"state_type": "core-os", "changed_fields": ["status"]})),
        },
    )
    .unwrap();

    let alpha_only_v2 = f.ok_json(
        "v2-history",
        &["--events", "--project", "alpha", "--limit", "5"],
    );
    assert_eq!(alpha_only_v2["truncated"], false);
    assert_eq!(alpha_only_v2["returned_count"], 2);
    assert!(alpha_only_v2["events"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["context_scope"] == "project" && e["source"] != "statememory-v2-core"));

    let alpha_global_v2 = f.ok_json(
        "v2-history",
        &[
            "--events",
            "--project",
            "alpha",
            "--include-global-context",
            "--limit",
            "2",
        ],
    );
    assert_eq!(alpha_global_v2["truncated"], true);
    let scopes: Vec<&str> = alpha_global_v2["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["context_scope"].as_str().unwrap())
        .collect();
    assert_eq!(scopes, vec!["project", "global"]);

    let alpha_global_v1 = f.ok_json(
        "history",
        &[
            "--events",
            "--project",
            "alpha",
            "--include-global-context",
            "--limit",
            "10",
        ],
    );
    assert!(alpha_global_v1["events"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| {
            let s = e["subject"].as_str().unwrap();
            s == "alpha" || e["context_scope"] == "global"
        }));
    assert!(!alpha_global_v1.to_string().contains("beta"));
}

#[test]
fn c03_computer_map_and_inventory_domain_and_limit_bounds() {
    let f = Fixture::new();
    for i in 0..8 {
        let subj = format!("proj-{i:02}");
        storage::put_observed_state(
            &f.db(),
            "project",
            &subj,
            T0,
            &json!({"name": subj, "git": {"is_repo": true, "branch": "main", "dirty": false}}),
        )
        .unwrap();
        storage::put_observed_state(
            &f.db(),
            "project_environment",
            &subj,
            T0,
            &json!({"project": subj, "descriptors": [{"path": "pyproject.toml"}]}),
        )
        .unwrap();
        v2_storage::put_v2_state(
            &f.db(),
            "developer-descriptors",
            &format!("developer-project:{subj}"),
            T0,
            &json!({"project_id": subj, "descriptors": [{"path": "pyproject.toml"}]}),
        )
        .unwrap();
    }
    let many_refs: Vec<Value> = (0..80)
        .map(|i| json!({"id": i, "path": format!("d/{i}")}))
        .collect();
    v2_storage::put_v2_state(
        &f.db(),
        "developer-descriptors",
        "developer-project:alpha",
        T1_OFFSET,
        &json!({"project_id": "alpha", "descriptors": many_refs}),
    )
    .unwrap();

    let cm_bounded = f.ok_json("computer-map", &["--domain", "development", "--limit", "3"]);
    let domains: Vec<&String> = cm_bounded["domains"].as_object().unwrap().keys().collect();
    assert_eq!(domains, vec!["development"]);
    assert_eq!(cm_bounded["bounds"]["truncated"], true);
    let dev_col = &cm_bounded["domains"]["development"]["collections"];
    assert_eq!(dev_col["v1-project"].as_array().unwrap().len(), 3);
    // Project-scoped collections align with selected project subjects -> zero dangling refs
    let selected_projects: Vec<&str> = dev_col["v1-project"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["subject"].as_str().unwrap())
        .collect();
    for desc in dev_col["developer-descriptors"].as_array().unwrap() {
        let s = desc["subject"]
            .as_str()
            .unwrap()
            .trim_start_matches("developer-project:");
        assert!(
            selected_projects.contains(&s),
            "dangling descriptor for unselected project {s}"
        );
        if s == "alpha" {
            assert_eq!(desc["state"]["descriptors"].as_array().unwrap().len(), 64);
            assert_eq!(desc["relationships_truncated"], true);
        }
    }

    // ai toolchain-summary must be explicitly marked partial when toolchains/limit bounded
    let ai_bounded = f.ok_json("computer-map", &["--domain", "ai", "--limit", "1"]);
    let ai_domains: Vec<&String> = ai_bounded["domains"].as_object().unwrap().keys().collect();
    assert_eq!(ai_domains, vec!["ai"]);
    assert_eq!(
        ai_bounded["domains"]["ai"]["collections"]["toolchain-summary"][0]["partial"],
        true
    );

    let inv_bounded = f.ok_json(
        "inventory",
        &["--domain", "core,development", "--limit", "2"],
    );
    let inv_domains: Vec<&String> = inv_bounded["inventory"]["domains"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(inv_domains, vec!["core", "development"]);
    assert_eq!(inv_bounded["inventory"]["bounds"]["truncated"], true);

    // Narrowing to an unauthorized domain yields empty domains, never expands policy
    let narrowed = f.ok_json("computer-map", &["--profile", "core", "--domain", "ai"]);
    assert!(narrowed["domains"].as_object().unwrap().is_empty());
}

#[test]
fn c03_hidden_malformed_attribution_authorization_revocation_and_readonly_preservation() {
    let f = Fixture::new();
    f.seed_events_both_streams();

    // Inject hidden malformed V1/V2 rows + hidden malformed excluded-domain rows
    let conn = Connection::open(f.db()).unwrap();
    conn.execute(
        "INSERT INTO events(event_key, occurred_at, recorded_at, event_type, category, subject, source, observation_type, confidence, after_state, attribution_profile, attribution_status)
         VALUES('bad-v1', ?, ?, 'project_state_changed', 'project', 'alpha', 'projects', 'observed', 'direct', '{malformed', 'ai', 'resolved')",
        [T4, T4],
    ).unwrap();
    conn.execute(
        "INSERT INTO v2_events(event_key, occurred_at, recorded_at, event_type, category, subject, source, confidence, details, attribution_profile, attribution_status)
         VALUES('bad-v2', ?, ?, 'developer_state_changed', 'developer', 'developer-project:alpha', 'statememory-v2-developer', 'direct', '{malformed', 'unknown', 'unresolved')",
        [T4, T4],
    ).unwrap();
    conn.execute(
        "INSERT INTO v2_states(state_type, subject, observed_at, state_json, state_hash, attribution_profile, attribution_status)
         VALUES('gaming-platform', 'hidden-game', ?, '{malformed', 'bad', 'gaming', 'resolved')",
        [T4],
    ).unwrap();
    drop(conn);

    // Hidden rows must not break or interfere with bounded queries
    let v1_ev = f.ok_json(
        "history",
        &[
            "--events",
            "--profile",
            "core,developer",
            "--project",
            "alpha",
        ],
    );
    assert_eq!(v1_ev["returned_count"], 2);
    let v2_ev = f.ok_json(
        "v2-history",
        &[
            "--events",
            "--profile",
            "core,developer",
            "--project",
            "alpha",
        ],
    );
    assert_eq!(v2_ev["returned_count"], 2);
    let _cm = f.ok_json("computer-map", &["--profile", "core", "--domain", "core"]);

    // Pre-decode domain exclusion for --include-historical-disabled and --domain ai even when excluded domains contain malformed JSON
    let dom_f = Fixture::new();
    let dom_conn = Connection::open(dom_f.db()).unwrap();
    dom_conn.execute(
        "INSERT INTO v2_states(state_type, subject, observed_at, state_json, state_hash, attribution_profile, attribution_status)
         VALUES('gaming-platform', 'bad-game', ?, '{malformed', 'bad', 'gaming', 'resolved')",
        [T4],
    ).unwrap();
    dom_conn.execute(
        "INSERT INTO v2_states(state_type, subject, observed_at, state_json, state_hash, attribution_profile, attribution_status)
         VALUES('developer-descriptors', 'developer-project:gamma', ?, '{malformed', 'bad', 'developer', 'resolved')",
        [T4],
    ).unwrap();
    dom_conn.execute(
        "INSERT INTO v2_states(state_type, subject, observed_at, state_json, state_hash, attribution_profile, attribution_status)
         VALUES('desktop-apps', 'desktop:bad', ?, '{malformed', 'bad', 'personal_desktop', 'resolved')",
        [T4],
    ).unwrap();
    drop(dom_conn);
    let hist_core = dom_f.ok_json(
        "computer-map",
        &["--include-historical-disabled", "--domain", "core"],
    );
    assert_eq!(
        hist_core["domains"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["core"]
    );
    let ai_only = dom_f.ok_json("computer-map", &["--domain", "ai"]);
    assert_eq!(
        ai_only["domains"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["ai"]
    );

    // Existing historical-inspect & --summary --include-historical-disabled preserved
    let hi = f.ok_json(
        "historical-inspect",
        &["--scope", "developer", "--surface", "v2-summary"],
    );
    assert_eq!(hi["access_mode"], "explicit_historical");

    // Empty profile ("") yields valid empty timeline
    let empty_ev = f.ok_json("history", &["--events", "--profile", ""]);
    assert_eq!(empty_ev["returned_count"], 0);

    // Empty consent / missing policy / malformed policy fail closed
    f.policy(json!(["core", "developer"]), json!([]));
    f.denied("history", &["--events"]);
    f.denied("v2-history", &["--events"]);
    f.denied("computer-map", &["--domain", "core"]);
    f.denied("inventory", &["--domain", "core"]);

    fs::write(f.root().join("config.json"), "{ invalid json").unwrap();
    f.denied("history", &["--events"]);

    // Policy revocation while blocked in SQLite read prevents publication
    for (cmd, args) in [
        ("history", vec!["--events"]),
        ("v2-history", vec!["--events"]),
        ("computer-map", vec!["--domain", "core", "--limit", "1"]),
        ("inventory", vec!["--domain", "core", "--limit", "1"]),
    ] {
        f.policy(json!(["core", "developer"]), json!(["core", "developer"]));
        let lock = Connection::open(f.db()).unwrap();
        lock.execute_batch("PRAGMA journal_mode=DELETE; BEGIN EXCLUSIVE;")
            .unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_statememoryd"))
            .env_clear()
            .env("HOME", f.root())
            .env("XDG_RUNTIME_DIR", f.root().join("run"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(f.root())
            .args([cmd, "--config", "config.json"])
            .args(&args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let started = std::time::Instant::now();
        loop {
            let opened = fs::read_dir(format!("/proc/{}/fd", child.id()))
                .unwrap()
                .flatten()
                .any(|fd| fs::read_link(fd.path()).is_ok_and(|p| p == f.db()));
            if opened {
                break;
            }
            assert!(child.try_wait().unwrap().is_none());
            assert!(started.elapsed() < std::time::Duration::from_secs(3));
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        f.policy(json!(["core", "developer"]), json!([]));
        lock.execute_batch("ROLLBACK;").unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            !out.status.success(),
            "{cmd} published after consent revocation"
        );
        assert!(out.stdout.is_empty());
    }

    // Read-only DB check on uninitialized V2 extension DB
    let ro = Fixture::new();
    let v1_only_db = ro.root().join("v1-only.db");
    storage::initialize_database(&v1_only_db).unwrap();
    ro.policy(json!(["core"]), json!(["core"]));
    let before = fs::read(&v1_only_db).unwrap();
    let res = ro.ok_json(
        "v2-history",
        &["--events", "--database", v1_only_db.to_str().unwrap()],
    );
    assert_eq!(res["returned_count"], 0);
    assert_eq!(fs::read(&v1_only_db).unwrap(), before);
}
