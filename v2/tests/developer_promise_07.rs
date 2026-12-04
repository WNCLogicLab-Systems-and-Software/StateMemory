//! Integrated synthetic acceptance only. No owner sources, network or project application code.
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::{tempdir, TempDir};
const A: &str = "2026-12-04T00:00:00.100000000Z";
const K: &str = "2026-12-03T19:00:00.100000001-05:00";
const B: &str = "2026-12-04T01:00:00.100000002+01:00";
const F: &str = "2026-12-04T00:00:00.100000003Z";
const D: &str = "2026-12-04T00:00:00.100000004Z";
const E: &str = "2026-12-04T00:00:00.100000005Z";
const R: &str = "2026-12-04T00:00:00.100000006Z";
fn put(p: impl AsRef<Path>, text: &str) {
    let p = p.as_ref();
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}
fn executable(p: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    put(p, text);
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
}
// Child-only seccomp policy: even AF_UNIX socket creation/connect is denied.
// No host network configuration, namespace, privilege or external service is used.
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
    _temp: TempDir,
    root: PathBuf,
    projects: PathBuf,
    generated: PathBuf,
    db: PathBuf,
    bin: PathBuf,
    core: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempdir().unwrap();
        let root = temp.path().to_path_buf();
        let f = Self {
            projects: root.join("Projects"),
            generated: root.join("Generated"),
            db: root.join("state/db"),
            bin: root.join("tools/bin"),
            core: root.join("core"),
            root,
            _temp: temp,
        };
        fs::create_dir_all(&f.bin).unwrap();
        fs::create_dir_all(f.root.join("home")).unwrap();
        executable(
            &f.bin.join("git"),
            &format!(
                "#!/bin/sh\nif [ -e '{}' ]; then\n  case \"$*\" in\n    *rev-parse*HEAD*)\n      for a in \"$@\"; do\n        case \"$a\" in\n          /proc/*|*/Projects/demo)\n            if [ \"$(/usr/bin/readlink -f \"$a\" 2>/dev/null)\" = '{}' ]; then exit 7; fi\n            ;;\n        esac\n      done\n      ;;\n  esac\nfi\nexec /usr/bin/git \"$@\"\n",
                f.root.join("git-unavailable").display(),
                f.projects.join("demo").display()
            ),
        );
        for (name, version) in [("a", "3.12.1"), ("b", "3.13.1")] {
            executable(&f.root.join(format!("tools/{name}/python3")),&format!("#!/bin/sh\ncase \"$0\" in */.venv/bin/python) : > '{}' ;; esac\nif [ -e '{}' ] && [ '{name}' = b ]; then exit 7; fi\nprintf 'Python {version}\\n'\n",f.root.join("project-executed").display(),f.root.join("runtime-unavailable").display()));
        }
        std::os::unix::fs::symlink(f.root.join("tools/a/python3"), f.bin.join("python3")).unwrap();
        for name in ["demo", "other"] {
            let p = f.projects.join(name);
            fs::create_dir_all(p.join(".venv/bin")).unwrap();
            put(
                p.join("pyproject.toml"),
                &format!(
                    "[project]\nname = '{name}'\nversion = '0.1.0'\nrequires-python = '==3.12.1'\n"
                ),
            );
            put(p.join(".python-version"), "3.12.1\n");
            put(p.join(".venv/pyvenv.cfg"), "home = PRIVATE_CONFIG_CANARY\n");
            put(p.join(".gitignore"), ".venv/\n");
            std::os::unix::fs::symlink(f.root.join("tools/a/python3"), p.join(".venv/bin/python"))
                .unwrap();
            f.git(name, &["init", "-q", "-b", "main"]);
            f.git(name, &["config", "user.name", "Synthetic Fixture"]);
            f.git(name, &["config", "user.email", "fixture@example.invalid"]);
            f.git(
                name,
                &["add", "pyproject.toml", ".python-version", ".gitignore"],
            );
            f.git(name, &["commit", "-qm", "baseline"]);
            let head = f.git(name, &["rev-parse", "HEAD"]);
            f.git(
                name,
                &[
                    "remote",
                    "add",
                    "origin",
                    "https://example.invalid/fixture.git",
                ],
            );
            f.git(
                name,
                &["update-ref", "refs/remotes/origin/main", head.trim()],
            );
            f.git(name, &["config", "branch.main.remote", "origin"]);
            f.git(name, &["config", "branch.main.merge", "refs/heads/main"]);
        }
        for path in [
            "etc",
            "proc/sys/kernel/random",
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
            fs::create_dir_all(f.core.join(path)).unwrap();
        }
        put(
            f.core.join("etc/os-release"),
            "ID=fixture\nVERSION_ID=1\nPRETTY_NAME=Synthetic Linux\n",
        );
        put(f.core.join("proc/sys/kernel/osrelease"), "1.0-fixture\n");
        put(
            f.core.join("proc/sys/kernel/random/boot_id"),
            "00000000-0000-0000-0000-000000000000\n",
        );
        put(f.core.join("proc/cpuinfo"),"processor: 0\nmodel name: Synthetic CPU\nphysical id: 0\ncore id: 0\nflags: sse2 vmx\n");
        put(
            f.core.join("proc/meminfo"),
            "MemTotal: 1024 kB\nMemFree: 512 kB\n",
        );
        put(f.core.join("sys/class/dmi/id/sys_vendor"), "Fixture\n");
        put(f.core.join("proc/self/mountinfo"), "");
        put(f.core.join("sys/class/drm/card0/device/vendor"), "0x1002");
        put(f.core.join("sys/class/drm/card0/device/device"), "0x1234");
        f.driver("fixture-a");
        f.config(Some(&["core", "developer"]), true, false);
        f
    }
    fn config(&self, profiles: Option<&[&str]>, relationships: bool, historical: bool) {
        let mut cfg = json!({"database_path":self.db,"generated_root":self.generated,"projects_root":self.projects,"project_metadata_path":self.root.join("projects.json"),"first_run_notice_acknowledged":true,"consented_profiles":["core","developer"],"historical_access_enabled":historical,"provenance":{"repository_relationships":relationships,"runtime_managers":{"nvm":{"enabled":false,"root":self.root.join("nvm")},"uv":{"enabled":false,"root":self.root.join("uv")},"rustup":{"enabled":false,"root":self.root.join("rustup")}}}});
        if let Some(p) = profiles {
            cfg["profiles"] = json!(p);
        }
        put(self.root.join("config.json"), &cfg.to_string());
    }
    fn command(&self, program: &Path) -> Command {
        use std::os::unix::process::CommandExt;
        let mut c = Command::new(program);
        c.env_clear()
            .env("HOME", self.root.join("home"))
            .env("PATH", &self.bin)
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .env("STATEMEMORY_CORE_FIXTURE_ROOT", &self.core)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.root.join("absent-git-config"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("NVM_DIR", self.root.join("nvm"))
            .env("UV_PYTHON_INSTALL_DIR", self.root.join("uv"))
            .env("RUSTUP_HOME", self.root.join("rustup"))
            .current_dir(&self.root);
        unsafe {
            c.pre_exec(|| deny_network());
        }
        c
    }
    fn git(&self, project: &str, args: &[&str]) -> String {
        let o = self
            .command(Path::new("/usr/bin/git"))
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "commit.gpgsign=false",
                "-C",
            ])
            .arg(self.projects.join(project))
            .args(args)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "fixture Git failed: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }
    fn invoke(&self, args: &[&str]) -> Output {
        self.command(Path::new(env!("CARGO_BIN_EXE_statememoryd")))
            .args(args)
            .args(["--config", "config.json"])
            .output()
            .unwrap()
    }
    fn cli(&self, args: &[&str]) -> Value {
        let o = self.invoke(args);
        assert!(
            o.status.success(),
            "{}: {}",
            args[0],
            String::from_utf8_lossy(&o.stderr)
        );
        serde_json::from_slice(&o.stdout).unwrap()
    }
    fn scan(&self, at: &str) -> Value {
        self.cli(&[
            "reconcile",
            "--observed-at",
            at,
            "--mise-executable",
            self.root.join("no-mise").to_str().unwrap(),
            "--context-snapshot",
            self.root.join("no-context").to_str().unwrap(),
        ])
    }
    fn checkpoint(&self, at: &str) -> Value {
        self.cli(&[
            "project-checkpoint",
            "--project",
            "demo",
            "--success-source",
            "tests-passed",
            "--observed-at",
            at,
        ])["checkpoint"]
            .clone()
    }
    fn diagnose(&self, id: &str) -> Value {
        self.cli(&[
            "project-diagnose",
            "--project",
            "demo",
            "--checkpoint-id",
            id,
            "--pre-failure-window-minutes",
            "1",
        ])
    }
    fn driver(&self, name: &str) {
        let target = self.core.join("sys/bus/pci/drivers").join(name);
        fs::create_dir_all(&target).unwrap();
        let alias = self.core.join("sys/class/drm/card0/device/driver");
        if alias.symlink_metadata().is_ok() {
            fs::remove_file(&alias).unwrap();
        }
        std::os::unix::fs::symlink(target, alias).unwrap();
    }
    fn change(&self) {
        put(self.projects.join("demo/.python-version"), "3.13.1\n");
        put(
            self.projects.join("demo/pyproject.toml"),
            "[project]\nname = 'demo'\nversion = '0.2.0'\nrequires-python = '==3.13.1'\n",
        );
        self.git("demo", &["checkout", "-qb", "feature"]);
        self.git("demo", &["add", ".python-version", "pyproject.toml"]);
        self.git("demo", &["commit", "-qm", "change"]);
        for link in [
            self.bin.join("python3"),
            self.projects.join("demo/.venv/bin/python"),
        ] {
            fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(self.root.join("tools/b/python3"), link).unwrap();
        }
        self.driver("fixture-b");
        put(
            self.core.join("proc/meminfo"),
            "MemTotal: 1024 kB\nMemFree: 256 kB\n",
        );
    }
    fn state(&self, kind: &str, subject: &str) -> Value {
        let c = Connection::open(&self.db).unwrap();
        let text: String = c
            .query_row(
                "SELECT state_json FROM observed_states WHERE state_type=? AND subject=?",
                [kind, subject],
                |r| r.get(0),
            )
            .unwrap();
        serde_json::from_str(&text).unwrap()
    }
    fn v2(&self, kind: &str, subject: &str) -> Value {
        statememory::v2_storage::get_v2_state(&self.db, kind, subject)
            .unwrap()
            .unwrap()
    }
    fn event_count(&self) -> i64 {
        let c = Connection::open(&self.db).unwrap();
        c.query_row(
            "SELECT (SELECT count(*) FROM events)+(SELECT count(*) FROM v2_events)",
            [],
            |r| r.get(0),
        )
        .unwrap()
    }
}
#[test]
fn d07_offline_guard_denies_network_without_host_changes() {
    let child = unsafe { libc::fork() };
    assert!(child >= 0);
    if child == 0 {
        unsafe {
            let guarded = deny_network().is_ok();
            let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            let denied = fd < 0 && *libc::__errno_location() == libc::EPERM;
            libc::_exit(if guarded && denied { 0 } else { 1 });
        }
    }
    let mut status = 0;
    assert_eq!(unsafe { libc::waitpid(child, &mut status, 0) }, child);
    assert_eq!(status, 0);
}
#[test]
fn d07_known_good_changes_failure_incomplete_recovery_cli_journey() {
    let f = Fixture::new();
    let scan = f.scan(A);
    assert_eq!(scan["overall_status"], "healthy");
    assert_eq!(scan["adapters"]["compatibility-v1"]["status"], "healthy");
    assert_eq!(scan["adapters"]["core-v2"]["status"], "healthy");
    assert_eq!(scan["adapters"]["developer-v2"]["status"], "healthy");
    assert_eq!(scan["adapters"]["toolchain-v2"]["status"], "healthy");
    assert_eq!(scan["adapters"]["snapshot-v2"]["status"], "healthy");
    assert_eq!(scan["adapters"]["context-v2"]["status"], "disabled");
    assert_eq!(scan["adapters"]["local-ai-v2"]["status"], "disabled");
    assert_eq!(scan["adapters"]["gaming-v2"]["status"], "disabled");
    let project = f.state("project", "demo");
    let other = f.state("project", "other");
    assert_ne!(
        project["git"]["relationships"]["repository_ref"],
        other["git"]["relationships"]["repository_ref"]
    );
    assert_eq!(
        project["git"]["relationships"]["identity_status"],
        "verified"
    );
    assert_eq!(
        project["git"]["relationships"]["upstream"]["status"],
        "configured"
    );
    assert_eq!(project["git"]["relationships"]["upstream"]["ahead"], 0);
    assert_eq!(project["git"]["relationships"]["upstream"]["behind"], 0);
    let hw_a = statememory::v2_storage::list_v2_states(&f.db, "core-hardware")
        .unwrap()
        .into_iter()
        .find(|r| r.subject == "system:hardware")
        .unwrap();
    assert_eq!(hw_a.state["memory_total_kib"], 1024);
    assert_eq!(
        f.v2("core-graphics", "graphics:card0")["driver"],
        "fixture-a"
    );
    let req_a =
        statememory::v2_storage::list_v2_states(&f.db, "developer-toolchain-project-request")
            .unwrap()
            .into_iter()
            .find(|r| r.state["project_id"] == "demo")
            .unwrap();
    assert_eq!(
        req_a.state["runtime_relationship"]["status"],
        "observed_compatible"
    );
    assert!(f.state("project_environment", "demo")["descriptors"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["path"] == "pyproject.toml"));
    let known = f.checkpoint(K);
    let id = known["checkpoint_id"].as_str().unwrap();
    assert!(known["evidence_hash"].is_string());
    let stable_before = statememory::checkpoints::get_project_checkpoint(&f.db, id)
        .unwrap()
        .unwrap();
    assert_eq!(
        stable_before.evidence["provenance_scope"],
        "developer-resolved-v1"
    );
    f.change();
    f.scan(B);
    let project_b = f.state("project", "demo");
    assert_ne!(project_b["git"]["head"], project["git"]["head"]);
    assert_eq!(project_b["git"]["branch"], "feature");
    assert_eq!(
        project_b["git"]["relationships"]["repository_ref"],
        project["git"]["relationships"]["repository_ref"]
    );
    assert_eq!(
        f.v2("core-graphics", "graphics:card0")["driver"],
        "fixture-b"
    );
    let hw_b = statememory::v2_storage::list_v2_states(&f.db, "core-hardware")
        .unwrap()
        .into_iter()
        .find(|r| r.subject == "system:hardware")
        .unwrap();
    assert_eq!(
        hw_b.last_changed_at, hw_a.last_changed_at,
        "transient MemFree change must not manufacture a hardware change"
    );
    let req_b =
        statememory::v2_storage::list_v2_states(&f.db, "developer-toolchain-project-request")
            .unwrap()
            .into_iter()
            .find(|r| r.state["project_id"] == "demo")
            .unwrap();
    assert_eq!(
        req_b.state["runtime_relationship"]["status"],
        "observed_compatible"
    );
    assert_eq!(
        req_b.state["runtime_relationship"]["observed_version"],
        json!([3, 13, 1])
    );
    f.cli(&[
        "project-outcome",
        "--project",
        "demo",
        "--kind",
        "tests",
        "--status",
        "failed",
        "--source",
        "synthetic-test-failure",
        "--observed-at",
        F,
    ]);
    let diagnostic = f.diagnose(id);
    let report = &diagnostic["diagnostic"];
    assert_eq!(report["causation"], "not-inferred");
    assert_eq!(report["diff"]["git_head_changed"], true);
    assert_eq!(report["diff"]["project_environment_changed"], true);
    assert_eq!(
        report["first_observed_failure_or_degradation"]["occurred_at"],
        F
    );
    assert_eq!(
        report["first_observed_failure_or_degradation"]["causation"],
        "not-inferred"
    );
    assert_eq!(
        report["pre_failure_evidence_window"]["causation"],
        "not-inferred"
    );
    assert!(!report["candidate_event_refs_before_failure"]
        .as_array()
        .unwrap()
        .is_empty());
    for group in report["grouped_changes"].as_array().unwrap() {
        assert_eq!(group["causation"], "not-inferred");
    }
    assert!(report["candidate_changes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["source"] == "statememory-v2-core"));
    let incidents_open = f.cli(&["project-incidents", "--project", "demo"]);
    assert_eq!(incidents_open["causation"], "not-inferred");
    assert_eq!(incidents_open["incidents"][0]["state"], "open");
    assert_eq!(
        incidents_open["incidents"][0]["anchor"]["checkpoint_id"],
        id
    );
    let preview_c = f.cli(&["evidence-preview"]);
    assert_eq!(preview_c["protocol"], "logiclab-statememory-evidence");
    assert!(!f.root.join("project-executed").exists());
    let events = f.event_count();
    fs::remove_file(f.core.join("proc/meminfo")).unwrap();
    fs::rename(
        f.projects.join("demo/.venv/pyvenv.cfg"),
        f.root.join("saved-cfg"),
    )
    .unwrap();
    fs::create_dir(f.projects.join("demo/.venv/pyvenv.cfg")).unwrap();
    put(f.root.join("runtime-unavailable"), "probe failure");
    put(f.root.join("git-unavailable"), "probe failure");
    f.scan(D);
    let hw_d = statememory::v2_storage::list_v2_states(&f.db, "core-hardware")
        .unwrap()
        .into_iter()
        .find(|r| r.subject == "system:hardware")
        .unwrap();
    assert_eq!(hw_d.state["memory_total_kib"], 1024);
    assert_ne!(
        hw_d.last_verified_at.as_deref(),
        Some(D),
        "failed memory probe must not advance hardware verification clock"
    );
    let cov_projects_d = statememory::storage::list_collector_coverage(&f.db)
        .unwrap()
        .into_iter()
        .find(|c| c.collector_id == "projects")
        .unwrap();
    assert_ne!(cov_projects_d.last_success_at.as_deref(), Some(D));
    // Independent healthy project 'other' and GPU driver remain observed during demo's partial failure.
    assert_eq!(
        f.state("project", "other")["git"]["relationships"]["identity_status"],
        "verified"
    );
    assert_eq!(
        f.v2("core-graphics", "graphics:card0")["driver"],
        "fixture-b"
    );
    let req_d =
        statememory::v2_storage::list_v2_states(&f.db, "developer-toolchain-project-request")
            .unwrap()
            .into_iter()
            .find(|r| r.state["project_id"] == "demo")
            .unwrap();
    assert_ne!(
        req_d.last_verified_at.as_deref(),
        Some(D),
        "incomplete sources must not advance runtime relationship verification clock"
    );
    let tc_cov_d = statememory::v2_storage::list_v2_coverage(&f.db)
        .unwrap()
        .into_iter()
        .find(|c| c.collector_id == "developer-toolchains")
        .unwrap();
    assert_eq!(tc_cov_d.coverage_status, "degraded");
    assert_ne!(tc_cov_d.last_success_at.as_deref(), Some(D));
    let failed = f.diagnose(id);
    assert!(!failed["diagnostic"]["coverage_limitations"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(
        f.event_count(),
        events,
        "failed observations/transient values manufactured changes"
    );
    put(
        f.core.join("proc/meminfo"),
        "MemTotal: 1024 kB\nMemFree: 128 kB\n",
    );
    fs::remove_dir(f.projects.join("demo/.venv/pyvenv.cfg")).unwrap();
    fs::rename(
        f.root.join("saved-cfg"),
        f.projects.join("demo/.venv/pyvenv.cfg"),
    )
    .unwrap();
    fs::remove_file(f.root.join("runtime-unavailable")).unwrap();
    fs::remove_file(f.root.join("git-unavailable")).unwrap();
    let rec_e = f.scan(E);
    assert_eq!(rec_e["adapters"]["compatibility-v1"]["status"], "healthy");
    assert_eq!(rec_e["adapters"]["core-v2"]["status"], "healthy");
    assert_eq!(rec_e["adapters"]["developer-v2"]["status"], "healthy");
    assert_eq!(rec_e["adapters"]["toolchain-v2"]["status"], "healthy");
    let hw_e = statememory::v2_storage::list_v2_states(&f.db, "core-hardware")
        .unwrap()
        .into_iter()
        .find(|r| r.subject == "system:hardware")
        .unwrap();
    assert_eq!(hw_e.last_verified_at.as_deref(), Some(E));
    assert_eq!(
        f.event_count(),
        events,
        "recovery manufactured configuration events"
    );
    let recovered = f.checkpoint(R);
    assert_ne!(known["checkpoint_id"], recovered["checkpoint_id"]);
    let diagnostic = f.diagnose(id);
    assert_eq!(
        diagnostic["diagnostic"]["first_known_good_after_failure"]["checkpoint_id"],
        recovered["checkpoint_id"]
    );
    assert_eq!(
        diagnostic["diagnostic"]["recovery_evidence_interval"]["start_at"],
        F
    );
    assert_eq!(
        diagnostic["diagnostic"]["recovery_evidence_interval"]["end_at"],
        R
    );
    let incidents_recovered = f.cli(&["project-incidents", "--project", "demo"]);
    assert_eq!(incidents_recovered["incidents"][0]["state"], "recovered");
    assert_eq!(
        incidents_recovered["incidents"][0]["recovery"]["checkpoint_id"],
        recovered["checkpoint_id"]
    );
    assert_eq!(
        statememory::checkpoints::get_project_checkpoint(&f.db, id)
            .unwrap()
            .unwrap(),
        stable_before
    );
    assert!(!diagnostic.to_string().contains("PRIVATE_CONFIG_CANARY"));
    assert!(!f.root.join("project-executed").exists());
    println!(
        "D07_JOURNEY_RECEIPT {}",
        json!({"stages":["known-good","changes","failure","incomplete","recovered"],"checkpoint_hash":known["evidence_hash"],"checkpoint_id":known["checkpoint_id"],"recovery_hash":recovered["evidence_hash"],"causation":"not-inferred","offline_socket_connect_denied":true})
    );
}
#[test]
fn d07_hidden_malformed_profile_cannot_interfere_with_computer_map() {
    let f = Fixture::new();
    f.scan(A);
    f.config(Some(&["developer"]), true, false);
    let before = f.cli(&["computer-map"]);
    let c = Connection::open(&f.db).unwrap();
    c.execute("INSERT INTO observed_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('private-hidden','PRIVATE_HIDDEN_CANARY',?,'{','hidden','ai','resolved')",[A]).unwrap();
    let after = f.cli(&["computer-map"]);
    assert_eq!(before, after);
    assert!(!after.to_string().contains("PRIVATE_HIDDEN_CANARY"));
}
#[test]
fn d07_hidden_malformed_states_cannot_interfere_with_snapshot() {
    use statememory::profile::Profile;
    let f = Fixture::new();
    f.scan(A);
    let before = statememory::snapshot::build_current_snapshot_with_profiles(
        &f.db,
        A,
        Some(&[Profile::Developer]),
    )
    .unwrap();
    let c = Connection::open(&f.db).unwrap();
    c.execute("INSERT INTO observed_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('private-hidden','PRIVATE_HIDDEN_CANARY',?,'{','hidden','ai','resolved')",[A]).unwrap();
    let after = statememory::snapshot::build_current_snapshot_with_profiles(
        &f.db,
        A,
        Some(&[Profile::Developer]),
    )
    .unwrap();
    assert_eq!(before, after);
}
#[test]
fn d07_hidden_malformed_coverage_cannot_interfere_with_ordinary_surfaces() {
    use statememory::profile::Profile;
    let f = Fixture::new();
    f.scan(A);
    f.config(Some(&["developer"]), true, false);
    let before = f.cli(&["computer-map"]);
    let snap = statememory::snapshot::build_current_snapshot_with_profiles(
        &f.db,
        A,
        Some(&[Profile::Developer]),
    )
    .unwrap();
    let c = Connection::open(&f.db).unwrap();
    c.execute("INSERT INTO collector_coverage(collector_id,delivery_mode,coverage_status,last_success_at,reason_code,attribution_profile,attribution_status) VALUES('core-private-hidden','invalid','invalid',?,'PRIVATE_HIDDEN_CANARY','core','resolved')",[A]).unwrap();
    assert_eq!(f.cli(&["computer-map"]), before);
    assert_eq!(
        statememory::snapshot::build_current_snapshot_with_profiles(
            &f.db,
            A,
            Some(&[Profile::Developer])
        )
        .unwrap(),
        snap
    );
}
#[test]
fn d07_misattributed_and_hidden_v1_v2_rows_cannot_interfere_with_status_or_reconcile() {
    let f = Fixture::new();
    f.scan(A);
    f.config(Some(&["core"]), true, false);
    let core_map = f.cli(&["computer-map"]);
    let core_snap = statememory::snapshot::build_current_snapshot_with_profiles(
        &f.db,
        A,
        Some(&[statememory::profile::Profile::Core]),
    )
    .unwrap();
    let core_status = f.cli(&["status"]);
    let c = Connection::open(&f.db).unwrap();
    // Misattributed V1 state & coverage claiming 'core' on developer-owned types/collectors.
    c.execute(
        "INSERT INTO observed_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('project','PRIVATE_MISATTRIBUTED_CANARY',?,'{','bad','core','resolved')",
        [A],
    )
    .unwrap();
    c.execute(
        "INSERT OR REPLACE INTO collector_coverage(collector_id,delivery_mode,coverage_status,last_success_at,reason_code,attribution_profile,attribution_status) VALUES('projects','invalid','invalid',?,'PRIVATE_MISATTRIBUTED_CANARY','core','resolved')",
        [A],
    )
    .unwrap();
    drop(c);
    assert_eq!(f.cli(&["computer-map"]), core_map);
    assert_eq!(
        statememory::snapshot::build_current_snapshot_with_profiles(
            &f.db,
            A,
            Some(&[statememory::profile::Profile::Core]),
        )
        .unwrap(),
        core_snap
    );
    assert_eq!(f.cli(&["status"]), core_status);

    // Hidden malformed V1 coverage + unresolved/hidden V2 rows must not break status or reconcile under core+developer.
    let f2 = Fixture::new();
    f2.scan(A);
    let dev_status_before = f2.cli(&["status"]);
    assert!(
        dev_status_before["coverage"]["v1_collectors"]
            .as_u64()
            .unwrap()
            > 0,
        "expected visible v1 collectors before injection: {dev_status_before}"
    );
    let c = Connection::open(&f2.db).unwrap();
    c.execute(
        "INSERT INTO collector_coverage(collector_id,delivery_mode,coverage_status,last_success_at,reason_code,attribution_profile,attribution_status) VALUES('core-hidden-status-bad','invalid','invalid',?,'PRIVATE_HIDDEN_CANARY','ai','resolved')",
        [A],
    )
    .unwrap();
    c.execute(
        "INSERT INTO v2_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('developer-toolchain-mise','hidden-bad',?,'{','bad','unknown','unresolved')",
        [A],
    )
    .unwrap();
    c.execute(
        "INSERT INTO v2_collector_coverage(collector_id,coverage_status,observed_at,reason_code,attribution_profile,attribution_status) VALUES('ai-hidden-status-bad','unavailable',?,X'FF','ai','resolved')",
        [A],
    )
    .unwrap();
    drop(c);
    let dev_status_after = f2.cli(&["status"]);
    assert_eq!(
        dev_status_after["coverage"], dev_status_before["coverage"],
        "hidden malformed V1/V2 coverage interfered with status counts"
    );
    let rec = f2.scan(B);
    assert_eq!(rec["overall_status"], "healthy");

    // Misattributed 'project' and 'projects'/'compatibility_v1' rows must not fail reconcile or collect_developer_descriptors when developer is enabled.
    let f3 = Fixture::new();
    f3.scan(A);
    let c = Connection::open(&f3.db).unwrap();
    c.execute(
        "INSERT INTO observed_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('project','PRIVATE_MISATTRIBUTED_CANARY',?,'{','bad','core','resolved')",
        [A],
    )
    .unwrap();
    c.execute(
        "INSERT OR REPLACE INTO collector_coverage(collector_id,delivery_mode,coverage_status,last_success_at,reason_code,attribution_profile,attribution_status) VALUES('projects','invalid','invalid',?,'PRIVATE_MISATTRIBUTED_CANARY','core','resolved')",
        [A],
    )
    .unwrap();
    c.execute(
        "INSERT OR REPLACE INTO collector_coverage(collector_id,delivery_mode,coverage_status,last_success_at,reason_code,attribution_profile,attribution_status) VALUES('compatibility_v1','invalid','invalid',?,'PRIVATE_MISATTRIBUTED_CANARY','unknown','unresolved')",
        [A],
    )
    .unwrap();
    drop(c);
    let dev_res =
        statememory::collectors::developer::collect_developer_descriptors_rooted(&f3.db, &f3.root)
            .unwrap();
    assert!(!dev_res.complete);
    let rec3 = f3.scan(B);
    assert_ne!(rec3["overall_status"], "failed");
    assert!(!f3
        .cli(&["computer-map"])
        .to_string()
        .contains("PRIVATE_MISATTRIBUTED_CANARY"));
}
#[test]
fn d07_multi_project_events_do_not_leak_or_crowd_out_before_limit() {
    use statememory::storage::{record_event, NewEvent};
    use statememory::v2_storage::{record_v2_event, NewV2Event};
    let f = Fixture::new();
    f.scan(A);
    let known = f.checkpoint(K);
    let id = known["checkpoint_id"].as_str().unwrap();

    // Flood unrelated 'other' project events immediately after demo's checkpoint.
    for (idx, ts) in [
        "2026-12-04T00:00:00.100000010Z",
        "2026-12-04T00:00:00.100000011Z",
        "2026-12-04T00:00:00.100000012Z",
    ]
    .iter()
    .enumerate()
    {
        record_event(
            &f.db,
            NewEvent {
                occurred_at: ts,
                recorded_at: ts,
                event_type: "runtime_state_changed",
                category: "software",
                subject: &format!("other-venv-{idx}"),
                source: "statememory-scan",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(
                    &json!({"name": "python", "manager": "venv", "project": "other"}),
                ),
                details: None,
                event_key: None,
            },
        )
        .unwrap();
        record_v2_event(
            &f.db,
            NewV2Event {
                occurred_at: ts,
                recorded_at: ts,
                event_type: "developer_state_changed",
                category: "project",
                subject: "developer-project:other",
                source: "statememory-v2-developer",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"project_id": "other"})),
                details: None,
            },
        )
        .unwrap();
    }
    // Now record exactly one genuine V1 and one genuine V2 event for 'demo'.
    record_event(
        &f.db,
        NewEvent {
            occurred_at: "2026-12-04T00:00:00.100000020Z",
            recorded_at: "2026-12-04T00:00:00.100000020Z",
            event_type: "runtime_state_changed",
            category: "software",
            subject: "demo-venv",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "python", "manager": "venv", "project": "demo"})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    record_v2_event(
        &f.db,
        NewV2Event {
            occurred_at: "2026-12-04T00:00:00.100000021Z",
            recorded_at: "2026-12-04T00:00:00.100000021Z",
            event_type: "developer_state_changed",
            category: "project",
            subject: "developer-project:demo",
            source: "statememory-v2-developer",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"project_id": "demo"})),
            details: None,
        },
    )
    .unwrap();

    let diag = f.cli(&[
        "project-diagnose",
        "--project",
        "demo",
        "--checkpoint-id",
        id,
        "--limit",
        "2",
    ]);
    let candidates = diag["diagnostic"]["candidate_changes"].as_array().unwrap();
    assert_eq!(
        candidates.len(),
        2,
        "other project crowded out demo: {candidates:?}"
    );
    assert_eq!(diag["diagnostic"]["timeline_truncated"], false);
    assert!(candidates
        .iter()
        .all(|c| c["subject"] != "developer-project:other"));
    assert!(candidates
        .iter()
        .any(|c| c["subject"] == "developer-project:demo"));
}
#[test]
fn d07_genuine_pyvenv_cfg_modification_records_descriptor_change() {
    let f = Fixture::new();
    f.scan(A);
    let before = f.state("project_environment", "demo");
    let events_before = f.event_count();
    put(
        f.projects.join("demo/.venv/pyvenv.cfg"),
        "home = PRIVATE_CONFIG_CANARY_2\n",
    );
    f.scan(B);
    let after = f.state("project_environment", "demo");
    assert_ne!(before, after);
    assert!(
        f.event_count() > events_before,
        "genuine pyvenv.cfg modification must emit a descriptor-change event"
    );
    let c = Connection::open(&f.db).unwrap();
    let env_events: i64 = c
        .query_row(
            "SELECT count(*) FROM events WHERE event_type='project_environment_changed' AND subject='demo'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(env_events, 1);
    assert!(!after.to_string().contains("PRIVATE_CONFIG_CANARY_2"));
}
#[test]
fn d07_chronology_precision_offsets_equal_instants_and_boundaries() {
    use statememory::storage::{record_event, NewEvent};
    use statememory::v2_storage::{record_v2_event, NewV2Event};
    let f = Fixture::new();
    f.scan("2026-12-03T23:55:00Z");
    // Checkpoint at 2026-12-03T19:00:00.500-05:00 == 2026-12-04T00:00:00.500Z
    let cp_at = "2026-12-03T19:00:00.500-05:00";
    let known = f.checkpoint(cp_at);
    let cp_id = known["checkpoint_id"].as_str().unwrap();
    let cp = statememory::checkpoints::get_project_checkpoint(&f.db, cp_id)
        .unwrap()
        .unwrap();
    let keys: std::collections::BTreeSet<_> =
        cp.evidence.as_object().unwrap().keys().cloned().collect();
    let expected_keys: std::collections::BTreeSet<String> = [
        "git_head",
        "project_environment_hash",
        "project_state_hash",
        "provenance_scope",
        "runtime_evidence",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(keys, expected_keys);
    assert_eq!(cp.evidence["provenance_scope"], "developer-resolved-v1");

    // Equal-instant boundary event AT checkpoint (different offset +01:00) MUST be excluded.
    record_event(
        &f.db,
        NewEvent {
            occurred_at: "2026-12-04T01:00:00.500000+01:00",
            recorded_at: "2026-12-04T01:00:00.500000+01:00",
            event_type: "runtime_state_changed",
            category: "software",
            subject: "at-checkpoint-excluded",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "at-checkpoint-excluded", "project": "demo"})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    // Fractional sub-second ordering across mixed offsets:
    // +01:00 (.500000001Z) < -05:00 (.500000002Z); tie at .500000002Z orders v1 before v2.
    record_v2_event(
        &f.db,
        NewV2Event {
            occurred_at: "2026-12-03T19:00:00.500000002-05:00",
            recorded_at: "2026-12-03T19:00:00.500000002-05:00",
            event_type: "developer_state_changed",
            category: "project",
            subject: "developer-project:demo",
            source: "statememory-v2-developer",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"step": "tie-v2"})),
            details: None,
        },
    )
    .unwrap();
    record_event(
        &f.db,
        NewEvent {
            occurred_at: "2026-12-04T00:00:00.500000002Z",
            recorded_at: "2026-12-04T00:00:00.500000002Z",
            event_type: "runtime_state_changed",
            category: "software",
            subject: "tie-v1",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "tie-v1", "project": "demo"})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    record_event(
        &f.db,
        NewEvent {
            occurred_at: "2026-12-04T01:00:00.500000001+01:00",
            recorded_at: "2026-12-04T01:00:00.500000001+01:00",
            event_type: "runtime_state_changed",
            category: "software",
            subject: "earliest-frac",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "earliest-frac", "project": "demo"})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    // Failure at 2026-12-04T00:00:00.600Z; event AT failure excluded from pre-failure window and recovery interval.
    let fail_at = "2026-12-04T00:00:00.600Z";
    record_event(
        &f.db,
        NewEvent {
            occurred_at: "2026-12-04T01:00:00.6+01:00",
            recorded_at: "2026-12-04T01:00:00.6+01:00",
            event_type: "runtime_state_changed",
            category: "software",
            subject: "at-failure-excluded",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "at-failure-excluded", "project": "demo"})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    f.cli(&[
        "project-outcome",
        "--project",
        "demo",
        "--kind",
        "tests",
        "--status",
        "failed",
        "--source",
        "chronology-test",
        "--observed-at",
        fail_at,
    ]);
    // Event strictly inside recovery interval (between fail_at and rec_at) and event AT recovery (excluded).
    record_event(
        &f.db,
        NewEvent {
            occurred_at: "2026-12-04T00:00:00.650Z",
            recorded_at: "2026-12-04T00:00:00.650Z",
            event_type: "runtime_state_changed",
            category: "software",
            subject: "during-recovery",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "during-recovery", "project": "demo"})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    let rec_at = "2026-12-03T19:00:00.700-05:00";
    record_event(
        &f.db,
        NewEvent {
            occurred_at: "2026-12-04T01:00:00.700+01:00",
            recorded_at: "2026-12-04T01:00:00.700+01:00",
            event_type: "runtime_state_changed",
            category: "software",
            subject: "at-recovery-excluded",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "at-recovery-excluded", "project": "demo"})),
            details: None,
            event_key: None,
        },
    )
    .unwrap();
    f.checkpoint(rec_at);

    let diag = f.diagnose(cp_id);
    assert_eq!(
        diag["diagnostic"]["reference_scope"],
        "visible-profile-prefix"
    );
    let cands = diag["diagnostic"]["candidate_changes"].as_array().unwrap();
    let subjects: Vec<_> = cands
        .iter()
        .map(|c| c["subject"].as_str().unwrap())
        .collect();
    assert!(!subjects.contains(&"at-checkpoint-excluded"));
    assert_eq!(
        &subjects[..3],
        &["earliest-frac", "tie-v1", "developer-project:demo"],
        "fractional/tie ordering mismatch: {subjects:?}"
    );
    assert_eq!(cands[1]["source_stream"], "v1");
    assert_eq!(cands[2]["source_stream"], "v2");
    assert_eq!(
        diag["diagnostic"]["candidate_event_refs_before_failure"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        diag["diagnostic"]["pre_failure_evidence_window"]["candidate_event_refs"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        diag["diagnostic"]["recovery_evidence_interval"]["candidate_event_refs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        statememory::checkpoints::get_project_checkpoint(&f.db, cp_id)
            .unwrap()
            .unwrap(),
        cp
    );
}
#[test]
fn d07_privacy_authorization_matrix_revocation_and_historical_access() {
    let f = Fixture::new();
    // 1. Omitted profiles defaults strictly to Core-only.
    put(
        f.root.join("config.json"),
        &json!({
            "database_path": f.db,
            "generated_root": f.generated,
            "projects_root": f.projects,
            "project_metadata_path": f.root.join("projects.json"),
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core", "developer"]
        })
        .to_string(),
    );
    let core_default_scan = f.scan(A);
    assert_eq!(
        core_default_scan["adapters"]["core-v2"]["status"],
        "healthy"
    );
    assert_eq!(
        core_default_scan["adapters"]["developer-v2"]["status"],
        "disabled"
    );
    assert!(!f
        .invoke(&[
            "project-checkpoint",
            "--project",
            "demo",
            "--success-source",
            "tests-passed",
            "--observed-at",
            K
        ])
        .status
        .success());

    // 2. Missing consent, malformed JSON, and unknown profile fail closed without modifying DB.
    let db_bytes = fs::read(&f.db).unwrap();
    put(
        f.root.join("config.json"),
        &json!({
            "database_path": f.db,
            "generated_root": f.generated,
            "projects_root": f.projects,
            "profiles": ["core", "developer"],
            "first_run_notice_acknowledged": false
        })
        .to_string(),
    );
    assert!(!f
        .invoke(&["reconcile", "--observed-at", B])
        .status
        .success());
    put(f.root.join("config.json"), "{invalid-json");
    assert!(!f.invoke(&["computer-map"]).status.success());
    put(
        f.root.join("config.json"),
        &json!({"database_path": f.db, "generated_root": f.generated, "profiles": ["unknown-prof"], "first_run_notice_acknowledged": true, "consented_profiles": ["core"]}).to_string(),
    );
    assert!(!f.invoke(&["evidence-preview"]).status.success());
    assert_eq!(fs::read(&f.db).unwrap(), db_bytes);

    // 3. Repository relationships disabled vs enabled under Core+Developer.
    f.config(Some(&["core", "developer"]), false, false);
    f.scan(B);
    let no_rel_preview = f.cli(&["evidence-preview"]);
    assert!(
        !no_rel_preview["states"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["state_type"] == "developer-project-relationships"),
        "repository_relationships=false must not collect relationship extensions"
    );
    f.config(Some(&["core", "developer"]), true, false);
    f.scan(F);
    let rel_preview = f.cli(&["evidence-preview"]);
    assert!(rel_preview["states"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["state_type"] == "developer-project-relationships"));
    let total_v1_rows: i64 = Connection::open(&f.db)
        .unwrap()
        .query_row("SELECT count(*) FROM observed_states", [], |r| r.get(0))
        .unwrap();
    assert!(total_v1_rows > 0);

    // 4. Policy revocation: ["core", "developer"] -> ["core"] -> []
    f.config(Some(&["core"]), true, false);
    f.scan(D);
    let core_map = f.cli(&["computer-map"]);
    assert!(core_map["domains"].get("development").is_none());
    assert!(f.cli(&["evidence-preview"])["states"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["profile"] == "core"));
    assert!(!f
        .invoke(&["project-diagnose", "--project", "demo"])
        .status
        .success());
    let snap_v2: Value =
        serde_json::from_slice(&fs::read(f.root.join("state/export/current-v2.json")).unwrap())
            .unwrap();
    assert_eq!(snap_v2["profiles"], json!(["core"]));
    let hist_dev_hidden = f.cli(&["history", "--summary"]);
    assert_eq!(
        hist_dev_hidden["categories"]
            .get("project")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        0
    );

    // Explicit empty [] disables all collection and hides ordinary surfaces.
    f.config(Some(&[]), true, false);
    let empty_scan = f.scan(E);
    assert_eq!(empty_scan["adapters"]["core-v2"]["status"], "disabled");
    let empty_preview = f.cli(&["evidence-preview"]);
    assert!(empty_preview["states"].as_array().unwrap().is_empty());
    assert!(empty_preview["coverage"].as_array().unwrap().is_empty());
    let empty_map = f.cli(&["computer-map"]);
    assert!(empty_map["domains"].as_object().unwrap().is_empty());
    assert_eq!(
        Connection::open(&f.db)
            .unwrap()
            .query_row::<i64, _, _>("SELECT count(*) FROM observed_states", [], |r| r.get(0))
            .unwrap(),
        total_v1_rows,
        "revocation must retain canonical SQLite rows"
    );

    // 5. Explicit historical access gated by historical_access_enabled.
    assert!(!f
        .invoke(&[
            "historical-inspect",
            "--scope",
            "developer",
            "--surface",
            "summary"
        ])
        .status
        .success());
    f.config(Some(&[]), true, true);
    let before_hist_bytes = fs::read(&f.db).unwrap();
    let hist = f.cli(&[
        "historical-inspect",
        "--scope",
        "developer",
        "--surface",
        "summary",
    ]);
    assert_eq!(hist["access_mode"], "explicit_historical");
    assert_eq!(hist["retained_historical_evidence"], true);
    assert_eq!(fs::read(&f.db).unwrap(), before_hist_bytes);
}
#[test]
fn d07_hidden_malformed_and_misattributed_noninterference_all_surfaces() {
    use statememory::storage::{record_event, NewEvent};
    use statememory::v2_storage::{record_v2_event, NewV2Event};
    let clean = Fixture::new();
    clean.scan(A);
    clean.config(Some(&["developer"]), true, false);
    let noisy = Fixture::new();
    // Copy clean's seeded DB before injecting hidden rows so both fixtures share identical checkpoint provenance.
    fs::create_dir_all(noisy.db.parent().unwrap()).unwrap();
    fs::copy(&clean.db, &noisy.db).unwrap();
    noisy.config(Some(&["developer"]), true, false);
    let clean_cp = clean.checkpoint(K);
    let noisy_cp = noisy.checkpoint(K);
    assert_eq!(clean_cp["evidence_hash"], noisy_cp["evidence_hash"]);
    let clean_id = clean_cp["checkpoint_id"].as_str().unwrap();
    let noisy_id = noisy_cp["checkpoint_id"].as_str().unwrap();

    // Inject hidden malformed V1/V2 states, coverage, and interleaved hidden core/ai events only into noisy.
    let c = Connection::open(&noisy.db).unwrap();
    c.execute("INSERT INTO observed_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('private-hidden','PRIVATE_HIDDEN_CANARY',?,'{','h1','ai','resolved')",[A]).unwrap();
    c.execute("INSERT INTO observed_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('project','PRIVATE_HIDDEN_CANARY',?,'{','h2','core','resolved')",[A]).unwrap();
    c.execute("INSERT INTO collector_coverage(collector_id,delivery_mode,coverage_status,last_success_at,reason_code,attribution_profile,attribution_status) VALUES('core-hidden','invalid','invalid',?,'PRIVATE_HIDDEN_CANARY','core','resolved')",[A]).unwrap();
    c.execute("INSERT INTO v2_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('ai-models','PRIVATE_HIDDEN_CANARY',?,'{','h3','ai','resolved')",[A]).unwrap();
    c.execute("INSERT INTO v2_collector_coverage(collector_id,coverage_status,observed_at,reason_code,attribution_profile,attribution_status) VALUES('ai-hidden','unavailable',?,X'FF','ai','resolved')",[A]).unwrap();
    drop(c);

    for (ts, subj) in [
        (B, "PRIVATE_HIDDEN_CANARY"),
        ("2026-12-04T00:00:00.100000002Z", "PRIVATE_HIDDEN_CANARY_2"),
    ] {
        record_event(
            &noisy.db,
            NewEvent {
                occurred_at: ts,
                recorded_at: ts,
                event_type: "software_upgraded",
                category: "software",
                subject: subj,
                source: "apt",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"name": subj})),
                details: None,
                event_key: None,
            },
        )
        .unwrap();
        record_v2_event(
            &noisy.db,
            NewV2Event {
                occurred_at: ts,
                recorded_at: ts,
                event_type: "core_state_changed",
                category: "system",
                subject: subj,
                source: "statememory-v2-core",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"k": "v"})),
                details: None,
            },
        )
        .unwrap();
    }
    for fix in [&clean, &noisy] {
        record_v2_event(
            &fix.db,
            NewV2Event {
                occurred_at: "2026-12-04T00:00:00.100000003Z",
                recorded_at: "2026-12-04T00:00:00.100000003Z",
                event_type: "developer_state_changed",
                category: "project",
                subject: "developer-project:demo",
                source: "statememory-v2-developer",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"step": "visible"})),
                details: None,
            },
        )
        .unwrap();
        fix.cli(&[
            "project-outcome",
            "--project",
            "demo",
            "--kind",
            "tests",
            "--status",
            "failed",
            "--source",
            "t",
            "--observed-at",
            D,
        ]);
    }
    let clean_diag = clean.diagnose(clean_id);
    let noisy_diag = noisy.diagnose(noisy_id);
    assert_eq!(
        clean_diag["diagnostic"]["candidate_changes"],
        noisy_diag["diagnostic"]["candidate_changes"]
    );
    assert_eq!(
        clean_diag["diagnostic"]["first_observed_failure_or_degradation"]["event_id"],
        noisy_diag["diagnostic"]["first_observed_failure_or_degradation"]["event_id"],
        "hidden events shifted visible scoped ordinal"
    );
    for surface in [
        noisy.cli(&["computer-map"]),
        noisy.cli(&["evidence-preview"]),
        noisy.cli(&["inventory"]),
        noisy.cli(&["status"]),
        noisy_diag,
    ] {
        assert!(!surface.to_string().contains("PRIVATE_HIDDEN_CANARY"));
    }
}
#[test]
fn d07_generated_views_computer_map_reconstruction_and_revocation() {
    let f = Fixture::new();
    f.scan(A);
    let map = f.cli(&["computer-map"]);
    let hw_json: Value =
        serde_json::from_slice(&fs::read(f.generated.join("Systems/hardware.json")).unwrap())
            .unwrap();
    let hw_md = fs::read_to_string(f.generated.join("Systems/Hardware.md")).unwrap();
    let demo_md = fs::read_to_string(f.generated.join("Projects/Details/demo.md")).unwrap();
    let dash_md = fs::read_to_string(f.generated.join("Projects/Dashboard.md")).unwrap();
    let hw_state = hw_json["states"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["state_type"] == "core-hardware")
        .unwrap();
    assert_eq!(hw_state["state"]["memory_total_kib"], 1024);
    assert!(hw_md.contains("1024"));
    assert!(demo_md.contains("demo"));
    assert!(dash_md.contains("demo"));
    assert!(f.generated.join("Computer Map.canvas").is_file());
    assert!(f.generated.join("Views/StateMemory.base").is_file());
    assert!(f.generated.join(".statememory-manifest.json").is_file());
    assert!(!map.to_string().contains("PRIVATE_CONFIG_CANARY"));
    assert!(!hw_md.contains("PRIVATE_CONFIG_CANARY"));
    assert!(!demo_md.contains("PRIVATE_CONFIG_CANARY"));

    // Create human-authored note outside Generated/, unmanifested note inside Generated/, and human-edited generated file.
    put(
        f.root.join("Notes/human.md"),
        "# Owner Human Note\nKeep untouched.\n",
    );
    put(
        f.generated.join("Projects/Details/HumanNote.md"),
        "# Unmanaged Note\nDo not delete.\n",
    );
    let other_md_path = f.generated.join("Projects/Details/other.md");
    let modified_other = format!(
        "{}\n\n## Human Annotation\nPreserved edit.\n",
        fs::read_to_string(&other_md_path).unwrap()
    );
    put(&other_md_path, &modified_other);

    // Purge managed artifacts and rebuild from SQLite via reconcile.
    f.cli(&["purge", "--confirm-purge", "statememory"]);
    assert!(!f.generated.join("Projects/Details/demo.md").exists());
    assert!(f.root.join("Notes/human.md").is_file());
    assert!(f.generated.join("Projects/Details/HumanNote.md").is_file());
    assert_eq!(fs::read_to_string(&other_md_path).unwrap(), modified_other);

    let recon_at = "2026-12-04T00:00:00.200000000Z";
    f.scan(recon_at);
    assert_eq!(
        fs::read_to_string(f.generated.join("Projects/Details/demo.md")).unwrap(),
        demo_md.replace(A, recon_at)
    );
    assert_eq!(fs::read_to_string(&other_md_path).unwrap(), modified_other);
    assert_eq!(
        fs::read_to_string(f.generated.join("Projects/Details/HumanNote.md")).unwrap(),
        "# Unmanaged Note\nDo not delete.\n"
    );

    // Revoke Developer profile and reconcile: unmodified Developer views prune, human-edited file preserved with conflict.
    f.config(Some(&["core"]), true, false);
    let revoked_scan = f.scan(F);
    assert!(!f.generated.join("Projects/Details/demo.md").exists());
    assert!(!f.generated.join("Projects/Dashboard.md").exists());
    assert!(!f
        .generated
        .join("Systems/Runtime Relationships.md")
        .exists());
    assert_eq!(fs::read_to_string(&other_md_path).unwrap(), modified_other);
    assert!(f.root.join("Notes/human.md").is_file());
    assert!(f.generated.join("Projects/Details/HumanNote.md").is_file());
    assert!(revoked_scan["privacy_conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["kind"] == "disabled_profile_preserved_in_human_file"));
}
#[test]
fn d07_standalone_cli_suite_offline_without_external_consumers() {
    let f = Fixture::new();
    // Every CLI call runs under env_clear + deny_network() seccomp (no AI, BEAR, Obsidian, cloud, or network).
    assert_eq!(
        f.cli(&[
            "vault-init",
            "--vault",
            f.root.to_str().unwrap(),
            "--no-obsidian"
        ])["status"],
        "success"
    );
    assert_eq!(f.scan(A)["overall_status"], "healthy");
    let cp = f.checkpoint(K);
    let id = cp["checkpoint_id"].as_str().unwrap();
    f.change();
    assert_eq!(f.scan(B)["overall_status"], "healthy");
    assert_eq!(
        f.cli(&[
            "project-outcome",
            "--project",
            "demo",
            "--kind",
            "build",
            "--status",
            "failed",
            "--source",
            "standalone-build",
            "--observed-at",
            F,
        ])["outcome"]["status"],
        "failed"
    );
    assert_eq!(f.diagnose(id)["diagnostic"]["causation"], "not-inferred");
    assert_eq!(
        f.cli(&["project-incidents", "--project", "demo"])["causation"],
        "not-inferred"
    );
    assert_eq!(f.cli(&["computer-map"])["authority"], "observation-only");
    assert_eq!(
        f.cli(&["evidence-preview"])["protocol"],
        "logiclab-statememory-evidence"
    );
    assert_eq!(f.cli(&["inventory"])["authority"], "observation-only");
    assert_eq!(f.cli(&["status"])["authority"], "observation-only");
    assert!(f.cli(&["history", "--summary"])["total"].as_u64().unwrap() > 0);
    assert!(
        f.cli(&["v2-history", "--summary"])["total"]
            .as_u64()
            .unwrap()
            > 0
    );
    let vv = f.cli(&["vault-verify"]);
    assert!(vv["total_files"].as_u64().unwrap() > 0);
    assert!(vv["permission_issues"].as_array().unwrap().is_empty());
    assert!(vv["markdown_files"].as_u64().unwrap() > 0);
    // With AI profile disabled, Start Here.md still contains an optional AI OS Evidence link;
    // verify no unexpected broken links or permission issues occur in standalone core+developer mode.
    assert!(vv["broken_wikilinks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|b| b["target"] == "Generated/Systems/AI OS Evidence"));
    f.config(Some(&["core", "developer"]), true, true);
    assert_eq!(
        f.cli(&[
            "historical-inspect",
            "--scope",
            "developer",
            "--surface",
            "summary"
        ])["access_mode"],
        "explicit_historical"
    );
    assert!(!f.root.join("project-executed").exists());
}
