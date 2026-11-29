//! Disposable synthetic revocation at actual executable and resident boundaries.
use serde_json::{json, Value};
use statememory::authorization::CollectionAuthorizer;
use statememory::config::load_observer_config;
use statememory::generated_manifest::publish_manifest_file;
use statememory::snapshot::publish_current_snapshot_with_profiles;
use statememory::storage::{initialize_database, list_observed_states, put_observed_state};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};
use tempfile::tempdir;
const CANARY: &str = "SYNTHETIC_02D_REVOKED_CANARY";
const AT: &str = "2026-10-01T12:00:00Z";
fn config(root: &Path) -> Value {
    json!({"database_path":root.join("state/statememory.db"), "projects_root":root.join("Projects"),
        "generated_root":root.join("Generated"), "project_metadata_path":root.join("projects.json"),
        "profiles":["developer"], "first_run_notice_acknowledged":true, "consented_profiles":["developer"],
        "provenance":{"nvm_enabled":false,"uv_enabled":false,"rustup_enabled":false,
        "project_environments_enabled":false,"project_descriptors":false}})
}
fn executable(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
fn seed(root: &Path) {
    fs::create_dir_all(root.join("Projects")).unwrap();
    fs::write(root.join("config.json"), config(root).to_string()).unwrap();
    let cfg =
        load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
    initialize_database(&cfg.database_path).unwrap();
    put_observed_state(
        &cfg.database_path,
        "runtime",
        CANARY,
        AT,
        &json!({"name":CANARY,"version":"synthetic"}),
    )
    .unwrap();
    publish_current_snapshot_with_profiles(
        &cfg.database_path,
        &cfg.export_root().join("current-v1.json"),
        AT,
        Some(&cfg.profiles),
    )
    .unwrap();
    publish_manifest_file(
        &cfg.generated_root,
        Path::new("Projects/Details/synthetic.md"),
        CANARY.as_bytes(),
        "synthetic",
        "developer",
        AT,
    )
    .unwrap();
    fs::write(
        cfg.generated_root.join("human.md"),
        "human-authored sentinel",
    )
    .unwrap();
}
fn assert_scan_revocation(command: &str, dry: bool, mode: &str) {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    let mut disabled = config(root);
    disabled["profiles"] = json!([]);
    if mode == "material" {
        disabled["profiles"] = json!(["developer"]);
        disabled["provenance"]["project_descriptors"] = json!(true);
    }
    let mutation = match mode {
        "unreadable" => "/bin/rm -f config.json; /bin/mkdir config.json".to_owned(),
        "removed" => "/bin/rm -f config.json".to_owned(),
        "invalid" => "printf '{ invalid' > config.json".to_owned(),
        _ => format!("printf '%s' '{}' > config.json", disabled),
    };
    executable(
        &root.join("bin/git"),
        &format!("{mutation}\nprintf '%s\\n' '{CANARY}'"),
    );
    executable(
        &root.join("bin/python3"),
        "printf invoked > subsequent-marker; printf 'Python synthetic\\n'",
    );
    executable(&root.join("bin/timeout"), "shift; exec \"$@\"");
    let db_before = fs::read(root.join("state/statememory.db")).unwrap();
    let export_before = fs::read(root.join("state/export/current-v1.json")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
    child
        .env_clear()
        .env("HOME", root)
        .env("PATH", root.join("bin"))
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .current_dir(root)
        .args([command, "--config", "config.json"]);
    if dry {
        child.arg("--dry-run");
    }
    let out = child.output().unwrap();
    assert!(
        !out.status.success(),
        "revocation accepted: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        !root.join("subsequent-marker").exists(),
        "collector dispatched after revocation"
    );
    assert!(!String::from_utf8_lossy(&out.stdout).contains(CANARY));
    if dry {
        assert_eq!(
            db_before,
            fs::read(root.join("state/statememory.db")).unwrap()
        );
        assert_eq!(
            export_before,
            fs::read(root.join("state/export/current-v1.json")).unwrap()
        );
        assert!(root
            .join("Generated/Projects/Details/synthetic.md")
            .exists());
    } else if mode != "material" {
        assert!(
            !fs::read_to_string(root.join("state/export/current-v1.json"))
                .unwrap()
                .contains(CANARY)
        );
        assert!(!root
            .join("Generated/Projects/Details/synthetic.md")
            .exists());
    } else {
        assert!(
            fs::read_to_string(root.join("state/export/current-v1.json"))
                .unwrap()
                .contains(CANARY),
            "current policy must preserve authorized retained evidence"
        );
    }
    assert_eq!(
        fs::read_to_string(root.join("Generated/human.md")).unwrap(),
        "human-authored sentinel"
    );
    assert_eq!(
        list_observed_states(&root.join("state/statememory.db"), "runtime")
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn scan_revocation() {
    assert_scan_revocation("scan", false, "disabled")
}
#[test]
fn scan_preview_revocation() {
    assert_scan_revocation("scan", true, "disabled")
}
#[test]
fn reconcile_revocation() {
    assert_scan_revocation("reconcile", false, "disabled")
}
#[test]
fn reconcile_preview_revocation() {
    assert_scan_revocation("reconcile", true, "disabled")
}
#[test]
fn scan_removed_policy() {
    assert_scan_revocation("scan", false, "removed")
}
#[test]
fn reconcile_invalid_policy() {
    assert_scan_revocation("reconcile", false, "invalid")
}
#[test]
fn stale_admitted_config_is_rejected() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    let mut cfg =
        load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
    cfg.set_explicit_profiles(vec![statememory::profile::Profile::Developer]);
    assert!(CollectionAuthorizer::from_config(&cfg, false).is_ok());
    let mut disabled = config(root);
    disabled["profiles"] = json!([]);
    fs::write(root.join("config.json"), disabled.to_string()).unwrap();
    assert!(
        CollectionAuthorizer::from_config(&cfg, false).is_err(),
        "stale scope blessed with new source bytes"
    );
}

fn startup_refusal(command: &str, dry: bool) {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    let mut cfg = config(root);
    cfg["first_run_notice_acknowledged"] = json!(false);
    cfg.as_object_mut().unwrap().remove("consented_profiles");
    fs::write(root.join("config.json"), cfg.to_string()).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
    child
        .env_clear()
        .env("HOME", root)
        .env("PATH", root.join("bin"))
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .current_dir(root)
        .args([command, "--config", "config.json"]);
    if dry {
        child.arg("--dry-run");
    }
    let out = child.output().unwrap();
    assert!(!out.status.success());
    let snapshot = fs::read_to_string(root.join("state/export/current-v1.json")).unwrap();
    assert_eq!(
        snapshot.contains(CANARY),
        dry,
        "startup refusal left stale ordinary exports"
    );
    assert_eq!(
        root.join("Generated/Projects/Details/synthetic.md")
            .exists(),
        dry
    );
    assert_eq!(
        list_observed_states(&root.join("state/statememory.db"), "runtime")
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn scan_startup_missing_consent() {
    startup_refusal("scan", false)
}
#[test]
fn reconcile_startup_missing_consent() {
    startup_refusal("reconcile", false)
}
#[test]
fn resident_startup_missing_consent() {
    startup_refusal("observe", false)
}
#[test]
fn startup_preview_missing_consent_writes_nothing() {
    startup_refusal("scan", true)
}

const FRESH: &str = "SYNTHETIC_02D_FRESH_OBSERVATION";
fn resident_canary(filesystem: bool) {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use std::time::{Duration, Instant};
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    fs::create_dir_all(root.join("runtime")).unwrap();
    let mut disabled = config(root);
    disabled["profiles"] = json!([]);
    executable(
        &root.join("bin/git"),
        &format!(
            "if [ -f '{}' ]; then printf '%s' '{}' > '{}'; printf 'fired\\n' >> '{}'; fi; printf 'true'",
            root.join("armed").display(),
            disabled,
            root.join("config.json").display(),
            root.join("fired").display()
        ),
    );
    let cfg =
        load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
    let old_path = std::env::var_os("PATH");
    std::env::set_var("PATH", root.join("bin"));
    let policy = Arc::new(
        statememory::authorization::SharedPolicyState::new(cfg.clone(), false, None, None, None)
            .unwrap(),
    );
    if !filesystem {
        fs::write(root.join("armed"), "synthetic").unwrap();
        fs::create_dir_all(root.join("Projects").join(FRESH)).unwrap();
    }
    let stop = Arc::new(AtomicBool::new(false));
    let child_stop = stop.clone();
    let runtime = root.join("runtime");
    let handle = std::thread::spawn(move || {
        statememory::resident_service::run_resident_service_with_policy(
            policy,
            &child_stop,
            None,
            Some(&runtime),
        )
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !root.join("runtime/live.sock").exists()
        && !handle.is_finished()
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    if filesystem {
        assert!(
            root.join("runtime/live.sock").exists(),
            "resident did not start"
        );
        fs::write(root.join("armed"), "synthetic").unwrap();
        fs::create_dir_all(root.join("Projects").join(FRESH)).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut next_trigger = Instant::now() + Duration::from_millis(600);
    let mut triggers = 0;
    let mut unauthorized_publication = false;
    while Instant::now() < deadline && !handle.is_finished() {
        unauthorized_publication |= fs::read_to_string(cfg.export_root().join("current-v1.json"))
            .is_ok_and(|body| body.contains(FRESH));
        if root.join("fired").exists()
            && !fs::read_to_string(cfg.export_root().join("current-v1.json"))
                .unwrap()
                .contains(CANARY)
        {
            break;
        }
        if filesystem && Instant::now() >= next_trigger && !root.join("fired").exists() {
            // Positive-control filesystem event retried until watches are admitted;
            // each quiet interval exceeds the actual 250ms debounce.
            triggers += 1;
            fs::create_dir_all(
                root.join("Projects")
                    .join(format!("synthetic-trigger-{triggers}")),
            )
            .unwrap();
            next_trigger = Instant::now() + Duration::from_millis(600);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    stop.store(true, Ordering::Release);
    let result = handle.join().unwrap();
    if let Some(old) = old_path {
        std::env::set_var("PATH", old)
    } else {
        std::env::remove_var("PATH")
    }
    assert!(
        !unauthorized_publication,
        "revoked observation appeared in ordinary snapshot"
    );
    assert!(
        root.join("fired").exists(),
        "synthetic observer never executed: {result:?}"
    );
    assert_eq!(
        fs::read_to_string(root.join("fired"))
            .unwrap()
            .matches("fired")
            .count(),
        1,
        "subsequent git probe ran after revocation"
    );
    assert!(
        !fs::read_to_string(cfg.export_root().join("current-v1.json"))
            .unwrap()
            .contains(CANARY),
        "revoked targeted observation published"
    );
    assert!(!root
        .join("Generated/Projects/Details/synthetic.md")
        .exists());
}
#[test]
fn resident_startup_observation_revocation() {
    resident_canary(false)
}
#[test]
fn resident_filesystem_observation_revocation() {
    resident_canary(true)
}

#[test]
fn source_identity_is_redacted_in_debug_and_json() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    let cfg =
        load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
    let auth = CollectionAuthorizer::from_config(&cfg, false).unwrap();
    assert!(format!("{cfg:?} {auth:?}").contains("<redacted source identity>"));
    assert!(!statememory::config::observer_config_to_json(&cfg)
        .to_string()
        .contains("admitted_source_bytes"));
}
#[test]
fn invalid_startup_with_explicit_paths_invalidates_known_outputs() {
    for command in ["scan", "reconcile", "observe"] {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        seed(root);
        fs::write(root.join("config.json"), "{ malformed").unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_statememoryd"))
            .env_clear()
            .env("HOME", root)
            .env("PATH", root.join("bin"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(root)
            .args([
                command,
                "--config",
                "config.json",
                "--database",
                "state/statememory.db",
                "--generated-root",
                "Generated",
                "--projects-root",
                "Projects",
            ])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(
            !fs::read_to_string(root.join("state/export/current-v1.json"))
                .unwrap()
                .contains(CANARY),
            "{command} left stale export"
        );
        assert!(!root
            .join("Generated/Projects/Details/synthetic.md")
            .exists());
    }
}

#[test]
fn scan_unreadable_policy() {
    assert_scan_revocation("scan", false, "unreadable");
}
#[test]
fn reconcile_preview_unreadable_policy() {
    assert_scan_revocation("reconcile", true, "unreadable");
}
#[test]
fn scan_material_policy_change() {
    assert_scan_revocation("scan", false, "material");
}
#[test]
fn stable_authorization_and_cli_override_positive_controls() {
    use statememory::{authorization::CollectorId, profile::Profile};
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    let cfg =
        load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
    let auth = CollectionAuthorizer::from_config(&cfg, false).unwrap();
    assert_eq!(
        auth.authorize(CollectorId::V1CompatibilityScan).unwrap(),
        vec![Profile::Developer]
    );
    assert!(auth.authorize(CollectorId::CoreHardware).is_err());
    assert_eq!(
        auth.authorize_shared("synthetic-shared", &[Profile::Core, Profile::Developer])
            .unwrap(),
        vec![Profile::Developer]
    );
    assert_eq!(auth.total_invocations(), 1);
    executable(&root.join("bin/timeout"), "shift; exec \"$@\"");
    executable(&root.join("bin/git"), "printf 'git synthetic'");
    executable(
        &root.join("bin/python3"),
        "printf invoked > subsequent-marker; printf 'Python synthetic'",
    );
    for command in ["scan", "reconcile"] {
        let out = Command::new(env!("CARGO_BIN_EXE_statememoryd"))
            .env_clear()
            .env("HOME", root)
            .env("PATH", root.join("bin"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(root)
            .args([
                command,
                "--config",
                "config.json",
                "--dry-run",
                "--profile",
                "developer",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            root.join("subsequent-marker").exists(),
            "positive probe did not execute"
        );
    }
}

#[test]
fn admitted_authorizer_revokes_both_dispatch_gates_without_counting_invocations() {
    use statememory::{authorization::CollectorId, profile::Profile};
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    let cfg =
        load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
    let auth = CollectionAuthorizer::from_config(&cfg, false).unwrap();
    let mut denied = config(root);
    denied["profiles"] = json!([]);
    fs::write(root.join("config.json"), denied.to_string()).unwrap();
    assert!(auth.authorize(CollectorId::V1CompatibilityScan).is_err());
    assert!(auth
        .authorize_shared("synthetic-shared", &[Profile::Developer])
        .is_err());
    assert_eq!(auth.total_invocations(), 0);
}

#[test]
fn stable_deferred_observation_persists_without_ordinary_snapshot_publication() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    let cfg =
        load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
    let auth = CollectionAuthorizer::from_config(&cfg, false).unwrap();
    let old_path = std::env::var_os("PATH");
    std::env::set_var("PATH", root.join("bin"));
    fs::create_dir_all(cfg.projects_root.join(FRESH)).unwrap();
    let before = fs::read(cfg.export_root().join("current-v1.json")).unwrap();
    let ids = statememory::targeted_observation::run_targeted_observation_deferred_snapshot(
        &cfg.database_path,
        "projects",
        &cfg,
        AT,
        &auth,
    )
    .unwrap();
    if let Some(old) = old_path {
        std::env::set_var("PATH", old)
    } else {
        std::env::remove_var("PATH")
    }
    assert!(!ids.is_empty());
    assert_eq!(
        before,
        fs::read(cfg.export_root().join("current-v1.json")).unwrap()
    );
    assert!(list_observed_states(&cfg.database_path, "project")
        .unwrap()
        .iter()
        .any(|(subject, _)| subject == FRESH));
}

fn assert_startup_policy_reduction(profiles: Value, dry_run: bool) {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    seed(root);
    fs::create_dir_all(root.join("Projects").join(FRESH)).unwrap();
    let invoke = |dry: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
        command
            .env_clear()
            .env("HOME", root)
            .env("PATH", root.join("bin"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(root)
            .args([
                "scan",
                "--config",
                "config.json",
                "--database",
                "state/statememory.db",
                "--generated-root",
                "Generated",
                "--projects-root",
                "Projects",
            ]);
        if dry {
            command.arg("--dry-run");
        }
        command.output().unwrap()
    };
    let first = invoke(false);
    assert!(
        first.status.success(),
        "initial developer scan failed: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let cfg =
        load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
    let snapshot = cfg.export_root().join("current-v1.json");
    assert!(fs::read_to_string(&snapshot).unwrap().contains(FRESH));
    let detail = cfg
        .generated_root
        .join(format!("Projects/Details/{FRESH}.md"));
    assert!(
        detail.exists(),
        "initial developer scan did not create managed detail"
    );
    let projects_before = list_observed_states(&cfg.database_path, "project").unwrap();
    let runtimes_before = list_observed_states(&cfg.database_path, "runtime").unwrap();
    let snapshot_before = fs::read(&snapshot).unwrap();
    let db_before = fs::read(&cfg.database_path).unwrap();
    let detail_before = fs::read(&detail).unwrap();
    let mut reduced = config(root);
    reduced["profiles"] = profiles;
    reduced["consented_profiles"] = json!(["developer", "core"]);
    fs::write(root.join("config.json"), reduced.to_string()).unwrap();
    executable(
        &root.join("bin/git"),
        "printf unauthorized > startup-collector-marker",
    );
    executable(
        &root.join("bin/python3"),
        "printf unauthorized > startup-collector-marker",
    );
    let second = invoke(dry_run);
    assert!(
        second.status.success(),
        "reduced scan failed: {}",
        String::from_utf8_lossy(&second.stderr)
    );
    assert!(!root.join("startup-collector-marker").exists());
    assert_eq!(
        list_observed_states(&cfg.database_path, "project").unwrap(),
        projects_before
    );
    assert_eq!(
        list_observed_states(&cfg.database_path, "runtime").unwrap(),
        runtimes_before
    );
    assert_eq!(
        fs::read_to_string(cfg.generated_root.join("human.md")).unwrap(),
        "human-authored sentinel"
    );
    if dry_run {
        assert_eq!(fs::read(&snapshot).unwrap(), snapshot_before);
        assert_eq!(fs::read(&cfg.database_path).unwrap(), db_before);
        assert_eq!(fs::read(&detail).unwrap(), detail_before);
        assert!(!cfg.export_root().join("current-v2.json").exists());
    } else {
        assert!(
            !fs::read_to_string(&snapshot).unwrap().contains(FRESH),
            "valid startup policy reduction left previous developer evidence in ordinary export"
        );
        assert!(
            !fs::read_to_string(cfg.export_root().join("current-v2.json"))
                .unwrap()
                .contains(FRESH)
        );
        assert!(
            !detail.exists(),
            "valid startup policy reduction left disabled managed detail"
        );
    }
}
#[test]
fn startup_empty_policy_refreshes_previous_scan_outputs() {
    assert_startup_policy_reduction(json!([]), false);
}
#[test]
fn startup_core_only_policy_refreshes_previous_scan_outputs() {
    assert_startup_policy_reduction(json!(["core"]), false);
}
#[test]
fn startup_empty_policy_preview_preserves_previous_outputs() {
    assert_startup_policy_reduction(json!([]), true);
}
#[test]
fn startup_core_only_policy_preview_preserves_previous_outputs() {
    assert_startup_policy_reduction(json!(["core"]), true);
}
