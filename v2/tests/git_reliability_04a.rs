//! F05: actual collector with individually failed bounded subprocesses.
#![cfg(target_os = "linux")]
use serde_json::Value;
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};
use tempfile::tempdir;

fn setup(root: &Path) {
    assert!(Command::new("/usr/bin/git")
        .args(["init", "--quiet", "--initial-branch=main"])
        .arg(root)
        .status()
        .unwrap()
        .success());
    fs::write(root.join("file"), "first").unwrap();
    for args in [
        vec!["add", "file"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            "fixture",
        ],
        vec![
            "config",
            "remote.origin.url",
            "https://example.invalid/fixture.git",
        ],
    ] {
        assert!(Command::new("/usr/bin/git")
            .arg("-C")
            .arg(root)
            .args(args)
            .status()
            .unwrap()
            .success());
    }
}
fn observe(mode: &str) -> Value {
    let tmp = tempdir().unwrap();
    let repo = tmp.path().join("repo");
    setup(&repo);
    let git = |args: &[&str]| {
        assert!(Command::new("/usr/bin/git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .status()
            .unwrap()
            .success());
    };
    match mode {
        "dirty" => {
            fs::write(repo.join("file"), "changed").unwrap();
        }
        "staged_unstaged" => {
            fs::write(repo.join("file"), "staged").unwrap();
            git(&["add", "file"]);
            fs::write(repo.join("file"), "unstaged").unwrap();
        }
        "detached" => {
            git(&["checkout", "--quiet", "--detach"]);
        }
        "no_remote" => {
            git(&["config", "--unset", "remote.origin.url"]);
        }
        "unborn" => {
            fs::remove_dir_all(repo.join(".git")).unwrap();
            git(&["init", "--quiet", "--initial-branch=main"]);
        }
        "metadata_unavailable" => {
            fs::remove_file(repo.join(".git/config")).unwrap();
            std::os::unix::fs::symlink("/dev/null", repo.join(".git/config")).unwrap();
        }
        _ => {}
    }
    let bin = tmp.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let script = r#"#!/bin/sh
case "$*" in
 *--is-inside-work-tree*) probe=detection;;
 *symbolic-ref*) probe=branch;;
 *rev-parse*HEAD*) probe=head;;
 *--format=%cI*) probe=commit_time;;
 *remote*get-url*|*config*remote.origin.url*) probe=remote;;
 *status*--porcelain*) probe=status;;
 *) probe=other;;
esac
if [ "$probe" = "$SM04A_MODE" ]; then printf 'sm04a-private-error-canary' >&2; exit 42; fi
if [ "$probe" = status ]; then
 case "$SM04A_MODE" in
 malformed) printf 'sm04a-private-error-canary'; exit 0;;
 timeout) /bin/sleep 6; exit 0;;
 output_limit) /usr/bin/head -c 70000 /dev/zero; exit 0;;
 esac
fi
exec /usr/bin/git "$@"
"#;
    fs::write(bin.join("git"), script).unwrap();
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o700)).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "isolated_collector_worker", "--test-threads=1"])
        .env("SM04A_CHILD", &repo)
        .env("SM04A_MODE", mode)
        .env("SM04A_OUTPUT", tmp.path().join("output.json"))
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", tmp.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(output.status.success(), "isolated collector child failed");
    serde_json::from_slice(&fs::read(tmp.path().join("output.json")).unwrap()).unwrap()
}
#[test]
fn isolated_collector_worker() {
    if let Some(repo) = std::env::var_os("SM04A_CHILD") {
        let mut state = statememory::collectors::project::git_state_authorized(
            Path::new(&repo),
            &[Path::new(&repo)],
        );
        let scan =
            statememory::collectors::project::collect_projects(Path::new(&repo).parent().unwrap());
        state["collection_complete"] = serde_json::json!(scan.complete);
        state["collection_status"] = serde_json::json!(scan.status);
        fs::write(std::env::var_os("SM04A_OUTPUT").unwrap(), state.to_string()).unwrap();
    }
}
#[test]
fn f05_head_failure_is_not_healthy_or_unborn() {
    let state = observe("head");
    assert_ne!(state["probe_status"], "healthy");
    assert!(state["head"].is_null());
    assert_eq!(state["probe_results"]["head"], "failed");
}
#[test]
fn f05_branch_failure_is_not_detached() {
    let state = observe("branch");
    assert_ne!(state["probe_status"], "healthy");
    assert!(state["detached"].is_null());
}
#[test]
fn f05_remote_failure_is_not_verified_absence() {
    let state = observe("remote");
    assert_ne!(state["probe_status"], "healthy");
    assert_eq!(state["probe_results"]["remote"], "failed");
}
#[test]
fn f05_commit_time_failure_is_not_healthy() {
    assert_ne!(observe("commit_time")["probe_status"], "healthy");
}
#[test]
fn f05_status_failures_are_classified_and_private() {
    for (mode, expected) in [
        ("status", "failed"),
        ("malformed", "malformed_output"),
        ("timeout", "timeout"),
        ("output_limit", "output_limit"),
    ] {
        let state = observe(mode);
        assert_ne!(state["probe_status"], "healthy");
        assert!(state["dirty"].is_null());
        assert_eq!(state["probe_results"]["status"], expected, "{mode}");
        assert!(!state.to_string().contains("sm04a-private-error-canary"));
    }
}
#[test]
fn f05_clean_complete_positive_control() {
    let state = observe("ok");
    assert_eq!(state["probe_status"], "healthy");
    assert_eq!(state["dirty"], false);
}

#[test]
fn f05_valid_dirty_staged_detached_unborn_and_no_remote() {
    for mode in [
        "dirty",
        "staged_unstaged",
        "detached",
        "unborn",
        "no_remote",
    ] {
        let state = observe(mode);
        assert_eq!(state["probe_status"], "healthy", "{mode}: {state}");
        assert_eq!(state["collection_complete"], true, "{mode}");
        match mode {
            "dirty" | "staged_unstaged" => assert_eq!(state["dirty"], true),
            "detached" => {
                assert_eq!(state["detached"], true);
                assert!(state["branch"].is_null());
            }
            "unborn" => {
                assert!(state["head"].is_null());
                assert_eq!(state["branch"], "main");
                assert_eq!(state["probe_results"]["head"], "unborn");
            }
            "no_remote" => {
                assert!(state["remote"].is_null());
                assert_eq!(state["probe_results"]["remote"], "not_configured");
            }
            _ => unreachable!(),
        }
    }
}
#[test]
fn f05_failed_metadata_and_subprobes_degrade_project_coverage() {
    for mode in [
        "metadata_unavailable",
        "head",
        "branch",
        "remote",
        "commit_time",
        "status",
    ] {
        let state = observe(mode);
        assert_eq!(state["collection_complete"], false, "{mode}");
        assert_eq!(state["collection_status"], "git-probe-incomplete");
        assert_ne!(state["probe_status"], "healthy");
    }
}
#[test]
fn f05_incomplete_directory_metadata_is_not_authoritative_discovery() {
    let root = tempdir().unwrap();
    std::os::unix::fs::symlink("missing-target", root.path().join("unreadable-entry")).unwrap();
    let result = statememory::collectors::project::collect_projects(root.path());
    assert!(!result.complete);
    assert_eq!(result.status.as_deref(), Some("partial-read-error"));
}
