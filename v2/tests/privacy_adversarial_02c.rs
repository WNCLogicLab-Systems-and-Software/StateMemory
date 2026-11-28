//! Actual resident and executable boundaries; only disposable synthetic evidence.
use serde_json::{json, Value};
use statememory::authorization::SharedPolicyState;
use statememory::config::load_observer_config;
use statememory::generated_manifest::publish_manifest_file;
use statememory::profile::Profile;
use statememory::resident_service::run_resident_service_with_policy;
use statememory::snapshot::publish_current_snapshot_with_profiles;
use statememory::storage::{initialize_database, put_observed_state};
use statememory::v2_snapshot::publish_v2_snapshot_with_profiles;
use statememory::v2_storage::{initialize_v2_extension, put_v2_state};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::tempdir;

const CANARY: &str = "SYNTHETIC_02C_DEVELOPER_CANARY";
const AT: &str = "2026-10-01T12:00:00Z";

fn config(root: &Path, profiles: Value) -> Value {
    json!({
        "database_path": root.join("state/statememory.db"),
        "projects_root": root.join("Projects"),
        "generated_root": root.join("Generated"),
        "project_metadata_path": root.join("projects.json"),
        "profiles": profiles,
        "first_run_notice_acknowledged": true,
        "consented_profiles": ["developer", "core", "ai", "gaming", "personal-desktop", "work"],
        "historical_access_enabled": true,
        "provenance": {"nvm_enabled": false, "uv_enabled": false, "rustup_enabled": false,
            "project_environments_enabled": false, "project_descriptors": false}
    })
}

fn cli(root: &Path, command: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_statememoryd"))
        .env_clear()
        .env("HOME", root)
        .env("PATH", root.join("bin"))
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .current_dir(root)
        .arg(command)
        .arg("--config")
        .arg(root.join("config.json"))
        .args(args)
        .output()
        .unwrap()
}

