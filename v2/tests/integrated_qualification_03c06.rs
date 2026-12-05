//! Integrated03C06: canonical synthetic fixtures and real native CLI, enforced offline.
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use statememory::{
    checkpoints::*, obsidian_semantics as sem, profile::Profile, project_views, storage, v2_storage,
};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Output},
};
use tempfile::{tempdir, TempDir};
const A: &str = "2026-12-05T00:00:00Z";
const B: &str = "2026-12-05T01:00:00Z";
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

struct F(TempDir);
impl F {
    fn new() -> Self {
        let f = Self(tempdir().unwrap());
        storage::initialize_database(&f.db()).unwrap();
        v2_storage::initialize_v2_extension(&f.db()).unwrap();
        f.policy(json!(["core", "developer"]), json!(["core", "developer"]));
        f.project(
            json!({"is_repo":true,"head":"a".repeat(40),"dirty":false,"probe_status":"healthy"}),
        );
        f.environment("a");
        f
    }
    fn db(&self) -> PathBuf {
        self.0.path().join("state.db")
    }
    fn g(&self) -> PathBuf {
        self.0.path().join("Generated")
    }
    fn project(&self, git: Value) -> Value {
        let v = json!({"name":"alpha","path":self.0.path().join("Projects/alpha"),"types":["rust"],"git":git});
        storage::put_observed_state(&self.db(), "project", "alpha", B, &v).unwrap();
        v
    }
    fn environment(&self, k: &str) {
        storage::put_observed_state(&self.db(),"project_environment","alpha",B,&json!({"project":"alpha","descriptors":[{"path":"pyproject.toml","sha256":k.repeat(64),"requirements":{"python":"3.12"}}]})).unwrap();
    }
    fn policy(&self, p: Value, c: Value) {
        fs::write(self.0.path().join("config.json"),json!({"database_path":self.db(),"generated_root":self.g(),"projects_root":self.0.path().join("Projects"),"profiles":p,"consented_profiles":c,"first_run_notice_acknowledged":true,"historical_access_enabled":true,"provenance":{"runtime_managers":{"nvm":{"enabled":false},"uv":{"enabled":false},"rustup":{"enabled":false}},"project_environments":{"enabled":false},"project_descriptors":true}}).to_string()).unwrap();
    }
    fn cfg(&self) -> statememory::config::ObserverConfig {
        statememory::config::load_observer_config(
            Some(&self.0.path().join("config.json")),
            None,
            None,
            None,
            None,
        )
        .unwrap()
    }
    fn cp(&self, t: &str) {
        record_project_checkpoint(
            &self.db(),
            ProjectCheckpointRequest {
                project_id: "alpha",
                observed_at: t,
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();
    }
    fn cmd(&self, name: &str, args: &[&str]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
        c.env_clear()
            .env("HOME", self.0.path())
            .env("PATH", self.0.path())
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .env("STATEMEMORY_CORE_FIXTURE_ROOT", self.0.path().join("core"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .current_dir(self.0.path())
            .arg(name)
            .args(["--config", "config.json"])
            .args(args);
        unsafe {
            c.pre_exec(|| deny_network());
        }
        c.output().unwrap()
    }
    fn ai(&self) -> Value {
        let o = self.cmd("ai-context", &["--project", "alpha", "--authorize-export"]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice(&o.stdout).unwrap()
    }
    fn pages(&self) {
        self.pages_at(B);
    }
    fn pages_at(&self, t: &str) {
        statememory::reconcile::refresh_visibility_projections(&self.cfg(), t).unwrap();
    }
    fn text(&self, p: &str) -> String {
        fs::read_to_string(self.g().join(p)).unwrap()
    }
    fn outcome(&self, t: &str) {
        use statememory::project_outcome::*;
        record_project_outcome(
            &self.db(),
            ProjectOutcomeRequest {
                project_id: "alpha",
                observed_at: t,
                kind: ProjectOutcomeKind::Tests,
                status: ProjectOutcomeStatus::Failed,
                source_label: "fixture",
            },
        )
        .unwrap();
    }
}
#[test]
fn c06_iq01_unavailable_retained_malformed_and_incomplete_head_are_unknown() {
    let f = F::new();
    f.cp(A);
    for git in [
        json!({"head":null,"probe_status":"failed"}),
        json!({"head":"a".repeat(40),"last_known_good_preserved":true}),
        json!({"head":"malformed"}),
        json!({"head":"b".repeat(40),"probe_status":"timeout"}),
    ] {
        f.project(git);
        let v = f.ai();
        assert!(
            v["checkpoint"]["git_head_changed"].is_null(),
            "{}",
            v["checkpoint"]
        );
    }
    f.project(json!({"head":"a".repeat(40),"probe_status":"healthy"}));
    assert_eq!(f.ai()["checkpoint"]["git_head_changed"], false);
    f.project(json!({"head":"b".repeat(40),"probe_status":"healthy"}));
    assert_eq!(f.ai()["checkpoint"]["git_head_changed"], true);
}
#[test]
fn c06_iq02_environment_only_comparison_is_performed() {
    let f = F::new();
    f.cp(A);
    Connection::open(f.db())
        .unwrap()
        .execute("DELETE FROM observed_states WHERE state_type='project'", [])
        .unwrap();
    f.environment("b");
    let v = f.ai();
    assert_eq!(v["checkpoint"]["environment_state_changed"], true);
    assert_eq!(v["checkpoint"]["historical_comparison_performed"], true);
    assert!(v["checkpoint"]["project_state_changed"].is_null());
}
#[test]
fn c06_iq03_unqualified_baseline_hash_cannot_certify_change() {
    use sha2::{Digest, Sha256};
    let f = F::new();
    f.cp(A);
    let cp = latest_project_checkpoint(&f.db(), "alpha")
        .unwrap()
        .unwrap();
    let mut e = cp.evidence;
    e["project_state_hash"] = Value::Null;
    e["project_environment_hash"] = json!("not-a-qualified-hash");
    let h = format!("{:x}", Sha256::digest(serde_json::to_vec(&e).unwrap()));
    Connection::open(f.db())
        .unwrap()
        .execute(
            "UPDATE v2_checkpoints SET evidence_json=?1,evidence_hash=?2",
            params![e.to_string(), h],
        )
        .unwrap();
    let v = f.ai();
    assert!(v["checkpoint"]["project_state_changed"].is_null());
    assert!(v["checkpoint"]["environment_state_changed"].is_null());
}
#[test]
fn c06_iq04_retained_project_activity_is_not_erased() {
    let f = F::new();
    let p = f.project(json!({"is_repo":true,"head":"a".repeat(40),"dirty":true}));
    storage::record_event(
        &f.db(),
        storage::NewEvent {
            occurred_at: B,
            recorded_at: B,
            event_type: "project_state_changed",
            category: "project",
            subject: "alpha",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&p),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    let ev = statememory::history::list_events_for_date_with_profiles(
        &f.db(),
        "2026-12-05",
        Some(&[Profile::Core, Profile::Developer]),
    )
    .unwrap();
    assert_eq!(ev.len(), 1);
    project_views::render_project_metadata_views(&f.g(), B, &[p], &BTreeMap::new(), &ev, &[], &[])
        .unwrap();
    assert!(f
        .text("Projects/Details/alpha.md")
        .contains("Project changed"));
    f.pages();
    assert!(f
        .text("Projects/Details/alpha.md")
        .contains("Project changed"));
}
#[test]
fn c06_iq05_navigation_restores_after_destination_returns() {
    let f = F::new();
    f.pages();
    let p = f.project(json!({"is_repo":true,"head":"a".repeat(40),"dirty":false}));
    project_views::render_project_metadata_views(&f.g(), B, &[p], &BTreeMap::new(), &[], &[], &[])
        .unwrap();
    assert!(f
        .text("Projects/Details/alpha.md")
        .contains("[[Generated/Daily/Today"));
    fs::remove_file(f.g().join("Daily/Today.md")).unwrap();
    sem::render_navigation_views(&f.g(), B, &[Profile::Core, Profile::Developer]).unwrap();
    assert!(!f
        .text("Projects/Details/alpha.md")
        .contains("[[Generated/Daily/Today"));
    let h = statememory::history::summarize_history(&f.db()).unwrap();
    statememory::daily_views::render_daily_views(&f.g(), B, &[], &[], &[], &h).unwrap();
    sem::render_navigation_views(&f.g(), B, &[Profile::Core, Profile::Developer]).unwrap();
    assert!(f
        .text("Projects/Details/alpha.md")
        .contains("[[Generated/Daily/Today"));
}
#[test]
fn c06_iq06_unqualified_recovery_in_bounded_history_is_unavailable() {
    let f = F::new();
    for n in 0..35 {
        f.cp(&format!("2026-12-05T00:{n:02}:00Z"));
        f.outcome(&format!("2026-12-05T00:{n:02}:30Z"));
    }
    Connection::open(f.db()).unwrap().execute("UPDATE v2_checkpoints SET success_source='unqualified' WHERE observed_at='2026-12-05T00:34:00Z'",[]).unwrap();
    f.pages();
    assert!(f
        .text("Projects/Details/alpha.md")
        .contains("Diagnostic incidents unavailable"));
}
#[test]
fn c06_iq07_failed_refresh_cannot_preserve_revoked_managed_evidence() {
    let f = F::new();
    f.pages();
    assert!(f.g().join("Projects/Details/alpha.md").exists());
    let os = json!({"distribution":"Synthetic"});
    v2_storage::put_v2_state(&f.db(), "core-os", "system:os", A, &os).unwrap();
    Connection::open(f.db())
        .unwrap()
        .execute(
            "UPDATE v2_states SET state_json='{' WHERE state_type='core-os'",
            [],
        )
        .unwrap();
    f.policy(json!(["core"]), json!(["core"]));
    assert!(statememory::reconcile::refresh_visibility_projections(&f.cfg(), B).is_err());
    assert!(!f.g().join("Projects/Details/alpha.md").exists());
    let v1: Value =
        serde_json::from_slice(&fs::read(f.0.path().join("export/current-v1.json")).unwrap())
            .unwrap();
    assert_eq!(v1["states"]["projects"], json!([]));
}
#[test]
fn c06_cross_surface_unavailable_head_never_becomes_confirmed_change() {
    let f = F::new();
    f.cp(A);
    f.project(json!({"head":null,"probe_status":"failed","last_known_good_preserved":true}));
    for (command, args) in [
        (
            "project-checkpoint",
            vec!["--project", "alpha", "--diff-latest"],
        ),
        ("project-diagnose", vec!["--project", "alpha"]),
    ] {
        let o = f.cmd(command, &args);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        let diff = if command == "project-checkpoint" {
            &v["diff"]
        } else {
            &v["diagnostic"]["diff"]
        };
        assert!(diff["git_head_changed"].is_null(), "{v}");
        assert!(diff["project_state_changed"].is_null(), "{v}");
    }
}
#[test]
fn c06_large_retained_catalog_discloses_selection_on_dashboard() {
    let f = F::new();
    for n in 0..40 {
        let name = format!("project{n:02}");
        storage::put_observed_state(&f.db(),"project",&name,A,&json!({"name":name,"path":f.0.path().join("Projects").join(&name),"types":["rust"],"git":{"dirty":false}})).unwrap();
    }
    f.pages();
    assert!(f
        .text("Projects/Dashboard.md")
        .contains("partial retained reconstruction"));
    let m = fs::read_to_string(f.g().join(".statememory-manifest.json")).unwrap();
    let v: Value = serde_json::from_str(&m).unwrap();
    let details = v["files"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| k.starts_with("Projects/Details/"))
        .count();
    assert_eq!(details, 32);
}
impl F {
    fn fixture_tools(&self) {
        use std::os::unix::fs::{symlink, PermissionsExt};
        symlink("/usr/bin/git", self.0.path().join("git")).unwrap();
        for (name, text) in [
            ("rustc", "rustc 1.80.0 (synthetic)"),
            ("python3", "Python 3.12.1"),
        ] {
            let p = self.0.path().join(name);
            fs::write(&p, format!("#!/bin/sh\nprintf '%s\\n' '{text}'\n")).unwrap();
            fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let core = self.0.path().join("core");
        for p in [
            "etc",
            "proc/sys/kernel/random",
            "proc/self",
            "sys/class/dmi/id",
            "sys/block",
            "sys/class/drm",
            "sys/class/net",
            "sys/class/power_supply",
            "sys/class/thermal",
            "sys/class/sound",
            "sys/class/input",
            "sys/bus/usb/devices",
            "proc/pressure",
        ] {
            fs::create_dir_all(core.join(p)).unwrap();
        }
        for (p,v) in [("etc/os-release","ID=fixture\nVERSION_ID=1\nPRETTY_NAME=Synthetic Linux\n"),("proc/sys/kernel/osrelease","1.0-fixture\n"),("proc/sys/kernel/random/boot_id","00000000-0000-0000-0000-000000000000\n"),("proc/cpuinfo","processor: 0\nmodel name: Synthetic CPU\nphysical id: 0\ncore id: 0\nflags: sse2\n"),("proc/meminfo","MemTotal: 1024 kB\n"),("proc/self/mountinfo",""),("sys/class/dmi/id/sys_vendor","Fixture\n")]{fs::write(core.join(p),v).unwrap();}
    }
    fn git(&self, args: &[&str]) -> String {
        let project = self.0.path().join("Projects/alpha");
        assert!(project.starts_with(self.0.path()));
        let mut c = Command::new("/usr/bin/git");
        c.env_clear()
            .env("HOME", self.0.path())
            .env("PATH", self.0.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_DATE", A)
            .env("GIT_COMMITTER_DATE", A)
            .args([
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=synthetic@example.invalid",
                "-c",
                "maintenance.auto=false",
                "-c",
                "commit.gpgsign=false",
                "-C",
            ])
            .arg(project)
            .args(args);
        unsafe {
            c.pre_exec(|| deny_network());
        }
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_owned()
    }
    fn ok(&self, name: &str, args: &[&str]) -> Value {
        let o = self.cmd(name, args);
        assert!(
            o.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        serde_json::from_slice(&o.stdout).unwrap()
    }
    fn ordinary_counts(&self) -> (i64, i64, i64) {
        let c = Connection::open(self.db()).unwrap();
        let q = |t: &str| {
            c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
                .unwrap()
        };
        (q("events"), q("v2_events"), q("v2_checkpoints"))
    }
}
#[test]
fn c06_complete_offline_native_developer_journey_and_cross_surface_consistency() {
    let f = F::new();
    f.fixture_tools();
    Connection::open(f.db())
        .unwrap()
        .execute("DELETE FROM observed_states", [])
        .unwrap();
    let p = f.0.path().join("Projects/alpha");
    fs::create_dir_all(&p).unwrap();
    fs::write(
        p.join("Cargo.toml"),
        "[package]\nname='alpha'\nversion='0.1.0'\n",
    )
    .unwrap();
    fs::write(
        p.join("rust-toolchain.toml"),
        "[toolchain]\nchannel='1.80.0'\n",
    )
    .unwrap();
    fs::write(
        p.join("build.rs"),
        "compile_error!(\"PROJECT_CODE_MUST_NOT_RUN\");",
    )
    .unwrap();
    f.git(&["init", "--initial-branch=main"]);
    f.git(&["add", "."]);
    f.git(&["commit", "-m", "synthetic baseline"]);
    let head0 = f.git(&["rev-parse", "HEAD"]);
    f.policy(json!(["core"]), json!([]));
    assert!(!f.cmd("core-scan", &["--observed-at", A]).status.success());
    f.policy(json!(["core"]), json!(["core"]));
    let core = f.ok("core-scan", &["--observed-at", A]);
    let coremap = f.ok("computer-map", &[]);
    assert!(!coremap.to_string().contains(&head0));
    f.policy(json!(["core", "developer"]), json!(["core"]));
    assert!(!f.cmd("scan", &["--observed-at", B]).status.success());
    f.policy(json!(["core", "developer"]), json!(["core", "developer"]));
    let scan0 = f.ok("scan", &["--observed-at", B]);
    assert_eq!(scan0["projects"], 1);
    f.ok(
        "reconcile",
        &[
            "--observed-at",
            B,
            "--mise-executable",
            "missing-mise",
            "--context-snapshot",
            "missing-context",
        ],
    );
    let cp = f.ok(
        "project-checkpoint",
        &[
            "--project",
            "alpha",
            "--success-source",
            "tests-passed",
            "--observed-at",
            "2026-12-05T01:00:01Z",
        ],
    );
    fs::write(
        p.join("rust-toolchain.toml"),
        "[toolchain]\nchannel='1.81.0'\n",
    )
    .unwrap();
    f.git(&["add", "."]);
    f.git(&["commit", "-m", "synthetic descriptor change"]);
    fs::write(p.join("untracked.txt"), "synthetic dirty evidence").unwrap();
    let head1 = f.git(&["rev-parse", "HEAD"]);
    assert_ne!(head0, head1);
    let scan1 = f.ok("scan", &["--observed-at", "2026-12-05T02:00:00Z"]);
    assert!(scan1["changes"].as_i64().unwrap() > 0);
    f.ok(
        "reconcile",
        &[
            "--observed-at",
            "2026-12-05T02:00:00Z",
            "--mise-executable",
            "missing-mise",
            "--context-snapshot",
            "missing-context",
        ],
    );
    let failure = f.ok(
        "project-outcome",
        &[
            "--project",
            "alpha",
            "--kind",
            "tests",
            "--status",
            "failed",
            "--source",
            "fixture",
            "--observed-at",
            "2026-12-05T02:00:01Z",
        ],
    );
    let diag = f.ok("project-diagnose", &["--project", "alpha"]);
    assert_eq!(diag["diagnostic"]["diff"]["git_head_changed"], true);
    assert_eq!(
        diag["diagnostic"]["diff"]["project_environment_changed"],
        true
    );
    let text = f.cmd(
        "project-diagnose",
        &["--project", "alpha", "--format", "text"],
    );
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("causation: not-inferred"));
    assert!(!f
        .cmd("ai-context", &["--project", "alpha"])
        .status
        .success());
    let ai = f.ai();
    assert_eq!(ai["checkpoint"]["git_head_changed"], true);
    assert_eq!(ai["checkpoint"]["environment_state_changed"], true);
    assert_eq!(ai["causation"], "not-inferred");
    let snapshot: Value =
        serde_json::from_slice(&fs::read(f.0.path().join("export/current-v1.json")).unwrap())
            .unwrap();
    assert_eq!(snapshot["states"]["git"][0]["state"]["head"], head1);
    assert_eq!(snapshot["states"]["git"][0]["state"]["dirty"], true);
    f.pages_at("2026-12-05T02:00:02Z");
    let project = f.text("Projects/Details/alpha.md");
    assert!(project.contains(&head1[..10]));
    assert!(project.contains("**dirty**"));
    assert!(project.contains("project&#95;outcome&#95;observed"));
    let daily = f.text("Daily/Today.md");
    assert!(daily.contains("dirty"));
    f.git(&["reset", "--hard", &head0]);
    fs::remove_file(p.join("untracked.txt")).unwrap();
    f.ok(
        "reconcile",
        &[
            "--observed-at",
            "2026-12-05T03:00:00Z",
            "--mise-executable",
            "missing-mise",
            "--context-snapshot",
            "missing-context",
        ],
    );
    let recovery = f.ok(
        "project-checkpoint",
        &[
            "--project",
            "alpha",
            "--success-source",
            "explicit-user",
            "--observed-at",
            "2026-12-05T03:00:01Z",
        ],
    );
    let subsequent = f.ok(
        "project-checkpoint",
        &[
            "--project",
            "alpha",
            "--success-source",
            "tests-passed",
            "--observed-at",
            "2026-12-05T03:00:02Z",
        ],
    );
    let incidents = f.ok("project-incidents", &["--project", "alpha"]);
    assert!(incidents.to_string().contains("recovered"));
    f.pages_at("2026-12-05T03:00:03Z");
    assert!(f.text("Projects/Details/alpha.md").contains("recovered"));
    let counts = f.ordinary_counts();
    f.policy(json!(["core"]), json!(["core"]));
    f.pages_at("2026-12-05T03:00:04Z");
    assert!(!f.g().join("Projects/Details/alpha.md").exists());
    assert!(!f
        .cmd("ai-context", &["--project", "alpha", "--authorize-export"])
        .status
        .success());
    assert_eq!(counts, f.ordinary_counts());
    let historical = f.ok(
        "historical-inspect",
        &["--scope", "developer", "--surface", "states"],
    );
    assert!(historical.to_string().contains(&head0));
    f.policy(json!(["core", "developer"]), json!([]));
    assert!(!f.cmd("inventory", &[]).status.success());
    f.policy(json!(["core", "developer"]), json!(["core", "developer"]));
    let restored_observation = f.ok(
        "reconcile",
        &[
            "--observed-at",
            "2026-12-05T03:00:05Z",
            "--mise-executable",
            "missing-mise",
            "--context-snapshot",
            "missing-context",
        ],
    );
    assert_eq!(
        restored_observation["adapters"]["compatibility-v1"]["status"],
        "healthy"
    );
    assert_eq!(
        restored_observation["adapters"]["developer-v2"]["status"],
        "healthy"
    );
    f.pages_at("2026-12-05T03:00:06Z");
    fs::remove_file(f.g().join("Projects/Details/alpha.md")).unwrap();
    let retained_before = f.ordinary_counts();
    f.pages_at("2026-12-05T03:00:07Z");
    assert!(f.g().join("Projects/Details/alpha.md").exists());
    assert_eq!(retained_before, f.ordinary_counts());
    let vault = f.ok("vault-verify", &[]);
    assert_eq!(vault["status"], "clean", "{vault}");
    assert!(!p.join("PROJECT_CODE_MUST_NOT_RUN").exists());
    let examples: BTreeMap<_, _> = [
        "Start Here.md",
        "Computer Map.canvas",
        "Views/StateMemory.base",
        "Projects/Details/alpha.md",
        "Daily/Today.md",
        "Systems/Hardware.md",
        "Systems/Runtime Relationships.md",
    ]
    .iter()
    .map(|p| (*p, f.text(p)))
    .collect();
    println!(
        "C06_JOURNEY {}",
        json!({"status":"PASS","network_boundary":"seccomp denies socket/connect in every native command and Git operation","project_execution":"NOT_RUN; synthetic metadata only","recovery_contract":"explicit-user known-good checkpoint records user-authorized recovery; project-outcome records failed/degraded only","core":core,"initial_scan":scan0,"checkpoint":cp,"changed_scan":scan1,"failure":failure,"diagnostic_json":diag,"diagnostic_text":text,"ai_context":ai,"snapshot_v1":snapshot,"recovery":recovery,"subsequent_checkpoint":subsequent,"incidents":incidents,"historical":historical,"vault_verification":vault,"visual_examples":examples,"journey_steps_passed":20})
    );
}
#[test]
fn c06_retained_runtime_activity_remains_qualified_and_chronological() {
    let f = F::new();
    let runtime = json!({"name":"python3","version":"Python 3.12.1","path":"/fixture/bin/python3","real_path":"/fixture/bin/python3","active_on_path":true});
    storage::put_observed_state(&f.db(), "runtime", "runtime:python3", A, &runtime).unwrap();
    storage::record_event(
        &f.db(),
        storage::NewEvent {
            occurred_at: B,
            recorded_at: B,
            event_type: "runtime_state_changed",
            category: "runtime",
            subject: "runtime:python3",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&runtime),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    f.pages();
    let manifest: Value = serde_json::from_str(&f.text(".statememory-manifest.json")).unwrap();
    let paths: Vec<_> = manifest["files"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|p| p.starts_with("Systems/Runtimes/"))
        .collect();
    assert_eq!(paths.len(), 1);
    assert!(f.text(paths[0]).contains("Runtime changed"));
}
#[test]
fn c06_failed_oversized_refresh_preserves_humans_and_hides_managed_exports() {
    let f = F::new();
    f.pages();
    let human = f.g().join("Projects/Details/alpha.md");
    fs::write(&human, "HUMAN_EDITED").unwrap();
    let foreign = f.g().join(".statememory-tmp-foreign-draft.md");
    fs::write(&foreign, "FOREIGN_DRAFT").unwrap();
    v2_storage::put_v2_state(
        &f.db(),
        "core-os",
        "system:os",
        A,
        &json!({"distribution":"synthetic"}),
    )
    .unwrap();
    Connection::open(f.db())
        .unwrap()
        .execute(
            "UPDATE v2_states SET state_json=?1 WHERE state_type='core-os'",
            params![json!({"distribution":"x".repeat(9*1024*1024)}).to_string()],
        )
        .unwrap();
    let before = f.ordinary_counts();
    f.policy(json!(["core"]), json!(["core"]));
    assert!(statememory::reconcile::refresh_visibility_projections(&f.cfg(), B).is_err());
    assert_eq!(fs::read_to_string(human).unwrap(), "HUMAN_EDITED");
    assert_eq!(fs::read_to_string(foreign).unwrap(), "FOREIGN_DRAFT");
    assert!(!f.g().join("Projects/Dashboard.md").exists());
    assert!(!f.g().join("Start Here.md").exists());
    let v: Value =
        serde_json::from_slice(&fs::read(f.0.path().join("export/current-v1.json")).unwrap())
            .unwrap();
    assert_eq!(v["states"]["projects"], json!([]));
    assert_eq!(before, f.ordinary_counts());
}
#[test]
fn c06_hidden_misattributed_and_unrelated_oversized_evidence_cannot_interfere() {
    let f = F::new();
    f.cp(A);
    let before = f.ai();
    let c = Connection::open(f.db()).unwrap();
    for (k, s, p) in [
        ("ai-ollama-model", "hidden", "ai"),
        ("core-os", "misattributed", "developer"),
        (
            "developer-descriptors",
            "developer-project:beta",
            "developer",
        ),
    ] {
        c.execute("INSERT INTO v2_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES(?1,?2,?3,'{','synthetic',?4,'resolved')",params![k,s,A,p]).unwrap();
    }
    storage::put_observed_state(
        &f.db(),
        "project",
        "beta",
        A,
        &json!({"name":"beta","path":f.0.path().join("Projects/beta"),"opaque":"X".repeat(200000)}),
    )
    .unwrap();
    assert_eq!(before, f.ai());
}
#[test]
fn c06_invalid_and_malformed_consent_never_publish_ordinary_or_ai_output() {
    let f = F::new();
    f.cp(A);
    for policy in [
        json!({"profiles":["core","developer"],"consented_profiles":[],"first_run_notice_acknowledged":true}),
        json!({"profiles":["developer"],"consented_profiles":42}),
        json!({"profiles":["developer"],"consented_profiles":["unknown"],"first_run_notice_acknowledged":true}),
    ] {
        fs::write(f.0.path().join("config.json"), policy.to_string()).unwrap();
        for (name, args) in [
            (
                "ai-context",
                vec!["--project", "alpha", "--authorize-export"],
            ),
            ("computer-map", vec![]),
            ("history", vec!["--summary"]),
        ] {
            let o = f.cmd(name, &args);
            assert!(!o.status.success());
            assert!(o.stdout.is_empty());
            assert!(o.stderr.len() < 1024);
        }
    }
    fs::write(f.0.path().join("config.json"), "{").unwrap();
    assert!(!f
        .cmd("ai-context", &["--project", "alpha", "--authorize-export"])
        .status
        .success());
}
#[test]
fn c06_multibyte_and_dense_timeline_limits_are_explicit_and_valid() {
    let f = F::new();
    f.cp(A);
    f.project(json!({"head":"b".repeat(40),"branch":"界".repeat(20000),"dirty":true,"probe_status":"healthy"}));
    for n in 0..20 {
        f.outcome(&format!("2026-12-05T00:{n:02}:30Z"));
    }
    let out = f.cmd("ai-context", &["--project", "alpha", "--authorize-export"]);
    assert!(out.status.success());
    assert!(out.stdout.len() <= 32768);
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["bounds"]["truncated"], true);
    assert!(v["changes"].as_array().unwrap().len() <= 8);
    assert_eq!(v["causation"], "not-inferred");
}
#[test]
fn c06_navigation_restoration_preserves_human_owned_and_modified_notes() {
    let f = F::new();
    f.pages();
    let path = f.g().join("Projects/Details/alpha.md");
    fs::write(&path, "HUMAN [[Generated/Daily/Today]]").unwrap();
    fs::write(f.g().join("Human.md"), "UNMANIFESTED [[Missing]]").unwrap();
    fs::remove_file(f.g().join("Daily/Today.md")).unwrap();
    sem::render_navigation_views(&f.g(), B, &[Profile::Core, Profile::Developer]).unwrap();
    f.pages();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "HUMAN [[Generated/Daily/Today]]"
    );
    assert_eq!(f.text("Human.md"), "UNMANIFESTED [[Missing]]");
}
#[test]
fn c06_unqualified_checkpoint_metadata_is_never_published_as_known_good() {
    let f = F::new();
    f.cp(A);
    Connection::open(f.db())
        .unwrap()
        .execute("UPDATE v2_checkpoints SET success_source='unqualified'", [])
        .unwrap();
    for (command, args) in [
        ("project-checkpoint", vec!["--project", "alpha", "--latest"]),
        ("project-diagnose", vec!["--project", "alpha"]),
    ] {
        let o = f.cmd(command, &args);
        assert!(
            !o.status.success(),
            "{command} published unqualified checkpoint"
        );
        assert!(o.stdout.is_empty());
    }
}
#[test]
fn c06_interrupted_publication_recovery_respects_current_revocation_and_foreign_files() {
    use statememory::generated_manifest::*;
    use std::os::unix::fs::MetadataExt;
    let f = F::new();
    f.pages();
    let bytes = b"# Interrupted synthetic projection\n";
    let nonce = "999-1-0";
    let rel = format!("Projects/Details/{TEMP_FILE_PREFIX}alpha.md-{nonce}");
    let temp = f.g().join(&rel);
    fs::write(&temp, bytes).unwrap();
    let m = fs::metadata(&temp).unwrap();
    let parent = fs::metadata(temp.parent().unwrap()).unwrap();
    let foreign = f.g().join(format!(
        "Projects/Details/{TEMP_FILE_PREFIX}foreign-draft.md"
    ));
    fs::write(&foreign, "FOREIGN_DRAFT").unwrap();
    let mut manifest = GeneratedManifest::load(&f.g()).unwrap();
    manifest
        .files
        .get_mut("Projects/Details/alpha.md")
        .unwrap()
        .pending_sha256 = Some(compute_sha256(bytes));
    manifest.staged_temps.insert(
        rel,
        StagedTempEntry {
            target_key: "Projects/Details/alpha.md".into(),
            expected_sha256: compute_sha256(bytes),
            staging_nonce: Some(nonce.into()),
            expected_size: Some(bytes.len() as u64),
            observed_size: Some(bytes.len() as u64),
            dev: Some(m.dev()),
            ino: Some(m.ino()),
            parent_dev: Some(parent.dev()),
            parent_ino: Some(parent.ino()),
            created_ctime_sec: Some(m.ctime()),
            created_ctime_nsec: Some(m.ctime_nsec()),
            observed_partial_sha256: None,
            phase: StagedTempPhase::Synced,
        },
    );
    manifest.save(&f.g()).unwrap();
    let counts = f.ordinary_counts();
    f.policy(json!(["core"]), json!(["core"]));
    f.pages();
    assert!(!temp.exists());
    assert!(!f.g().join("Projects/Details/alpha.md").exists());
    assert_eq!(fs::read_to_string(&foreign).unwrap(), "FOREIGN_DRAFT");
    assert_eq!(counts, f.ordinary_counts());
    f.policy(json!(["core", "developer"]), json!(["core", "developer"]));
    f.pages();
    assert!(f.g().join("Projects/Details/alpha.md").exists());
    assert_eq!(fs::read_to_string(foreign).unwrap(), "FOREIGN_DRAFT");
}
#[test]
fn c06_bounded_incident_history_has_qualified_recovery_and_explicit_partiality() {
    let f = F::new();
    for n in 0..35 {
        f.cp(&format!("2026-12-05T00:{n:02}:00Z"));
        f.outcome(&format!("2026-12-05T00:{n:02}:30Z"));
    }
    f.pages();
    let text = f.text("Projects/Details/alpha.md");
    assert!(text.contains("00:34:30"));
    assert!(text.contains("00:33:30"));
    assert!(text.contains("history may be incomplete"));
    assert_eq!(text.matches("- recovered:").count(), 3);
    assert_eq!(text.matches("- open:").count(), 1);
    let report = f.ok("project-incidents", &["--project", "alpha"]);
    assert!(report.to_string().contains("recovered"));
}
#[test]
fn c06_runtime_only_diagnostics_report_comparisons_actually_performed() {
    let f = F::new();
    f.cp(A);
    Connection::open(f.db())
        .unwrap()
        .execute(
            "DELETE FROM observed_states WHERE state_type IN('project','project_environment')",
            [],
        )
        .unwrap();
    storage::put_observed_state(
        &f.db(),
        "runtime",
        "runtime:synthetic",
        B,
        &json!({"name":"rustc","version":"1.81.0","active_on_path":true}),
    )
    .unwrap();
    let v = f.ok("project-diagnose", &["--project", "alpha"]);
    assert!(!v["diagnostic"]["diff"]["runtime_added"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(v["comparison_performed"], true);
    let o = f.cmd(
        "project-diagnose",
        &["--project", "alpha", "--format", "text"],
    );
    assert!(o.status.success());
    assert!(String::from_utf8(o.stdout)
        .unwrap()
        .contains("Historical comparison performed: yes"));
}
#[test]
fn c06_unqualified_runtime_baseline_cannot_invent_runtime_addition() {
    use sha2::{Digest, Sha256};
    let f = F::new();
    f.cp(A);
    let cp = latest_project_checkpoint(&f.db(), "alpha")
        .unwrap()
        .unwrap();
    let mut e = cp.evidence;
    e["runtime_evidence"] = Value::Null;
    let h = format!("{:x}", Sha256::digest(serde_json::to_vec(&e).unwrap()));
    Connection::open(f.db())
        .unwrap()
        .execute(
            "UPDATE v2_checkpoints SET evidence_json=?1,evidence_hash=?2",
            params![e.to_string(), h],
        )
        .unwrap();
    storage::put_observed_state(
        &f.db(),
        "runtime",
        "runtime:synthetic",
        B,
        &json!({"name":"rustc","version":"1.81.0","active_on_path":true}),
    )
    .unwrap();
    let v = f.ok(
        "project-checkpoint",
        &["--project", "alpha", "--diff-latest"],
    );
    assert_eq!(v["diff"]["runtime_added"], json!([]));
    assert_eq!(v["diff"]["comparison_qualification"]["runtime"], false);
}
#[test]
fn c06_retained_or_truncated_runtime_inputs_do_not_certify_runtime_changes() {
    for truncated in [false, true] {
        let f = F::new();
        f.cp(A);
        for n in 0..if truncated { 129 } else { 1 } {
            storage::put_observed_state(&f.db(),"runtime",&format!("runtime:{n:03}"),B,&json!({"name":format!("synthetic{n}"),"active_on_path":true,"retained":!truncated})).unwrap();
        }
        let v = f.ok(
            "project-checkpoint",
            &["--project", "alpha", "--diff-latest"],
        );
        assert_eq!(v["diff"]["comparison_qualification"]["runtime"], false);
        assert_eq!(v["diff"]["runtime_added"], json!([]));
        assert_eq!(v["diff"]["runtime_removed"], json!([]));
        assert_eq!(v["diff"]["runtime_changed"], json!([]));
    }
}
#[test]
fn c06_cap_hit_runtime_baseline_cannot_certify_complete_comparison() {
    let f = F::new();
    for n in 0..129 {
        storage::put_observed_state(
            &f.db(),
            "runtime",
            &format!("runtime:{n:03}"),
            A,
            &json!({"name":format!("synthetic{n}"),"active_on_path":true}),
        )
        .unwrap();
    }
    f.cp(A);
    Connection::open(f.db()).unwrap().execute(
        "DELETE FROM observed_states WHERE state_type='runtime' AND rowid=(SELECT rowid FROM observed_states WHERE state_type='runtime' ORDER BY rowid LIMIT 1)", []).unwrap();
    let v = f.ok(
        "project-checkpoint",
        &["--project", "alpha", "--diff-latest"],
    );
    assert_eq!(v["diff"]["comparison_qualification"]["runtime"], false);
    assert_eq!(v["diff"]["runtime_added"], json!([]));
    assert_eq!(v["diff"]["runtime_removed"], json!([]));
}
