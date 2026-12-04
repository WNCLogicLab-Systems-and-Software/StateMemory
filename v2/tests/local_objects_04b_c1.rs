//! Actual native collector controls. All helper commands are disposable local markers.
#![cfg(target_os = "linux")]
use serde_json::Value;
use statememory::collectors::project::{git_state_authorized, merge_last_known_good_git};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::{tempdir, TempDir};
fn git(p: &Path, args: &[&str]) -> String {
    let o = Command::new("/usr/bin/git")
        .arg("-C")
        .arg(p)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .output()
        .unwrap();
    assert!(o.status.success(), "synthetic setup failed {args:?}");
    String::from_utf8(o.stdout).unwrap().trim().into()
}
fn executable(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}
struct Fixture {
    root: TempDir,
    repo: PathBuf,
    marker: PathBuf,
    target: String,
    head: String,
}
impl Fixture {
    fn new() -> Self {
        let root = tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "--initial-branch=main"]);
        git(&repo, &["config", "user.name", "Fixture"]);
        git(&repo, &["config", "user.email", "fixture@example.invalid"]);
        fs::write(repo.join("file"), "base").unwrap();
        git(&repo, &["add", "file"]);
        git(
            &repo,
            &["-c", "commit.gpgsign=false", "commit", "-qm", "base"],
        );
        let head = git(&repo, &["rev-parse", "HEAD"]);
        // A separate child commit is the local tracking target; its loose object is later removed.
        fs::write(repo.join("file"), "upstream").unwrap();
        git(&repo, &["add", "file"]);
        git(
            &repo,
            &["-c", "commit.gpgsign=false", "commit", "-qm", "upstream"],
        );
        let target = git(&repo, &["rev-parse", "HEAD"]);
        git(&repo, &["reset", "--hard", &head]);
        git(&repo, &["update-ref", "refs/remotes/origin/main", &target]);
        let marker = root.path().join("helper-marker");
        let helper = root.path().join("marker-helper");
        executable(
            &helper,
            &format!(
                "#!/bin/sh\nprintf invoked >> '{}'\nexit 1\n",
                marker.display()
            ),
        );
        git(
            &repo,
            &[
                "config",
                "remote.origin.url",
                &format!("ext::{}", helper.display()),
            ],
        );
        git(
            &repo,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/*:refs/remotes/origin/*",
            ],
        );
        git(&repo, &["config", "remote.origin.promisor", "true"]);
        git(
            &repo,
            &["config", "remote.origin.partialclonefilter", "blob:none"],
        );
        git(&repo, &["config", "core.repositoryformatversion", "1"]);
        git(&repo, &["config", "extensions.partialclone", "origin"]);
        git(&repo, &["config", "protocol.allow", "always"]);
        git(&repo, &["config", "protocol.ext.allow", "always"]);
        git(&repo, &["config", "branch.main.remote", "origin"]);
        git(&repo, &["config", "branch.main.merge", "refs/heads/main"]);
        Self {
            root,
            repo,
            marker,
            target,
            head,
        }
    }
    fn remove_target(&self) {
        fs::remove_file(
            self.repo
                .join(".git/objects")
                .join(&self.target[..2])
                .join(&self.target[2..]),
        )
        .unwrap();
    }
    fn state(&self) -> Value {
        git_state_authorized(&self.repo, &[self.root.path()])
    }
    fn expression(&self) -> String {
        format!("{}...{}", self.head, self.target)
    }
    fn positive_control(&self) {
        let o = Command::new("/usr/bin/git")
            .arg("-C")
            .arg(&self.repo)
            .args([
                "rev-list",
                "--left-right",
                "--count",
                &self.expression(),
                "--",
            ])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_NO_LAZY_FETCH", "0")
            .env("GIT_ALLOW_PROTOCOL", "ext")
            .output()
            .unwrap();
        assert!(!o.status.success());
        assert!(self.marker.exists(), "positive control helper must execute");
        println!(
            "positive_control_helper_invoked=true; no transport implementation in marker helper"
        );
        fs::remove_file(&self.marker).unwrap();
    }
}
fn files(p: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, p: &Path, m: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for e in fs::read_dir(p).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                visit(root, &p, m)
            } else {
                m.insert(
                    p.strip_prefix(root).unwrap().to_owned(),
                    fs::read(p).unwrap(),
                );
            }
        }
    }
    let mut m = BTreeMap::new();
    visit(p, p, &mut m);
    m
}
#[test]
fn c1_actual_collector_never_invokes_promisor_helper_for_missing_tracking_object() {
    let f = Fixture::new();
    f.remove_target();
    f.positive_control();
    let before = files(&f.repo);
    let s = f.state();
    println!("collector_helper_invoked={}", f.marker.exists());
    assert!(
        !f.marker.exists(),
        "actual collector attempted lazy object retrieval"
    );
    assert_eq!(
        files(&f.repo),
        before,
        "collection must not mutate repository bytes"
    );
    let u = &s["relationships"]["upstream"];
    assert_eq!(s["relationships"]["identity_status"], "verified");
    assert_eq!(u["status"], "configured");
    assert_eq!(u["local_target"], f.target);
    assert_eq!(u["comparison_status"], "unavailable");
    assert!(u["ahead"].is_null() && u["behind"].is_null() && u["diverged"].is_null());
    assert_eq!(u["probe_status"], "failed");
}
#[test]
fn c1_local_promisor_objects_compare_and_failed_comparison_retains_stale_counts() {
    let f = Fixture::new();
    let old = f.state();
    let u = &old["relationships"]["upstream"];
    assert_eq!(u["comparison_status"], "verified");
    assert_eq!(u["ahead"], 0);
    assert_eq!(u["behind"], 1);
    f.remove_target();
    let s = f.state();
    assert!(!f.marker.exists());
    assert!(s["relationships"]["upstream"]["ahead"].is_null());
    let mut merged = serde_json::json!({"git":s});
    merge_last_known_good_git(&mut merged, &serde_json::json!({"git":old}));
    let u = &merged["git"]["relationships"]["upstream"];
    assert_eq!(u["retained"], true);
    assert_eq!(u["comparison_status"], "unavailable");
    assert_eq!(u["ahead"], 0);
    assert_eq!(u["behind"], 1);
    assert_eq!(u["probe_status"], "failed");
    assert_ne!(merged["git"]["probe_status"], "healthy");
}
#[test]
fn c1_shallow_missing_object_stays_shallow_without_helper() {
    let f = Fixture::new();
    f.remove_target();
    fs::write(f.repo.join(".git/shallow"), format!("{}\n", f.head)).unwrap();
    let before = files(&f.repo);
    let s = f.state();
    let u = &s["relationships"]["upstream"];
    assert!(!f.marker.exists());
    assert_eq!(u["shallow"], true);
    assert_eq!(u["comparison_status"], "shallow");
    assert!(u["ahead"].is_null() && u["behind"].is_null());
    assert_eq!(files(&f.repo), before);
}
#[test]
fn c1_transport_denial_holds_when_lazy_controls_are_unavailable() {
    if std::env::var_os("SM_C1_TRANSPORT_CHILD").is_some() {
        let f = Fixture::new();
        f.remove_target();
        f.positive_control();
        let before = files(&f.repo);
        let s = f.state();
        println!(
            "transport_only_collector_helper_invoked={}",
            f.marker.exists()
        );
        assert!(
            !f.marker.exists(),
            "transport denial must independently prevent helper dispatch"
        );
        assert!(s["relationships"]["upstream"]["ahead"].is_null());
        assert_eq!(
            s["relationships"]["upstream"]["comparison_status"],
            "unavailable"
        );
        assert_eq!(files(&f.repo), before);
        return;
    }
    let t = tempdir().unwrap();
    // Simulate a Git build ignoring both lazy switches; all other production options and real Git stay intact.
    executable(&t.path().join("git"),"#!/usr/bin/python3\nimport os,sys\na=[x for x in sys.argv[1:] if x != '--no-lazy-fetch']\ne=dict(os.environ); e.pop('GIT_NO_LAZY_FETCH',None)\nos.execve('/usr/bin/git',['git',*a],e)\n");
    let o = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "c1_transport_denial_holds_when_lazy_controls_are_unavailable",
            "--nocapture",
        ])
        .env("SM_C1_TRANSPORT_CHILD", "1")
        .env("GIT_ALLOW_PROTOCOL", "ext:file:git:ssh:https:http")
        .env("PATH", format!("{}:/usr/bin:/bin", t.path().display()))
        .output()
        .unwrap();
    print!("{}", String::from_utf8_lossy(&o.stdout));
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}
#[test]
fn c1_unsupported_git_fails_before_collector_command_dispatch() {
    if let Some(marker) = std::env::var_os("SM_C1_UNSUPPORTED_CHILD") {
        let f = Fixture::new();
        let s = f.state();
        assert!(
            !Path::new(&marker).exists(),
            "unsupported Git must not dispatch a command"
        );
        assert!(s["is_repo"].is_null());
        assert!(s["relationships"]["upstream"]["ahead"].is_null());
        println!("unsupported_option_command_dispatched=false");
        return;
    }
    let t = tempdir().unwrap();
    let marker = t.path().join("dispatch-marker");
    executable(&t.path().join("git"),"#!/usr/bin/python3\nimport os,sys\nif '--no-lazy-fetch' in sys.argv: sys.exit(129)\nopen(os.environ['SM_C1_UNSUPPORTED_CHILD'],'w').write('dispatched')\nos.execv('/usr/bin/git',['git',*sys.argv[1:]])\n");
    let o = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "c1_unsupported_git_fails_before_collector_command_dispatch",
            "--nocapture",
        ])
        .env("SM_C1_UNSUPPORTED_CHILD", marker)
        .env("PATH", format!("{}:/usr/bin:/bin", t.path().display()))
        .output()
        .unwrap();
    print!("{}", String::from_utf8_lossy(&o.stdout));
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}