fn assert_resident_revocation(start_disabled: bool, malformed: bool) {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("Projects")).unwrap();
    fs::create_dir_all(root.join("runtime")).unwrap();
    let cfg_path = root.join("config.json");
    fs::write(&cfg_path, config(root, json!(["developer"])).to_string()).unwrap();
    let cfg = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
    initialize_database(&cfg.database_path).unwrap();
    initialize_v2_extension(&cfg.database_path).unwrap();
    put_observed_state(
        &cfg.database_path,
        "runtime",
        CANARY,
        AT,
        &json!({"name": CANARY, "version": "synthetic"}),
    )
    .unwrap();
    put_v2_state(
        &cfg.database_path,
        "developer-descriptors",
        CANARY,
        AT,
        &json!({"project": CANARY}),
    )
    .unwrap();
    for (version, publish) in [("v1", false), ("v2", true)] {
        let path = cfg.export_root().join(format!("current-{version}.json"));
        if publish {
            publish_v2_snapshot_with_profiles(&cfg.database_path, &path, AT, Some(&cfg.profiles))
                .unwrap();
        } else {
            publish_current_snapshot_with_profiles(
                &cfg.database_path,
                &path,
                AT,
                Some(&cfg.profiles),
            )
            .unwrap();
        }
        assert!(fs::read_to_string(path).unwrap().contains(CANARY));
    }
    publish_manifest_file(
        &cfg.generated_root,
        Path::new("Projects/Details/synthetic.md"),
        CANARY.as_bytes(),
        "synthetic",
        "developer",
        AT,
    )
    .unwrap();
    let policy_cfg = if start_disabled {
        fs::write(&cfg_path, config(root, json!([])).to_string()).unwrap();
        load_observer_config(Some(&cfg_path), None, None, None, None).unwrap()
    } else {
        cfg.clone()
    };
    let policy = Arc::new(SharedPolicyState::new(policy_cfg, false, None, None, None).unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let child_stop = stop.clone();
    let child_policy = policy.clone();
    let runtime = root.join("runtime");
    let handle = thread::spawn(move || {
        run_resident_service_with_policy(child_policy, &child_stop, None, Some(&runtime))
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !root.join("runtime/live.sock").exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    let ready = root.join("runtime/live.sock").exists();
    if !start_disabled {
        let body = if malformed {
            "{ malformed config".to_owned()
        } else {
            config(root, json!([])).to_string()
        };
        fs::write(&cfg_path, body).unwrap();
    }
    // Another resident component may observe/reload the change first.
    policy.reload_if_changed();
    let deadline = Instant::now() + Duration::from_secs(3);
    let clean = loop {
        let clean = ["current-v1.json", "current-v2.json"].iter().all(|p| {
            fs::read_to_string(cfg.export_root().join(p)).is_ok_and(|s| !s.contains(CANARY))
        }) && !cfg
            .generated_root
            .join("Projects/Details/synthetic.md")
            .exists();
        if clean || Instant::now() >= deadline {
            break clean;
        }
        thread::sleep(Duration::from_millis(25));
    };
    stop.store(true, Ordering::Release);
    handle.join().unwrap().unwrap();
    assert!(ready, "isolated resident socket must be ready");
    assert!(clean, "revocation must invalidate existing exports/views even without events and when another component consumed reload");
    let conn = rusqlite::Connection::open(&cfg.database_path).unwrap();
    let retained: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM v2_states WHERE subject=?",
            [CANARY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        retained, 1,
        "revocation must preserve historical SQLite evidence"
    );
}

#[test]
fn executable_collection_and_canary_visibility_round_trip() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("Projects").join(CANARY)).unwrap();
    fs::write(
        root.join("Projects").join(CANARY).join("Cargo.toml"),
        "[package]\nname = \"synthetic\"\nversion = \"0.0.0\"\n",
    )
    .unwrap();
    fs::write(
        root.join("config.json"),
        config(root, json!(["developer"])).to_string(),
    )
    .unwrap();
    let scan = cli(root, "scan", &["--observed-at", AT]);
    assert!(
        scan.status.success(),
        "{}",
        String::from_utf8_lossy(&scan.stderr)
    );
    let db = root.join("state/statememory.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    let before: i64 = conn
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    assert!(
        before > 0,
        "positive control must really collect synthetic project evidence"
    );
    drop(conn);
    let ordinary = cli(root, "inventory", &[]);
    assert!(ordinary.status.success());
    assert!(String::from_utf8_lossy(&ordinary.stdout).contains(CANARY));
    fs::write(
        root.join("config.json"),
        config(root, json!([])).to_string(),
    )
    .unwrap();
    let reconcile = cli(
        root,
        "reconcile",
        &["--observed-at", "2026-10-01T12:01:00Z"],
    );
    assert!(
        reconcile.status.success(),
        "{}",
        String::from_utf8_lossy(&reconcile.stderr)
    );
    for (command, args) in [
        ("inventory", vec![]),
        ("computer-map", vec![]),
        ("history", vec!["--summary"]),
        ("v2-history", vec!["--summary"]),
        ("status", vec![]),
    ] {
        let result = cli(root, command, &args);
        assert!(
            result.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            !String::from_utf8_lossy(&result.stdout).contains(CANARY),
            "{command} stdout leaked canary"
        );
        assert!(
            !String::from_utf8_lossy(&result.stderr).contains(CANARY),
            "{command} stderr leaked canary"
        );
        let payload: Value = serde_json::from_slice(&result.stdout).unwrap();
        if command == "history" || command == "v2-history" {
            assert_eq!(payload["total"], 0);
        }
    }
    let historical = cli(
        root,
        "historical-inspect",
        &["--scope", "developer", "--surface", "states"],
    );
    assert!(historical.status.success());
    let data: Value = serde_json::from_slice(&historical.stdout).unwrap();
    assert_eq!(data["access_mode"], "explicit_historical");
    assert!(String::from_utf8_lossy(&historical.stdout).contains(CANARY));
    for name in ["current-v1.json", "current-v2.json"] {
        let body = fs::read_to_string(root.join("state/export").join(name)).unwrap();
        assert!(!body.contains(CANARY));
    }
    let denied = cli(root, "developer-preview", &[]);
    assert!(!denied.status.success());
    let conn = rusqlite::Connection::open(&db).unwrap();
    let after: i64 = conn
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(before, after, "disabled reconciliation must not collect");
    fs::write(
        root.join("config.json"),
        config(root, json!(["developer"])).to_string(),
    )
    .unwrap();
    let reactivated = cli(root, "inventory", &[]);
    assert!(reactivated.status.success());
    assert!(String::from_utf8_lossy(&reactivated.stdout).contains(CANARY));
    assert_eq!(
        load_observer_config(Some(&root.join("config.json")), None, None, None, None)
            .unwrap()
            .profiles,
        vec![Profile::Developer]
    );
}

#[test]
fn every_profile_and_ambiguous_history_has_distinct_canary_and_filtered_metadata() {
    use statememory::v2_storage::{record_v2_event, NewV2Event};
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let db = root.join("state/statememory.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    let domains = [
        ("core", "core-os", "statememory-v2-core"),
        (
            "developer",
            "developer-descriptors",
            "statememory-v2-developer",
        ),
        ("gaming", "gaming-platform", "statememory-v2-gaming"),
        ("ai", "ai-models", "statememory-v2-local-ai"),
        (
            "personal-desktop",
            "context-bjarki",
            "statememory-v2-context",
        ),
        ("work", "work-workspace", "statememory-v2-work"),
        ("unknown", "unclassified", "synthetic-unknown-source"),
    ];
    for (profile, kind, source) in domains {
        let canary = format!("SYNTHETIC_02C_{profile}_CANARY");
        let value = json!({"synthetic_evidence": canary});
        put_v2_state(&db, kind, &canary, AT, &value).unwrap();
        record_v2_event(
            &db,
            NewV2Event {
                occurred_at: AT,
                recorded_at: AT,
                event_type: &canary,
                category: &canary,
                subject: &canary,
                source,
                confidence: "direct",
                before_state: None,
                after_state: Some(&value),
                details: None,
            },
        )
        .unwrap();
    }
    // Actual binary commands must neither expose hidden canaries nor count them.
    for selected in [
        "core",
        "developer",
        "gaming",
        "ai",
        "personal-desktop",
        "work",
        "empty",
    ] {
        let profiles = if selected == "empty" {
            json!([])
        } else {
            json!([selected])
        };
        fs::write(root.join("config.json"), config(root, profiles).to_string()).unwrap();
        let cfg =
            load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
        let export = root.join("state/export/current-v2.json");
        publish_v2_snapshot_with_profiles(&db, &export, AT, Some(&cfg.profiles)).unwrap();
        let body = fs::read_to_string(export).unwrap();
        for (profile, _, _) in domains {
            assert_eq!(
                body.contains(&format!("SYNTHETIC_02C_{profile}_CANARY")),
                profile == selected,
                "snapshot canary membership for {selected} vs {profile}"
            );
        }
        for (command, args) in [
            ("v2-history", vec!["--summary"]),
            ("inventory", vec![]),
            ("computer-map", vec![]),
        ] {
            let output = cli(root, command, &args);
            assert!(
                output.status.success(),
                "{command}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let stdout = String::from_utf8_lossy(&output.stdout);
            for (profile, _, _) in domains {
                if profile != selected {
                    assert!(
                        !stdout.contains(&format!("SYNTHETIC_02C_{profile}_CANARY")),
                        "{command} exposed disabled or unresolved evidence"
                    );
                }
            }
            if command == "v2-history" {
                let data: Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(data["total"], if selected == "empty" { 0 } else { 1 });
                if selected != "empty" {
                    assert!(
                        stdout.contains(&format!("SYNTHETIC_02C_{selected}_CANARY")),
                        "positive history control"
                    );
                }
            }
        }
    }
    let historical = cli(
        root,
        "historical-inspect",
        &["--unresolved", "--surface", "states"],
    );
    assert!(historical.status.success());
    assert!(String::from_utf8_lossy(&historical.stdout).contains("SYNTHETIC_02C_unknown_CANARY"));
}

#[test]
fn resident_revocation_refreshes_stale_exports_and_views_without_new_events() {
    assert_resident_revocation(false, false);
}

#[test]
fn resident_startup_invalidates_previously_published_disabled_evidence() {
    assert_resident_revocation(true, false);
}

#[test]
fn invalid_resident_policy_hides_previous_exports_without_deleting_history() {
    assert_resident_revocation(false, true);
}

#[test]
fn projection_only_refresh_preserves_evidence_and_surfaces_write_failure() {
    use statememory::reconcile::refresh_visibility_projections;
    use std::os::unix::fs::symlink;
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let cfg_path = root.join("config.json");
    fs::write(&cfg_path, config(root, json!([])).to_string()).unwrap();
    let cfg = load_observer_config(Some(&cfg_path), None, None, None, None).unwrap();
    initialize_database(&cfg.database_path).unwrap();
    initialize_v2_extension(&cfg.database_path).unwrap();
    put_v2_state(
        &cfg.database_path,
        "developer-descriptors",
        CANARY,
        AT,
        &json!({"project": CANARY}),
    )
    .unwrap();
    let before = statememory::v2_storage::list_all_v2_states(&cfg.database_path)
        .unwrap()
        .len();
    refresh_visibility_projections(&cfg, AT).unwrap();
    assert_eq!(
        statememory::v2_storage::list_all_v2_states(&cfg.database_path)
            .unwrap()
            .len(),
        before
    );
    fs::remove_dir_all(cfg.export_root()).unwrap();
    let foreign = root.join("foreign");
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("sentinel"), b"untouched").unwrap();
    symlink(&foreign, cfg.export_root()).unwrap();
    assert!(
        refresh_visibility_projections(&cfg, AT).is_err(),
        "must not acknowledge failed refresh"
    );
    assert_eq!(fs::read(foreign.join("sentinel")).unwrap(), b"untouched");
    assert!(!foreign.join("current-v1.json").exists());
}

#[test]
fn direct_developer_scan_does_not_export_disabled_retained_profiles() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let db = root.join("state/statememory.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    let hidden = "SYNTHETIC_02C_DISABLED_AI_CANARY";
    put_v2_state(&db, "ai-models", hidden, AT, &json!({"name": hidden})).unwrap();
    fs::write(
        root.join("config.json"),
        config(root, json!(["developer"])).to_string(),
    )
    .unwrap();
    let result = cli(root, "developer-scan", &["--observed-at", AT]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let export = fs::read_to_string(root.join("state/export/current-v2.json")).unwrap();
    assert!(
        !export.contains(hidden),
        "direct scan published disabled AI evidence"
    );
    let payload: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        payload["v2_revision"], 0,
        "ordinary scan revision must not count hidden history"
    );
}

#[test]
fn config_revoked_inside_actual_collector_cannot_publish_newly_hidden_evidence() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let db = root.join("state/statememory.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    put_v2_state(
        &db,
        "developer-descriptors",
        CANARY,
        AT,
        &json!({"project": CANARY}),
    )
    .unwrap();
    fs::write(
        root.join("config.json"),
        config(root, json!(["developer"])).to_string(),
    )
    .unwrap();
    let disabled = root.join("disabled.json");
    fs::write(&disabled, config(root, json!([])).to_string()).unwrap();
    fs::create_dir(root.join("bin")).unwrap();
    std::os::unix::fs::symlink("/usr/bin/timeout", root.join("bin/timeout")).unwrap();
    let collector = root.join("synthetic-mise");
    // Deliberately mutate only the disposable fixture config from inside the
    // real collector subprocess, between authorization and publication.
    fs::write(&collector, format!("#!/bin/sh\nprintf invoked > '{}/collector-invoked'\n/bin/cp '{}' '{}/config.json'\nprintf '{{}}\\n'\n", root.display(), disabled.display(), root.display())).unwrap();
    fs::set_permissions(&collector, fs::Permissions::from_mode(0o700)).unwrap();
    let out = cli(
        root,
        "toolchain-scan",
        &[
            "--observed-at",
            AT,
            "--mise-executable",
            collector.to_str().unwrap(),
        ],
    );
    assert!(
        root.join("collector-invoked").exists(),
        "actual collector subprocess must run"
    );
    assert!(
        !out.status.success(),
        "in-flight revocation must fail publication"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("collection_policy_changed"));
    assert!(!String::from_utf8_lossy(&out.stderr).contains(CANARY));
    for filename in ["current-v1.json", "current-v2.json"] {
        assert!(
            !fs::read_to_string(root.join("state/export").join(filename))
                .unwrap()
                .contains(CANARY)
        );
    }
}

