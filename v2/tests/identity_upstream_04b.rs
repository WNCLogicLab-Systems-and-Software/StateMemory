//! Synthetic local Git relationships; never observes a workstation project.
#![cfg(target_os = "linux")]
use serde_json::Value;
use statememory::collectors::project::{
    collect_projects, git_state_authorized, merge_last_known_good_git,
};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;
fn git(p: &Path, args: &[&str]) -> String {
    let o = Command::new("/usr/bin/git")
        .arg("-C")
        .arg(p)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(o.status.success(), "synthetic git setup failed: {args:?}");
    String::from_utf8(o.stdout).unwrap().trim().into()
}
fn setup(p: &Path) {
    fs::create_dir_all(p).unwrap();
    git(p, &["init", "--quiet", "--initial-branch=main"]);
    git(p, &["config", "user.name", "Fixture"]);
    git(p, &["config", "user.email", "fixture@example.invalid"]);
    commit(p, "initial");
}
fn commit(p: &Path, s: &str) {
    fs::write(p.join("file"), s).unwrap();
    git(p, &["add", "file"]);
    git(
        p,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            "private-commit-canary",
        ],
    );
}
fn state(p: &Path, root: &Path) -> Value {
    git_state_authorized(p, &[root])
}
fn rel(p: &Path, root: &Path) -> Value {
    state(p, root)["relationships"].clone()
}
fn track(p: &Path) {
    git(p,&["config","remote.origin.url","https://private-user:private-password@example.invalid/repo?private-query#private-fragment"]);
    git(
        p,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/origin/*",
        ],
    );
    git(p, &["config", "branch.main.remote", "origin"]);
    git(p, &["config", "branch.main.merge", "refs/heads/main"]);
    let h = git(p, &["rev-parse", "HEAD"]);
    git(p, &["update-ref", "refs/remotes/origin/main", &h]);
}
#[test]
fn b04_linked_worktrees_aliases_and_unicode_share_repository_not_worktree() {
    let t = tempdir().unwrap();
    let p = t.path().join("repo");
    setup(&p);
    let w = t.path().join("linked space λ");
    git(
        &p,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "linked",
            w.to_str().unwrap(),
        ],
    );
    let a = rel(&p, t.path());
    let b = rel(&w, t.path());
    assert_eq!(a["identity_status"], "verified");
    assert_eq!(a["repository_ref"], b["repository_ref"]);
    assert_ne!(a["worktree_ref"], b["worktree_ref"]);
    let alias = t.path().join("alias");
    std::os::unix::fs::symlink(&w, &alias).unwrap();
    assert_eq!(rel(&alias, t.path())["worktree_ref"], b["worktree_ref"]);
    let scan = collect_projects(t.path());
    let refs: Vec<_> = scan
        .projects
        .iter()
        .filter(|v| v["name"] == "alias" || v["name"] == "linked space λ")
        .map(|v| v["git"]["relationships"]["worktree_ref"].clone())
        .collect();
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0], refs[1]);
}
#[test]
fn b04_identity_survives_branch_commit_dirty_and_distinguishes_copies() {
    let t = tempdir().unwrap();
    let p = t.path().join("repo");
    setup(&p);
    let initial = rel(&p, t.path());
    assert!(initial["repository_ref"].as_str().is_some());
    git(&p, &["checkout", "--quiet", "-b", "other"]);
    commit(&p, "second");
    fs::write(p.join("file"), "dirty").unwrap();
    let after = rel(&p, t.path());
    assert_eq!(initial["repository_ref"], after["repository_ref"]);
    assert_eq!(initial["worktree_ref"], after["worktree_ref"]);
    let outer = tempdir().unwrap();
    let same = outer.path().join("repo");
    setup(&same);
    assert_ne!(
        initial["repository_ref"],
        rel(&same, outer.path())["repository_ref"]
    );
    let old = t.path().join("old");
    fs::rename(&p, &old).unwrap();
    setup(&p);
    assert_ne!(
        initial["repository_ref"],
        rel(&p, t.path())["repository_ref"]
    );
}
#[test]
fn b04_no_origin_no_upstream_and_missing_local_ref_are_distinct() {
    let t = tempdir().unwrap();
    let p = t.path().join("repo");
    setup(&p);
    assert_eq!(rel(&p, t.path())["upstream"]["status"], "not_configured");
    track(&p);
    git(&p, &["update-ref", "-d", "refs/remotes/origin/main"]);
    let r = rel(&p, t.path());
    assert_eq!(r["upstream"]["status"], "missing_local_ref");
    assert!(r["upstream"]["ahead"].is_null());
    assert!(r["upstream"]["behind"].is_null());
}
#[test]
fn b04_local_ahead_behind_and_diverged_counts() {
    let t = tempdir().unwrap();
    let p = t.path().join("repo");
    setup(&p);
    track(&p);
    let initial = git(&p, &["rev-parse", "HEAD"]);
    commit(&p, "ahead");
    let h = git(&p, &["rev-parse", "HEAD"]);
    let r = rel(&p, t.path());
    assert_eq!(r["upstream"]["ahead"], 1);
    assert_eq!(r["upstream"]["behind"], 0);
    assert_eq!(r["upstream"]["comparison_basis"], "local_refs");
    git(&p, &["update-ref", "refs/remotes/origin/main", &h]);
    git(&p, &["reset", "--hard", &initial]);
    let r = rel(&p, t.path());
    assert_eq!(r["upstream"]["ahead"], 0);
    assert_eq!(r["upstream"]["behind"], 1);
    commit(&p, "diverged");
    let r = rel(&p, t.path());
    assert_eq!(r["upstream"]["ahead"], 1);
    assert_eq!(r["upstream"]["behind"], 1);
    assert_eq!(r["upstream"]["diverged"], true);
    let text = r.to_string();
    for c in [
        "private-password",
        "private-user",
        "private-query",
        "private-fragment",
        "private-commit-canary",
        "fixture@example.invalid",
    ] {
        assert!(!text.contains(c));
    }
}
#[test]
fn b04_detached_unborn_and_shallow_are_explicit() {
    let t = tempdir().unwrap();
    let p = t.path().join("repo");
    setup(&p);
    track(&p);
    let h = git(&p, &["rev-parse", "HEAD"]);
    fs::write(p.join(".git/shallow"), format!("{h}\n")).unwrap();
    let r = rel(&p, t.path());
    assert_eq!(r["upstream"]["shallow"], true);
    assert!(r["upstream"]["ahead"].is_null());
    assert_eq!(r["upstream"]["comparison_status"], "shallow");
    git(&p, &["checkout", "--quiet", "--detach"]);
    assert_eq!(rel(&p, t.path())["upstream"]["status"], "detached");
    let u = t.path().join("unborn");
    fs::create_dir(&u).unwrap();
    git(&u, &["init", "--quiet", "--initial-branch=main"]);
    assert_eq!(rel(&u, t.path())["upstream"]["status"], "unborn");
}
#[test]
fn b04_external_metadata_and_aliases_remain_unavailable() {
    let t = tempdir().unwrap();
    let external = tempdir().unwrap();
    let p = t.path().join("repo");
    fs::create_dir(&p).unwrap();
    fs::write(
        p.join(".git"),
        format!("gitdir: {}\n", external.path().display()),
    )
    .unwrap();
    let r = rel(&p, t.path());
    assert_ne!(r["identity_status"], "verified");
    assert!(r["repository_ref"].is_null());
    let alias = t.path().join("alias");
    std::os::unix::fs::symlink(external.path(), alias).unwrap();
    assert!(!collect_projects(t.path())
        .projects
        .iter()
        .any(|v| v["name"] == "alias"));
}
#[test]
fn b04_unrelated_repository_cannot_supply_retained_git_or_upstream() {
    let t = tempdir().unwrap();
    let p = t.path().join("one");
    let q = t.path().join("two");
    setup(&p);
    setup(&q);
    track(&p);
    let previous = serde_json::json!({"git":state(&p,t.path())});
    let mut now = serde_json::json!({"git":state(&q,t.path())});
    now["git"]["probe_status"] = "partial_status_failed".into();
    now["git"]["probe_results"]["status"] = "failed".into();
    now["git"]["dirty"] = Value::Null;
    merge_last_known_good_git(&mut now, &previous);
    assert!(now["git"]["dirty"].is_null());
    assert_ne!(now["git"]["last_known_good_preserved"], true);
}
#[test]
fn b04_legacy_records_remain_readable_without_invented_relationships() {
    let old =
        serde_json::json!({"name":"legacy","git":{"is_repo":true,"branch":"main","dirty":false}});
    let mut current = old.clone();
    merge_last_known_good_git(&mut current, &old);
    assert!(current["git"]["relationships"].is_null());
}

#[test]
fn b04_snapshot_extensions_preserve_six_field_python_compatibility_and_hidden_scope() {
    use statememory::{
        profile::Profile,
        snapshot::build_current_snapshot_with_profiles,
        storage::{initialize_database, put_observed_state},
    };
    let t = tempdir().unwrap();
    let p = t.path().join("repo");
    setup(&p);
    track(&p);
    let db = t.path().join("state.db");
    initialize_database(&db).unwrap();
    let project = serde_json::json!({"name":"repo","path":p,"types":[],"git":state(&p,t.path())});
    put_observed_state(&db, "project", "repo", "2026-01-01T00:00:00Z", &project).unwrap();
    let snapshot = build_current_snapshot_with_profiles(
        &db,
        "2026-01-02T00:00:00Z",
        Some(&[Profile::Developer]),
    )
    .unwrap();
    assert_eq!(
        snapshot["project_relationships"][0]["relationships"]["repository_ref"],
        project["git"]["relationships"]["repository_ref"]
    );
    assert_eq!(
        snapshot["states"]["git"][0]["state"]
            .as_object()
            .unwrap()
            .len(),
        6
    );
    let hidden =
        build_current_snapshot_with_profiles(&db, "2026-01-02T00:00:00Z", Some(&[Profile::Core]))
            .unwrap();
    assert!(hidden.get("project_relationships").is_none());
    let file = t.path().join("snapshot.json");
    fs::write(&file, snapshot.to_string()).unwrap();
    let o=Command::new("python3").args(["-c","import json,sys;from statememory.protocol import validate_snapshot;validate_snapshot(json.load(open(sys.argv[1])))"]).arg(file).env("PYTHONPATH",Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("src")).output().unwrap();
    assert!(
        o.status.success(),
        "frozen Python validator rejected additive snapshot extension"
    );
}
#[test]
fn b04_projection_excludes_arbitrary_relationship_payloads() {
    let t = tempdir().unwrap();
    let p = t.path().join("repo");
    setup(&p);
    let mut r = rel(&p, t.path());
    r["private_field"] = "private-relation-canary".into();
    r["upstream"]["probe_status"] = "private-relation-canary".into();
    let projected = statememory::command_failure_projection::project_value(
        serde_json::json!({"git":{"relationships":r}}),
    );
    assert!(!projected.to_string().contains("private-relation-canary"));
}

#[test]
fn b04_probe_failure_timeout_and_output_limit_preserve_successful_status() {
    use std::os::unix::fs::PermissionsExt;
    if let Some(path) = std::env::var_os("SM04B_CHILD") {
        let root = Path::new(&path);
        let s = state(&root.join("repo"), root);
        let expected = std::env::var("SM04B_FAILURE").unwrap();
        assert_eq!(s["dirty"], false);
        assert_eq!(s["is_repo"], true);
        assert_ne!(s["probe_status"], "healthy");
        assert_eq!(s["relationships"]["upstream"]["probe_status"], expected);
        assert!(s["relationships"]["upstream"]["ahead"].is_null());
        if std::env::var("SM04B_PROBE").unwrap() == "shallow" {
            assert_eq!(s["relationships"]["upstream"]["status"], "configured");
            assert!(s["relationships"]["upstream"]["target_ref"].is_string());
        }
        assert!(!s.to_string().contains("private-subprobe-canary"));
        return;
    }
    let t = tempdir().unwrap();
    let p = t.path().join("repo");
    setup(&p);
    track(&p);
    let bin = t.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let wrapper = r#"#!/bin/sh
case "$*" in
 *--is-shallow-repository*) probe=shallow;;
 *config*branch.main.merge*) probe=merge;;
 *config*branch.main.remote*) probe=remote;;
 *for-each-ref*) probe=tracking;;
 *rev-parse*refs/remotes/origin/main*) probe=target;;
 *rev-list*) probe=comparison;;
 *) probe=other;;
esac
if [ "$probe" = "$SM04B_PROBE" ]; then
 case "$SM04B_FAILURE" in
 failed) printf private-subprobe-canary >&2; exit 42;;
 timeout) exec /bin/sleep 6;;
 output_limit) exec /usr/bin/head -c 70000 /dev/zero;;
 malformed_output) printf private-subprobe-canary; exit 0;;
 esac
fi
exec /usr/bin/git "$@"
"#;
    fs::write(bin.join("git"), wrapper).unwrap();
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o700)).unwrap();
    for probe in [
        "shallow",
        "merge",
        "remote",
        "tracking",
        "target",
        "comparison",
    ] {
        let failures = if probe == "comparison" {
            vec!["failed", "timeout", "output_limit", "malformed_output"]
        } else {
            vec!["failed", "timeout", "output_limit"]
        };
        for failure in failures {
            let o = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "b04_probe_failure_timeout_and_output_limit_preserve_successful_status",
                    "--test-threads=1",
                ])
                .env("SM04B_CHILD", t.path())
                .env("SM04B_PROBE", probe)
                .env("SM04B_FAILURE", failure)
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "{probe}: {failure}: {}",
                String::from_utf8_lossy(&o.stdout)
            );
        }
    }
}

#[test]
fn b04_directory_commondir_uses_approved_common_and_rejects_external() {
    let t = tempdir().unwrap();
    let p = t.path().join("repo");
    setup(&p);
    let q = t.path().join("other");
    fs::create_dir_all(q.join(".git")).unwrap();
    fs::write(q.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(q.join(".git/commondir"), "../../repo/.git\n").unwrap();
    let a = rel(&p, t.path());
    let b = rel(&q, t.path());
    assert_eq!(b["identity_status"], "verified");
    assert_eq!(a["repository_ref"], b["repository_ref"]);
    assert_ne!(a["worktree_ref"], b["worktree_ref"]);
    let external = tempdir().unwrap();
    fs::write(
        q.join(".git/commondir"),
        format!("{}\n", external.path().display()),
    )
    .unwrap();
    let b = rel(&q, t.path());
    assert_eq!(b["identity_status"], "unavailable");
    assert!(b["repository_ref"].is_null());
}

#[test]
fn b04_enabled_interfaces_preserve_private_canaries_and_checkpoint_identity() {
    use statememory::{
        checkpoints::{
            get_project_checkpoint, record_project_checkpoint, CheckpointSuccessSource,
            ProjectCheckpointRequest,
        },
        profile::Profile,
        storage::{initialize_database, put_observed_state},
        v2_storage::initialize_v2_extension,
    };
    let t = tempdir().unwrap();
    let projects = t.path().join("Projects");
    let p = projects.join("repo");
    setup(&p);
    track(&p);
    let db = t.path().join("state.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    let cfg = t.path().join("config.json");
    let config = serde_json::json!({"profiles":["developer"],"consented_profiles":["developer"],"first_run_notice_acknowledged":true,"database_path":db,"projects_root":projects,"generated_root":t.path().join("Generated"),"project_metadata_path":t.path().join("projects.json"),"provenance":{"repository_relationships":true,"runtime_managers":{"nvm":{"enabled":false},"uv":{"enabled":false},"rustup":{"enabled":false}},"project_environments":{"enabled":false},"project_descriptors":false}});
    fs::write(&cfg, config.to_string()).unwrap();
    let legacy = serde_json::json!({"name":"repo","path":p,"types":[],"git":{"is_repo":false,"dirty":false,"probe_status":"not_a_repo"}});
    put_observed_state(&db, "project", "repo", "2026-01-01T00:00:00Z", &legacy).unwrap();
    let cp = record_project_checkpoint(
        &db,
        ProjectCheckpointRequest {
            project_id: "repo",
            observed_at: "2026-01-01T00:00:00Z",
            success_source: CheckpointSuccessSource::TestsPassed,
        },
    )
    .unwrap();
    let loaded =
        statememory::config::load_observer_config(Some(&cfg), None, None, None, None).unwrap();
    assert!(loaded.provenance.repository_relationships);
    let mut modified = loaded.clone();
    modified.provenance.repository_relationships = false;
    assert_ne!(
        loaded.compute_policy_revision(None),
        modified.compute_policy_revision(None)
    );
    statememory::targeted_observation::run_targeted_observation(
        &db,
        "projects",
        &loaded,
        "2026-01-02T00:00:00Z",
    )
    .unwrap();
    let project = statememory::storage::get_observed_state(&db, "project", "repo")
        .unwrap()
        .unwrap();
    let reference = project["git"]["relationships"]["repository_ref"]
        .as_str()
        .unwrap();
    for command in [
        "developer-preview",
        "inventory",
        "evidence-preview",
        "computer-map",
        "project-diagnose",
    ] {
        let mut args = vec![
            command.to_owned(),
            "--config".into(),
            cfg.to_string_lossy().into_owned(),
        ];
        if command == "project-diagnose" {
            args.extend(["--project".into(), "repo".into()]);
        }
        let v = statememory::cli::execute(&args).unwrap().value;
        let text = v.to_string();
        assert!(text.contains(reference), "{command}: relationship missing");
        for c in [
            "private-password",
            "private-user",
            "private-query",
            "private-fragment",
            "private-commit-canary",
            "fixture@example.invalid",
        ] {
            assert!(!text.contains(c), "{command}");
        }
        if command == "evidence-preview" {
            statememory::evidence_protocol::validate_evidence_preview(&v, &[Profile::Developer])
                .unwrap();
        }
    }
    assert_eq!(
        get_project_checkpoint(&db, &cp.checkpoint_id)
            .unwrap()
            .unwrap(),
        cp
    );
    let generated = t.path().join("views");
    let files = statememory::project_views::render_project_base_views(
        &generated,
        "2026-01-02T00:00:00Z",
        std::slice::from_ref(&project),
        &[],
        &[],
        &[],
    )
    .unwrap();
    let text = files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .map(|p| fs::read_to_string(p).unwrap())
        .collect::<String>();
    assert!(text.contains(reference));
    assert!(text.contains("remote-server state is unknown"));
    assert!(!text.contains("private-password"));
    let mut bad = config.clone();
    bad["provenance"]["repository_relationships"] = "invalid".into();
    fs::write(&cfg, bad.to_string()).unwrap();
    assert!(statememory::config::load_observer_config(Some(&cfg), None, None, None, None).is_err());
}

#[test]
fn b04_relative_root_aliases_are_deduplicated_only_when_enabled() {
    if std::env::var_os("SM04B_RELATIVE").is_some() {
        let root = Path::new("Projects");
        let enabled = statememory::collectors::project::collect_projects_configured_guarded(
            root,
            true,
            || true,
        );
        assert_eq!(enabled.projects.len(), 2);
        assert_eq!(
            enabled.projects[0]["git"]["relationships"]["worktree_ref"],
            enabled.projects[1]["git"]["relationships"]["worktree_ref"]
        );
        assert_eq!(
            enabled.projects[0]["git"]["relationships"]["identity_status"],
            "verified"
        );
        let legacy = statememory::collectors::project::collect_projects_configured_guarded(
            root,
            false,
            || true,
        );
        assert_eq!(legacy.projects.len(), 1);
        return;
    }
    let t = tempdir().unwrap();
    let projects = t.path().join("Projects");
    setup(&projects.join("repo"));
    std::os::unix::fs::symlink("repo", projects.join("alias")).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "b04_relative_root_aliases_are_deduplicated_only_when_enabled",
            "--test-threads=1",
        ])
        .env("SM04B_RELATIVE", "1")
        .current_dir(t.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}