#[test]
fn unchanged_authorized_policy_preserves_dated_and_system_history_navigation() {
    use statememory::reconcile::refresh_visibility_projections;
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("config.json"),
        config(root, json!(["core"])).to_string(),
    )
    .unwrap();
    let cfg =
        load_observer_config(Some(&root.join("config.json")), None, None, None, None).unwrap();
    initialize_database(&cfg.database_path).unwrap();
    initialize_v2_extension(&cfg.database_path).unwrap();
    publish_v2_snapshot_with_profiles(
        &cfg.database_path,
        &cfg.export_root().join("current-v2.json"),
        AT,
        Some(&cfg.profiles),
    )
    .unwrap();
    for rel in [
        "Daily/2026-09-01.md",
        "Systems/System Provenance.md",
        "Systems/Setup History.md",
    ] {
        publish_manifest_file(
            &cfg.generated_root,
            Path::new(rel),
            b"synthetic authorized Core history",
            "synthetic-core",
            "core",
            AT,
        )
        .unwrap();
    }
    refresh_visibility_projections(&cfg, AT).unwrap();
    for rel in [
        "Daily/2026-09-01.md",
        "Systems/System Provenance.md",
        "Systems/Setup History.md",
    ] {
        assert!(
            cfg.generated_root.join(rel).is_file(),
            "unchanged authorized history navigation was removed: {rel}"
        );
    }
}

#[test]
fn revoked_dry_run_rejects_without_publishing_or_mutating_database() {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let db = root.join("state/statememory.db");
    initialize_database(&db).unwrap();
    initialize_v2_extension(&db).unwrap();
    let before = Sha256::digest(fs::read(&db).unwrap());
    fs::write(
        root.join("config.json"),
        config(root, json!(["developer"])).to_string(),
    )
    .unwrap();
    fs::write(
        root.join("disabled.json"),
        config(root, json!([])).to_string(),
    )
    .unwrap();
    fs::create_dir(root.join("bin")).unwrap();
    std::os::unix::fs::symlink("/usr/bin/timeout", root.join("bin/timeout")).unwrap();
    let collector = root.join("synthetic-mise");
    fs::write(
        &collector,
        format!(
            "#!/bin/sh\n/bin/cp '{}/disabled.json' '{}/config.json'\nprintf '{{}}\\n'\n",
            root.display(),
            root.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&collector, fs::Permissions::from_mode(0o700)).unwrap();
    let out = cli(
        root,
        "toolchain-scan",
        &[
            "--dry-run",
            "--mise-executable",
            collector.to_str().unwrap(),
        ],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("collection_policy_changed"));
    assert_eq!(Sha256::digest(fs::read(&db).unwrap()), before);
    assert!(!root.join("state/export").exists());
    assert!(!root.join("Generated").exists());
}
