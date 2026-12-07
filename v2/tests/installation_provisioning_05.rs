//! Native Installation and Provisioning qualification suite (Assignment 05, SM05-ANTIGRAVITY-01).
//! Covers confirmed defects (05-D01..05-D03) and controls 05-01..05-19 against disposable fixtures only.

use serde_json::Value;
use sha2::{Digest, Sha256};
use statememory::checkpoints::{
    list_project_checkpoints, record_project_checkpoint, CheckpointSuccessSource,
    ProjectCheckpointRequest,
};
use statememory::cli;
use statememory::control_server::ControlServer;
use statememory::database_lock::acquire_resident_lock;
use statememory::generated_manifest::{publish_manifest_file, MANIFEST_FILENAME};
use statememory::install::{
    check_environment_with_probe, install_statememory_with_hooks, manage_service,
    rollback_statememory, uninstall_statememory, EnvironmentProbe, InstallFaultHooks,
    InstallOptions, PreflightOptions, ServiceAction, ServiceOptions, UninstallOptions,
    DESTRUCTIVE_UNINSTALL_TOKEN,
};
use statememory::storage::{record_event, NewEvent};
use statememory::systemd::{
    install_user_units, OBSERVER_SERVICE_NAME, SCAN_SERVICE_NAME, SCAN_TIMER_NAME,
};
use statememory::v2_storage::{
    initialize_v2_extension, list_all_v2_states, record_v2_event, NewV2Event,
};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tempfile::tempdir;

const T0: &str = "2026-12-07T01:00:00Z";
const T1: &str = "2026-12-07T01:05:00Z";

fn statememoryd_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_statememoryd"))
}

fn run_cli_bin(bin: &Path, args: &[&str], home: &Path, root: &Path) -> Output {
    Command::new(bin)
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", root.join("xdg-config"))
        .env("XDG_DATA_HOME", root.join("xdg-data"))
        .env("XDG_STATE_HOME", root.join("xdg-state"))
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .output()
        .unwrap()
}

fn run_cli_json(bin: &Path, args: &[&str], home: &Path, root: &Path) -> Value {
    let out = run_cli_bin(bin, args, home, root);
    assert!(
        out.status.success(),
        "command {:?} failed: stdout={} stderr={}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn write_wrapper_executable(path: &Path, tag: &str) {
    let real_bin = statememoryd_bin();
    let script = format!(
        "#!/bin/sh\n# {tag}\nexec \"{}\" \"$@\"\n",
        real_bin.display()
    );
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn sha256_path(path: &Path) -> String {
    let mut h = Sha256::new();
    h.update(fs::read(path).unwrap());
    format!("{:x}", h.finalize())
}

// Child-only seccomp BPF filter: denies socket/connect syscalls for offline verification.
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

#[test]
fn c05_01_fresh_non_root_install_and_root_rejection() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(root.join("runtime")).unwrap();
    fs::set_permissions(root.join("runtime"), fs::Permissions::from_mode(0o700)).unwrap();

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let vault = root.join("Vault");
    let units = root.join("units");
    fs::create_dir_all(&proj).unwrap();

    // 1. Fresh install via thin bash bootstrap wrapper
    let wrapper = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/install_statememory.sh");
    let out = Command::new(&wrapper)
        .args([
            "--binary",
            &statememoryd_bin().to_string_lossy(),
            "--prefix",
            &prefix.to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--vault",
            &vault.to_string_lossy(),
            "--unit-dir",
            &units.to_string_lossy(),
            "--init-db",
        ])
        .env("HOME", &home)
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "wrapper failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let val: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(val["status"], "installed");
    assert_eq!(val["binary_action"], "installed");
    assert_eq!(val["enabled"], false);
    assert_eq!(val["started"], false);
    assert_eq!(val["database_initialized"], true);
    assert_eq!(val["first_run_notice_acknowledged"], false);

    let installed_bin = prefix.join("libexec/logiclab-statememory/statememoryd");
    let launcher = prefix.join("bin/statememoryd");
    assert!(installed_bin.is_file());
    assert!(launcher
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(cfg.is_file());
    assert!(db.is_file());
    assert!(units.join(OBSERVER_SERVICE_NAME).is_file());
    assert!(units.join(SCAN_SERVICE_NAME).is_file());
    assert!(units.join(SCAN_TIMER_NAME).is_file());

    // Invoking via launcher symlink works
    let ver = run_cli_json(&launcher, &["version"], &home, root);
    assert_eq!(ver["daemon"], "statememoryd");

    // 2. Root execution (simulated UID 0) refused across install, rollback, service, uninstall
    let root_hooks = InstallFaultHooks {
        effective_uid_override: Some(0),
        ..Default::default()
    };
    let err = install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(statememoryd_bin()),
            prefix: Some(root.join("root-prefix")),
            config_path: Some(root.join("root-cfg.json")),
            unit_dir: Some(root.join("root-units")),
            ..Default::default()
        },
        root_hooks,
    )
    .unwrap_err();
    assert!(err.to_string().contains("refuses root (UID 0)"));
    assert!(rollback_statememory(Some(&prefix), Some(&units), Some(0)).is_err());
    assert!(manage_service(
        ServiceAction::Status,
        &ServiceOptions {
            unit_dir: Some(units.clone()),
            effective_uid_override: Some(0),
            ..Default::default()
        }
    )
    .is_err());
    assert!(uninstall_statememory(&UninstallOptions {
        prefix: Some(prefix),
        config_path: Some(cfg),
        database_path: Some(db),
        unit_dir: Some(units),
        effective_uid_override: Some(0),
        ..Default::default()
    })
    .is_err());
}

#[test]
fn c05_02_environment_preflight_prerequisites_and_matrix() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let opts = PreflightOptions {
        prefix: Some(root.join("prefix")),
        config_path: Some(root.join("config.json")),
        unit_dir: Some(root.join("units")),
    };

    let linux_systemd = check_environment_with_probe(
        &opts,
        &EnvironmentProbe {
            os: "linux".into(),
            uid: 1000,
            os_release_pretty: Some("Synthetic Kubuntu 26.04".into()),
            kernel_release: Some("6.14.0-synthetic".into()),
            git_path: Some(PathBuf::from("/usr/bin/git")),
            sqlite3_path: Some(PathBuf::from("/usr/bin/sqlite3")),
            systemctl_path: Some(PathBuf::from("/usr/bin/systemctl")),
            obsidian_path: Some(PathBuf::from("/usr/bin/obsidian")),
            systemd_user_available: true,
        },
    )
    .unwrap();
    assert_eq!(linux_systemd["support_status"], "supported_linux_systemd");
    assert_eq!(linux_systemd["non_root"], true);
    assert_eq!(linux_systemd["obsidian_detected"], true);

    let linux_standalone = check_environment_with_probe(
        &opts,
        &EnvironmentProbe {
            os: "linux".into(),
            uid: 1000,
            os_release_pretty: Some("Synthetic Container Linux".into()),
            kernel_release: Some("6.14.0-synthetic".into()),
            git_path: Some(PathBuf::from("/usr/bin/git")),
            sqlite3_path: None,
            systemctl_path: None,
            obsidian_path: None,
            systemd_user_available: false,
        },
    )
    .unwrap();
    assert_eq!(
        linux_standalone["support_status"],
        "supported_linux_standalone"
    );
    assert_eq!(linux_standalone["systemd_user_available"], false);

    let root_probe = check_environment_with_probe(
        &opts,
        &EnvironmentProbe {
            os: "linux".into(),
            uid: 0,
            os_release_pretty: Some("Synthetic Linux".into()),
            kernel_release: None,
            git_path: Some(PathBuf::from("/usr/bin/git")),
            sqlite3_path: None,
            systemctl_path: None,
            obsidian_path: None,
            systemd_user_available: false,
        },
    )
    .unwrap();
    assert_eq!(root_probe["support_status"], "unsupported_root");

    let missing_git = check_environment_with_probe(
        &opts,
        &EnvironmentProbe {
            os: "linux".into(),
            uid: 1000,
            os_release_pretty: Some("Synthetic Linux".into()),
            kernel_release: None,
            git_path: None,
            sqlite3_path: None,
            systemctl_path: None,
            obsidian_path: None,
            systemd_user_available: false,
        },
    )
    .unwrap();
    assert_eq!(missing_git["support_status"], "unsupported_environment");
    assert!(!missing_git["recovery_steps"].as_array().unwrap().is_empty());

    // Live CLI preflight --format text works offline
    let preflight_text = cli::execute(&[
        "preflight".into(),
        "--prefix".into(),
        root.join("prefix").to_string_lossy().into_owned(),
        "--config".into(),
        root.join("config.json").to_string_lossy().into_owned(),
        "--unit-dir".into(),
        root.join("units").to_string_lossy().into_owned(),
        "--format".into(),
        "text".into(),
    ])
    .unwrap();
    assert!(preflight_text
        .rendered_text
        .unwrap()
        .contains("# StateMemory preflight"));
}

#[test]
fn c05_03_safe_install_paths_permissions_and_symlink_rejection() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    // 05-D01a: systemd::install_user_units must reject symlinked unit_dir and parent-traversal paths.
    let real_foreign_dir = root.join("foreign-dir");
    fs::create_dir_all(&real_foreign_dir).unwrap();
    let sym_unit_dir = root.join("sym-units");
    symlink(&real_foreign_dir, &sym_unit_dir).unwrap();
    let bin = root.join("statememoryd");
    fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();

    assert!(
        install_user_units(&bin, &sym_unit_dir, 15, false).is_err(),
        "05-D01a: symlinked systemd unit_dir must be rejected"
    );

    let traversal_dir = root.join("sub/../traversal-units");
    assert!(
        install_user_units(&bin, &traversal_dir, 15, false).is_err(),
        "05-D01b: '..' traversal in systemd unit_dir must be rejected"
    );

    // 05-D01c: systemd::install_user_units must reject symlinked leaf unit files and preserve target bytes.
    let valid_unit_dir = root.join("valid-units");
    fs::create_dir_all(&valid_unit_dir).unwrap();
    let victim_unit = root.join("victim-unit.txt");
    fs::write(&victim_unit, b"DO_NOT_OVERWRITE").unwrap();
    symlink(&victim_unit, valid_unit_dir.join(OBSERVER_SERVICE_NAME)).unwrap();
    assert!(
        install_user_units(&bin, &valid_unit_dir, 15, false).is_err(),
        "05-D01c: symlinked unit file leaf must be rejected"
    );
    assert_eq!(fs::read(&victim_unit).unwrap(), b"DO_NOT_OVERWRITE");

    // 05-D01d: systemd::install_user_units must reject protected production unit dir under isolation.
    std::env::set_var("STATEMEMORY_DEV", "1");
    std::env::set_var("STATEMEMORY_ISOLATED", "1");
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let prod_unit_dir = home.join(".config/systemd/user");
    assert!(
        install_user_units(&bin, &prod_unit_dir, 15, false).is_err(),
        "05-D01d: protected production systemd user dir must be rejected under isolation"
    );

    // 05-D02: vault-init --vault targeting protected production vault must be rejected under isolation.
    let prod_vault = home.join("Knowledge/LogicLab");
    assert!(
        cli::execute(&[
            "vault-init".to_owned(),
            "--vault".to_owned(),
            prod_vault.to_string_lossy().into_owned(),
        ])
        .is_err(),
        "05-D02: vault-init --vault on protected production vault must be rejected under isolation"
    );

    // 05-D03: purge must reject symlinked database or -wal sidecar without unlinking symlink target.
    let purge_gen = root.join("purge-gen");
    fs::create_dir_all(&purge_gen).unwrap();
    let victim_db = root.join("victim-db.sqlite");
    fs::write(&victim_db, b"VICTIM_DB_BYTES").unwrap();
    let sym_db = root.join("state.db");
    symlink(&victim_db, &sym_db).unwrap();
    assert!(
        cli::execute(&[
            "purge".to_owned(),
            "--database".to_owned(),
            sym_db.to_string_lossy().into_owned(),
            "--generated-root".to_owned(),
            purge_gen.to_string_lossy().into_owned(),
            "--confirm-purge".to_owned(),
            "statememory".to_owned(),
        ])
        .is_err(),
        "05-D03a: purge must reject symlinked database file"
    );
    assert!(sym_db.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(fs::read(&victim_db).unwrap(), b"VICTIM_DB_BYTES");

    let real_db = root.join("real-state.db");
    fs::write(&real_db, b"REAL_DB").unwrap();
    let victim_wal = root.join("victim-wal");
    fs::write(&victim_wal, b"VICTIM_WAL_BYTES").unwrap();
    let sym_wal = root.join("real-state.db-wal");
    symlink(&victim_wal, &sym_wal).unwrap();
    assert!(
        cli::execute(&[
            "purge".to_owned(),
            "--database".to_owned(),
            real_db.to_string_lossy().into_owned(),
            "--generated-root".to_owned(),
            purge_gen.to_string_lossy().into_owned(),
            "--confirm-purge".to_owned(),
            "statememory".to_owned(),
        ])
        .is_err(),
        "05-D03b: purge must reject symlinked database -wal sidecar"
    );
    assert!(real_db.is_file());
    assert_eq!(fs::read(&victim_wal).unwrap(), b"VICTIM_WAL_BYTES");

    // 05-03 permissions & foreign launcher protection:
    let clean_prefix = root.join("perm-prefix");
    let clean_cfg = root.join("perm-cfg/config.json");
    let clean_units = root.join("perm-units");
    let bin_dir = clean_prefix.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    fs::write(bin_dir.join("statememoryd"), b"FOREIGN_TOOL").unwrap();
    assert!(
        install_statememory_with_hooks(
            &InstallOptions {
                source_binary: Some(statememoryd_bin()),
                prefix: Some(clean_prefix.clone()),
                config_path: Some(clean_cfg.clone()),
                database_path: Some(root.join("perm-db.db")),
                projects_root: Some(root.join("perm-proj")),
                generated_root: Some(root.join("perm-gen")),
                unit_dir: Some(clean_units.clone()),
                ..Default::default()
            },
            InstallFaultHooks::default(),
        )
        .is_err(),
        "install must never overwrite a foreign file at launcher path"
    );
    assert_eq!(
        fs::read(bin_dir.join("statememoryd")).unwrap(),
        b"FOREIGN_TOOL"
    );

    fs::remove_file(bin_dir.join("statememoryd")).unwrap();
    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(statememoryd_bin()),
            prefix: Some(clean_prefix.clone()),
            config_path: Some(clean_cfg.clone()),
            database_path: Some(root.join("perm-db.db")),
            projects_root: Some(root.join("perm-proj")),
            generated_root: Some(root.join("perm-gen")),
            unit_dir: Some(clean_units.clone()),
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    assert_eq!(
        fs::symlink_metadata(clean_cfg.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(
        fs::symlink_metadata(&clean_cfg)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        fs::symlink_metadata(clean_prefix.join("libexec/logiclab-statememory/statememoryd"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(
        fs::symlink_metadata(clean_units.join(SCAN_TIMER_NAME))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o644
    );
}

#[test]
fn c05_04_first_run_privacy_disclosure_and_cli_surface() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    fs::create_dir_all(&proj).unwrap();

    run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &root.join("prefix").to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--generated-root",
            &gen.to_string_lossy(),
            "--no-systemd",
        ],
        &home,
        root,
    );

    let priv_json = run_cli_json(
        &bin,
        &["privacy", "--config", &cfg.to_string_lossy()],
        &home,
        root,
    );
    assert_eq!(priv_json["first_run_notice_acknowledged"], false);
    assert_eq!(priv_json["default_profiles"], serde_json::json!(["core"]));
    assert!(priv_json["summary"].as_str().unwrap().contains("profiles"));

    let priv_text = run_cli_bin(
        &bin,
        &[
            "privacy",
            "--config",
            &cfg.to_string_lossy(),
            "--format",
            "text",
        ],
        &home,
        root,
    );
    assert!(priv_text.status.success());
    assert!(String::from_utf8_lossy(&priv_text.stdout).contains("# StateMemory privacy"));

    // Running collection without acknowledging privacy must fail closed and leave DB absent
    let fail_rec = run_cli_bin(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--observed-at",
            T0,
        ],
        &home,
        root,
    );
    assert!(!fail_rec.status.success());
    assert!(String::from_utf8_lossy(&fail_rec.stderr).contains("First-run privacy disclosure"));
    assert!(!db.exists());
}

#[test]
fn c05_05_hardware_os_only_default_collection() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    fs::create_dir_all(proj.join("secret-dev-repo")).unwrap();
    fs::write(
        proj.join("secret-dev-repo/Cargo.toml"),
        "[package]\nname=\"demo\"\n",
    )
    .unwrap();
    let gen = root.join("Generated");

    run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &root.join("prefix").to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--generated-root",
            &gen.to_string_lossy(),
            "--acknowledge-privacy",
            "--no-systemd",
        ],
        &home,
        root,
    );

    let rec = run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--observed-at",
            T0,
        ],
        &home,
        root,
    );
    assert_eq!(rec["overall_status"], "healthy");
    let v2_export: Value = serde_json::from_str(
        &fs::read_to_string(root.join("state/export/current-v2.json")).unwrap(),
    )
    .unwrap();
    let serialized = v2_export.to_string();
    assert!(!serialized.contains("secret-dev-repo"));
    assert!(v2_export["states"]["core-os"].is_array());
}

#[test]
fn c05_06_explicit_developer_consent_and_scope_expansion() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    fs::create_dir_all(proj.join("app-one")).unwrap();
    fs::write(
        proj.join("app-one/Cargo.toml"),
        "[package]\nname=\"app-one\"\n",
    )
    .unwrap();
    fs::write(proj.join("app-one/Dockerfile"), "FROM rust:latest\n").unwrap();
    let gen = root.join("Generated");

    run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &root.join("prefix").to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--generated-root",
            &gen.to_string_lossy(),
            "--acknowledge-privacy",
            "--no-systemd",
        ],
        &home,
        root,
    );
    let before_cfg = fs::read_to_string(&cfg).unwrap();

    // Expanding to Developer without --acknowledge-privacy must fail closed and preserve config.json
    let fail_setup = run_cli_bin(
        &bin,
        &[
            "setup",
            "--config",
            &cfg.to_string_lossy(),
            "--enable-developer",
        ],
        &home,
        root,
    );
    assert!(!fail_setup.status.success());
    assert!(String::from_utf8_lossy(&fail_setup.stderr).contains("--acknowledge-privacy"));
    assert_eq!(fs::read_to_string(&cfg).unwrap(), before_cfg);

    // With --acknowledge-privacy it updates consented_profiles cleanly
    let ok_setup = run_cli_json(
        &bin,
        &[
            "setup",
            "--config",
            &cfg.to_string_lossy(),
            "--enable-developer",
            "--acknowledge-privacy",
        ],
        &home,
        root,
    );
    assert_eq!(ok_setup["status"], "configured");
    assert_eq!(
        ok_setup["profiles"],
        serde_json::json!(["core", "developer"])
    );
    assert_eq!(
        ok_setup["consented_profiles"],
        serde_json::json!(["core", "developer"])
    );

    run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--observed-at",
            T0,
        ],
        &home,
        root,
    );
    let v1_export = fs::read_to_string(root.join("state/export/current-v1.json")).unwrap();
    assert!(v1_export.contains("app-one"));
    let v2_export: Value = serde_json::from_str(
        &fs::read_to_string(root.join("state/export/current-v2.json")).unwrap(),
    )
    .unwrap();
    assert!(!v2_export["states"]["developer-descriptors"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn c05_07_configurable_project_roots_and_clean_retargeting() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let proj_a = root.join("FolderA");
    let proj_b = root.join("FolderB");
    fs::create_dir_all(proj_a.join("repo-alpha")).unwrap();
    fs::write(
        proj_a.join("repo-alpha/Cargo.toml"),
        "[package]\nname=\"repo-alpha\"\n",
    )
    .unwrap();
    fs::create_dir_all(proj_b.join("repo-beta")).unwrap();
    fs::write(
        proj_b.join("repo-beta/Cargo.toml"),
        "[package]\nname=\"repo-beta\"\n",
    )
    .unwrap();

    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let gen = root.join("Generated");

    run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &root.join("prefix").to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj_a.to_string_lossy(),
            "--generated-root",
            &gen.to_string_lossy(),
            "--enable-developer",
            "--acknowledge-privacy",
            "--no-systemd",
        ],
        &home,
        root,
    );
    run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--observed-at",
            T0,
        ],
        &home,
        root,
    );
    let exp_a = fs::read_to_string(root.join("state/export/current-v1.json")).unwrap();
    assert!(exp_a.contains("repo-alpha"));
    assert!(!exp_a.contains("repo-beta"));

    run_cli_json(
        &bin,
        &[
            "setup",
            "--config",
            &cfg.to_string_lossy(),
            "--projects-root",
            &proj_b.to_string_lossy(),
        ],
        &home,
        root,
    );
    run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--observed-at",
            T1,
        ],
        &home,
        root,
    );
    let exp_b = fs::read_to_string(root.join("state/export/current-v1.json")).unwrap();
    assert!(exp_b.contains("repo-beta"));
}

#[test]
fn c05_08_optional_obsidian_vault_provisioning() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let vault = root.join("ObsidianVault");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    fs::create_dir_all(&proj).unwrap();

    let res = run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &root.join("prefix").to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--vault",
            &vault.to_string_lossy(),
            "--enable-developer",
            "--acknowledge-privacy",
            "--no-systemd",
        ],
        &home,
        root,
    );
    assert_eq!(res["vault_provisioned"]["status"], "success");
    assert!(vault.join(".obsidian/app.json").is_file());
    assert!(vault.join(".obsidian/graph.json").is_file());
    assert!(vault.join("Notes").is_dir());
    assert!(vault.join("Attachments").is_dir());
    assert!(vault.join("Generated/Start Here.md").is_file());
    assert!(vault.join("Generated/Computer Map.canvas").is_file());
    assert!(vault.join("Generated/Views/StateMemory.base").is_file());
}

#[test]
fn c05_09_standalone_markdown_without_obsidian() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let vault = root.join("StandaloneVault");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    fs::create_dir_all(&proj).unwrap();

    run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &root.join("prefix").to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--vault",
            &vault.to_string_lossy(),
            "--no-obsidian",
            "--enable-developer",
            "--acknowledge-privacy",
            "--no-systemd",
        ],
        &home,
        root,
    );
    assert!(!vault.join(".obsidian").exists());
    assert!(vault.join("Generated/Start Here.md").is_file());
    assert!(vault.join("Generated/Views/StateMemory.base").is_file());
    assert!(vault.join("Generated/Computer Map.canvas").is_file());

    let verified = run_cli_json(
        &bin,
        &[
            "vault-verify",
            "--generated-root",
            &vault.join("Generated").to_string_lossy(),
        ],
        &home,
        root,
    );
    assert_eq!(verified["status"], "clean");
}

#[test]
fn c05_10_systemd_unit_installation_never_auto_activates() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let units = root.join("units");
    let proj = root.join("Projects");
    fs::create_dir_all(&proj).unwrap();

    let res = run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &prefix.to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &root.join("state/statememory.db").to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--generated-root",
            &root.join("Generated").to_string_lossy(),
            "--unit-dir",
            &units.to_string_lossy(),
            "--interval-minutes",
            "20",
        ],
        &home,
        root,
    );
    assert_eq!(res["enabled"], false);
    assert_eq!(res["started"], false);

    let obs = fs::read_to_string(units.join(OBSERVER_SERVICE_NAME)).unwrap();
    let scan = fs::read_to_string(units.join(SCAN_SERVICE_NAME)).unwrap();
    let timer = fs::read_to_string(units.join(SCAN_TIMER_NAME)).unwrap();
    assert!(obs.contains("observe --config"));
    assert!(scan.contains("reconcile --config"));
    assert!(timer.contains("OnUnitInactiveSec=20min"));
    assert!(!obs.contains("systemctl"));
}

#[test]
fn c05_11_service_status_start_stop_restart_and_dry_run() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let units = root.join("units");
    let log_file = root.join("systemctl-invocations.log");
    let mock_systemctl = root.join("mock-systemctl");
    let rt_dir = root.join("rt");
    fs::create_dir_all(&rt_dir).unwrap();
    fs::set_permissions(&rt_dir, fs::Permissions::from_mode(0o700)).unwrap();

    // Fail before units exist
    assert!(manage_service(
        ServiceAction::Start,
        &ServiceOptions {
            unit_dir: Some(units.clone()),
            systemctl_path: Some(mock_systemctl.clone()),
            ..Default::default()
        }
    )
    .is_err());

    fs::create_dir_all(&units).unwrap();
    install_user_units(&statememoryd_bin(), &units, 15, false).unwrap();

    // Standalone status when systemctl is absent reports cleanly without error
    let standalone_status = manage_service(
        ServiceAction::Status,
        &ServiceOptions {
            unit_dir: Some(units.clone()),
            systemctl_path: Some(root.join("missing-systemctl")),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(standalone_status["systemd_available"], false);
    assert_eq!(standalone_status["units_installed"], true);

    // Dry-run returns planned commands without creating log_file
    let dry = manage_service(
        ServiceAction::Start,
        &ServiceOptions {
            unit_dir: Some(units.clone()),
            systemctl_path: Some(mock_systemctl.clone()),
            dry_run: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(dry["dry_run"], true);
    assert!(!log_file.exists());

    // Write deterministic synthetic mock systemctl
    let mock_script = format!(
        "#!/bin/sh\necho \"$*\" >> \"{}\"\nif [ \"$1\" = \"--user\" ] && [ \"$2\" = \"is-enabled\" ]; then echo \"enabled\"; exit 0; fi\nif [ \"$1\" = \"--user\" ] && [ \"$2\" = \"is-active\" ]; then echo \"active\"; exit 0; fi\nexit 0\n",
        log_file.display()
    );
    fs::write(&mock_systemctl, mock_script).unwrap();
    fs::set_permissions(&mock_systemctl, fs::Permissions::from_mode(0o700)).unwrap();

    // Start live ControlServer so status reflects resident_control
    let sock_path = rt_dir.join("control.sock");
    let paused = Arc::new(AtomicBool::new(false));
    let mut ctrl = ControlServer::new(sock_path.clone(), Arc::clone(&paused));
    ctrl.start().unwrap();

    for action in [
        ServiceAction::Enable,
        ServiceAction::Start,
        ServiceAction::Restart,
        ServiceAction::Status,
        ServiceAction::Stop,
        ServiceAction::Disable,
    ] {
        let out = manage_service(
            action,
            &ServiceOptions {
                unit_dir: Some(units.clone()),
                runtime_dir: Some(rt_dir.clone()),
                systemctl_path: Some(mock_systemctl.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        if action == ServiceAction::Status {
            assert_eq!(out["systemd_available"], true);
            assert_eq!(out["units"]["observer"]["active"], "active");
            assert_eq!(out["resident_control"]["paused"], false);
        } else {
            assert_eq!(out["status"], "ok");
        }
    }
    ctrl.close();

    let recorded = fs::read_to_string(&log_file).unwrap();
    assert!(recorded.contains("--user enable"));
    assert!(recorded.contains("--user start"));
    assert!(recorded.contains("--user restart"));
    assert!(recorded.contains("--user stop"));
    assert!(recorded.contains("--user disable"));
}

#[test]
fn c05_12_idempotent_repeated_install_without_duplication() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let units = root.join("units");
    fs::create_dir_all(&proj).unwrap();

    run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &prefix.to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--generated-root",
            &gen.to_string_lossy(),
            "--unit-dir",
            &units.to_string_lossy(),
            "--enable-developer",
            "--acknowledge-privacy",
            "--init-db",
        ],
        &home,
        root,
    );
    record_event(
        &db,
        NewEvent {
            occurred_at: T0,
            recorded_at: T0,
            event_type: "core_boot",
            category: "system",
            subject: "host:os",
            source: "core",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&serde_json::json!({"ok": true})),
            details: None,
            event_key: Some("idempotent-ev-1"),
        },
    )
    .unwrap();
    let cfg_bytes_before = fs::read(&cfg).unwrap();

    let repeat = run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &prefix.to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--unit-dir",
            &units.to_string_lossy(),
        ],
        &home,
        root,
    );
    assert_eq!(repeat["binary_action"], "unchanged");
    assert_eq!(
        repeat["systemd_units"]["unchanged"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(fs::read(&cfg).unwrap(), cfg_bytes_before);
    assert_eq!(fs::read_dir(&units).unwrap().count(), 3);
}

#[test]
fn c05_13_upgrade_and_rollback_preserves_history_and_config() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    let bin_v2 = root.join("statememoryd-v2");
    write_wrapper_executable(&bin_v1, "v1-release");
    write_wrapper_executable(&bin_v2, "v2-release");
    let sha_v1 = sha256_path(&bin_v1);
    let sha_v2 = sha256_path(&bin_v2);
    assert_ne!(sha_v1, sha_v2);

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let units = root.join("units");
    fs::create_dir_all(&proj).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(db.clone()),
            projects_root: Some(proj.clone()),
            generated_root: Some(gen.clone()),
            unit_dir: Some(units.clone()),
            interval_minutes: 10,
            enable_developer: true,
            acknowledge_privacy: true,
            init_db: true,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    record_v2_event(
        &db,
        NewV2Event {
            occurred_at: T0,
            recorded_at: T0,
            event_type: "project_discovered",
            category: "developer",
            subject: "app",
            source: "test",
            confidence: "high",
            before_state: None,
            after_state: Some(&serde_json::json!({"name": "app"})),
            details: None,
        },
    )
    .unwrap();
    statememory::v2_storage::put_v2_state(
        &db,
        "developer_project",
        "app",
        T0,
        &serde_json::json!({"name": "app"}),
    )
    .unwrap();
    let states_before = list_all_v2_states(&db).unwrap();
    let cfg_before = fs::read(&cfg).unwrap();

    let up = install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v2.clone()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            unit_dir: Some(units.clone()),
            interval_minutes: 30,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    assert_eq!(up["binary_action"], "upgraded");
    assert_eq!(up["rollback_available"], true);
    let installed_bin = prefix.join("libexec/logiclab-statememory/statememoryd");
    assert_eq!(sha256_path(&installed_bin), sha_v2);
    assert!(fs::read_to_string(units.join(SCAN_TIMER_NAME))
        .unwrap()
        .contains("30min"));

    let rb = rollback_statememory(Some(&prefix), Some(&units), None).unwrap();
    assert_eq!(rb["status"], "rolled_back");
    assert_eq!(rb["restored_sha256"], sha_v1);
    assert_eq!(sha256_path(&installed_bin), sha_v1);
    assert!(fs::read_to_string(units.join(SCAN_TIMER_NAME))
        .unwrap()
        .contains("10min"));
    assert_eq!(list_all_v2_states(&db).unwrap(), states_before);
    assert_eq!(fs::read(&cfg).unwrap(), cfg_before);
}

#[test]
fn c05_14_interrupted_and_failed_install_recovery() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    let bin_v2 = root.join("statememoryd-v2");
    write_wrapper_executable(&bin_v1, "v1");
    write_wrapper_executable(&bin_v2, "v2");
    let sha_v1 = sha256_path(&bin_v1);

    // 1. Fresh install mid-stage failure cleans up staging dir without creating binary/config
    let fresh_prefix = root.join("fresh-prefix");
    let fresh_cfg = root.join("fresh-cfg.json");
    let fresh_units = root.join("fresh-units");
    let libexec_dir = fresh_prefix.join("libexec/logiclab-statememory");
    fs::create_dir_all(libexec_dir.join(".statememory-install-stage-stale")).unwrap();

    assert!(install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(fresh_prefix.clone()),
            config_path: Some(fresh_cfg.clone()),
            database_path: Some(root.join("fresh.db")),
            projects_root: Some(root.join("fresh-proj")),
            generated_root: Some(root.join("fresh-gen")),
            unit_dir: Some(fresh_units.clone()),
            ..Default::default()
        },
        InstallFaultHooks {
            fail_mid_stage: true,
            ..Default::default()
        },
    )
    .is_err());
    assert!(!libexec_dir.join("statememoryd").exists());
    assert!(!fresh_cfg.exists());
    assert!(!fs::read_dir(&libexec_dir).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".statememory-install-stage-")));

    // 2. Fresh install post-install verify failure cleans up binary, launcher, units, fresh config
    assert!(install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(fresh_prefix.clone()),
            config_path: Some(fresh_cfg.clone()),
            database_path: Some(root.join("fresh.db")),
            projects_root: Some(root.join("fresh-proj")),
            generated_root: Some(root.join("fresh-gen")),
            unit_dir: Some(fresh_units.clone()),
            ..Default::default()
        },
        InstallFaultHooks {
            fail_verify_after_install: true,
            ..Default::default()
        },
    )
    .is_err());
    assert!(!libexec_dir.join("statememoryd").exists());
    assert!(!fresh_prefix.join("bin/statememoryd").exists());
    assert!(!fresh_units.join(OBSERVER_SERVICE_NAME).exists());
    assert!(!fresh_cfg.exists());

    // 3. Upgrade failure automatically rolls back to v1 cleanly
    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(fresh_prefix.clone()),
            config_path: Some(fresh_cfg.clone()),
            database_path: Some(root.join("fresh.db")),
            projects_root: Some(root.join("fresh-proj")),
            generated_root: Some(root.join("fresh-gen")),
            unit_dir: Some(fresh_units.clone()),
            interval_minutes: 15,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();

    for hooks in [
        InstallFaultHooks {
            fail_unit_write: true,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_verify_after_install: true,
            ..Default::default()
        },
    ] {
        let err = install_statememory_with_hooks(
            &InstallOptions {
                source_binary: Some(bin_v2.clone()),
                prefix: Some(fresh_prefix.clone()),
                config_path: Some(fresh_cfg.clone()),
                unit_dir: Some(fresh_units.clone()),
                interval_minutes: 45,
                ..Default::default()
            },
            hooks,
        )
        .unwrap_err();
        assert!(err.to_string().contains("automatic rollback restored"));
        assert_eq!(sha256_path(&libexec_dir.join("statememoryd")), sha_v1);
        assert!(fs::read_to_string(fresh_units.join(SCAN_TIMER_NAME))
            .unwrap()
            .contains("15min"));
    }
}

#[test]
fn c05_15_default_uninstall_preserves_history_and_config() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let units = root.join("units");
    fs::create_dir_all(&proj).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(statememoryd_bin()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(db.clone()),
            projects_root: Some(proj.clone()),
            generated_root: Some(gen.clone()),
            unit_dir: Some(units.clone()),
            enable_developer: true,
            acknowledge_privacy: true,
            init_db: true,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    record_event(
        &db,
        NewEvent {
            occurred_at: T0,
            recorded_at: T0,
            event_type: "core_boot",
            category: "system",
            subject: "host:os",
            source: "core",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&serde_json::json!({"ok": true})),
            details: None,
            event_key: Some("uninstall-ev-1"),
        },
    )
    .unwrap();
    fs::create_dir_all(&gen).unwrap();
    fs::write(gen.join("HumanNote.md"), "# Human Note\n").unwrap();

    // Holding ResidentLock blocks uninstall with clear instruction
    let lock = acquire_resident_lock(&db).unwrap();
    assert!(uninstall_statememory(&UninstallOptions {
        prefix: Some(prefix.clone()),
        config_path: Some(cfg.clone()),
        database_path: Some(db.clone()),
        generated_root: Some(gen.clone()),
        unit_dir: Some(units.clone()),
        ..Default::default()
    })
    .is_err());
    drop(lock);

    let res = uninstall_statememory(&UninstallOptions {
        prefix: Some(prefix.clone()),
        config_path: Some(cfg.clone()),
        database_path: Some(db.clone()),
        generated_root: Some(gen.clone()),
        unit_dir: Some(units.clone()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(res["status"], "uninstalled");
    assert_eq!(res["history_preserved"], true);
    assert_eq!(res["config_preserved"], true);
    assert!(!prefix
        .join("libexec/logiclab-statememory/statememoryd")
        .exists());
    assert!(!prefix.join("bin/statememoryd").symlink_metadata().is_ok());
    assert!(!units.join(OBSERVER_SERVICE_NAME).exists());
    assert!(db.is_file());
    assert!(cfg.is_file());
    assert!(gen.join("HumanNote.md").is_file());

    // Reinstall reconnects cleanly to existing history
    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(statememoryd_bin()),
            prefix: Some(prefix),
            config_path: Some(cfg),
            database_path: Some(db.clone()),
            projects_root: Some(proj),
            generated_root: Some(gen),
            unit_dir: Some(units),
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    let count: i64 = rusqlite::Connection::open(&db)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn c05_16_destructive_uninstall_requires_explicit_authorization() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let units = root.join("units");
    fs::create_dir_all(&proj).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(statememoryd_bin()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(db.clone()),
            projects_root: Some(proj),
            generated_root: Some(gen.clone()),
            unit_dir: Some(units.clone()),
            enable_developer: true,
            acknowledge_privacy: true,
            init_db: true,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();

    publish_manifest_file(
        &gen,
        Path::new("ManagedNote.md"),
        b"---\nsm_generated: true\n---\n# Generated\n",
        "note:managed",
        "core",
        T0,
    )
    .unwrap();
    fs::write(gen.join("UnmanifestedHuman.md"), "# Human Note\n").unwrap();

    // Missing or wrong token fails closed before touching binary, units, DB, or config
    for wrong in [None, Some("wrong-token".to_owned())] {
        assert!(uninstall_statememory(&UninstallOptions {
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(db.clone()),
            generated_root: Some(gen.clone()),
            unit_dir: Some(units.clone()),
            purge_data: true,
            remove_config: true,
            confirm_destructive: wrong,
            ..Default::default()
        })
        .is_err());
        assert!(prefix
            .join("libexec/logiclab-statememory/statememoryd")
            .is_file());
        assert!(db.is_file());
        assert!(cfg.is_file());
    }

    // Valid token removes DB, config, and manifest-owned notes while preserving human notes
    let purged = uninstall_statememory(&UninstallOptions {
        prefix: Some(prefix.clone()),
        config_path: Some(cfg.clone()),
        database_path: Some(db.clone()),
        generated_root: Some(gen.clone()),
        unit_dir: Some(units.clone()),
        purge_data: true,
        remove_config: true,
        confirm_destructive: Some(DESTRUCTIVE_UNINSTALL_TOKEN.to_owned()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(purged["status"], "uninstalled");
    assert_eq!(purged["history_preserved"], false);
    assert_eq!(purged["config_preserved"], false);
    assert!(!db.exists());
    assert!(!cfg.exists());
    assert!(!gen.join("ManagedNote.md").exists());
    assert!(gen.join("UnmanifestedHuman.md").is_file());
    fs::remove_file(gen.join("UnmanifestedHuman.md")).unwrap();
    uninstall_statememory(&UninstallOptions {
        prefix: Some(prefix),
        config_path: Some(cfg),
        database_path: Some(db),
        generated_root: Some(gen.clone()),
        unit_dir: Some(units),
        purge_data: true,
        remove_config: true,
        confirm_destructive: Some(DESTRUCTIVE_UNINSTALL_TOKEN.to_owned()),
        ..Default::default()
    })
    .unwrap();
    assert!(!gen.join(MANIFEST_FILENAME).exists());
}

#[test]
fn c05_17_end_to_end_seven_step_developer_journey() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let repo_dir = proj.join("journey-app");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::write(
        repo_dir.join("Cargo.toml"),
        "[package]\nname=\"journey-app\"\n",
    )
    .unwrap();
    let vault = root.join("Vault");
    let units = root.join("units");

    // Step 1: Install StateMemory
    let installed = run_cli_json(
        &bin,
        &[
            "install",
            "--prefix",
            &prefix.to_string_lossy(),
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--vault",
            &vault.to_string_lossy(),
            "--unit-dir",
            &units.to_string_lossy(),
            "--no-obsidian",
        ],
        &home,
        root,
    );
    assert_eq!(installed["status"], "installed");

    // Step 2: Review privacy settings
    let priv_out = run_cli_json(
        &bin,
        &["privacy", "--config", &cfg.to_string_lossy()],
        &home,
        root,
    );
    assert_eq!(priv_out["first_run_notice_acknowledged"], false);

    // Steps 3 & 4: Select Developer Edition functionality and approved project folder
    let setup_out = run_cli_json(
        &bin,
        &[
            "setup",
            "--config",
            &cfg.to_string_lossy(),
            "--enable-developer",
            "--projects-root",
            &proj.to_string_lossy(),
            "--vault",
            &vault.to_string_lossy(),
            "--no-obsidian",
            "--acknowledge-privacy",
        ],
        &home,
        root,
    );
    assert_eq!(setup_out["first_run_notice_acknowledged"], true);

    // Step 5: Service status & standalone initial reconcile
    let svc = run_cli_json(
        &bin,
        &["service", "status", "--unit-dir", &units.to_string_lossy()],
        &home,
        root,
    );
    assert_eq!(svc["units_installed"], true);
    run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--observed-at",
            T0,
        ],
        &home,
        root,
    );

    // Step 6: Create first known-good checkpoint
    initialize_v2_extension(&db).unwrap();
    let ckpt = record_project_checkpoint(
        &db,
        ProjectCheckpointRequest {
            project_id: "journey-app",
            observed_at: T0,
            success_source: CheckpointSuccessSource::BuildAndTestsPassed,
        },
    )
    .unwrap();
    assert!(!ckpt.checkpoint_id.is_empty());
    assert!(!list_project_checkpoints(&db, "journey-app", 5)
        .unwrap()
        .0
        .is_empty());

    // Step 7: View changes & diagnostic information in human-readable text format
    fs::write(repo_dir.join("Cargo.lock"), "# modified\n").unwrap();
    run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--observed-at",
            T1,
        ],
        &home,
        root,
    );
    run_cli_json(
        &bin,
        &[
            "project-outcome",
            "--config",
            &cfg.to_string_lossy(),
            "--project",
            "journey-app",
            "--kind",
            "tests",
            "--status",
            "failed",
            "--source",
            "cargo-test",
            "--observed-at",
            T1,
        ],
        &home,
        root,
    );
    let diag = run_cli_bin(
        &bin,
        &[
            "project-diagnose",
            "--config",
            &cfg.to_string_lossy(),
            "--project",
            "journey-app",
            "--format",
            "text",
        ],
        &home,
        root,
    );
    assert!(diag.status.success());
    let diag_text = String::from_utf8_lossy(&diag.stdout);
    assert!(diag_text.contains("journey-app"));
    assert!(diag_text.contains("causation: not-inferred"));
}

#[test]
fn c05_18_offline_standalone_execution_without_network() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = statememoryd_bin();

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let units = root.join("units");
    fs::create_dir_all(&proj).unwrap();

    for args in [
        vec![
            "install".to_owned(),
            "--prefix".to_owned(),
            prefix.to_string_lossy().into_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            db.to_string_lossy().into_owned(),
            "--projects-root".to_owned(),
            proj.to_string_lossy().into_owned(),
            "--generated-root".to_owned(),
            gen.to_string_lossy().into_owned(),
            "--unit-dir".to_owned(),
            units.to_string_lossy().into_owned(),
            "--enable-developer".to_owned(),
            "--acknowledge-privacy".to_owned(),
            "--init-db".to_owned(),
        ],
        vec![
            "reconcile".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--observed-at".to_owned(),
            T0.to_owned(),
        ],
        vec![
            "doctor".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
        ],
        vec![
            "uninstall".to_owned(),
            "--prefix".to_owned(),
            prefix.to_string_lossy().into_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--unit-dir".to_owned(),
            units.to_string_lossy().into_owned(),
        ],
    ] {
        let mut cmd = Command::new(&bin);
        cmd.args(&args)
            .env("HOME", &home)
            .env("XDG_STATE_HOME", root.join("xdg-state"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1");
        unsafe {
            cmd.pre_exec(|| deny_network());
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "offline seccomp command {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn c05_19_production_isolation_across_all_install_commands() {
    std::env::set_var("STATEMEMORY_DEV", "1");
    std::env::set_var("STATEMEMORY_ISOLATED", "1");
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());

    let prod_prefix = home.join(".local");
    let prod_cfg = home.join(".config/logiclab/statememory/config.json");
    let prod_db = home.join(".local/state/logiclab/statememory/statememory.db");
    let prod_units = home.join(".config/systemd/user");
    let prod_vault = home.join("Knowledge/LogicLab");

    let safe_cfg = root.join("safe-cfg.json");
    let safe_db = root.join("safe.db");
    let safe_units = root.join("safe-units");

    assert!(install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(statememoryd_bin()),
            prefix: Some(prod_prefix.clone()),
            config_path: Some(safe_cfg.clone()),
            database_path: Some(safe_db.clone()),
            unit_dir: Some(safe_units.clone()),
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .is_err());

    assert!(install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(statememoryd_bin()),
            prefix: Some(root.join("safe-prefix")),
            config_path: Some(prod_cfg.clone()),
            database_path: Some(safe_db.clone()),
            unit_dir: Some(safe_units.clone()),
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .is_err());

    assert!(cli::execute(&[
        "setup".into(),
        "--config".into(),
        prod_cfg.to_string_lossy().into_owned(),
    ])
    .is_err());

    assert!(cli::execute(&[
        "service".into(),
        "status".into(),
        "--unit-dir".into(),
        prod_units.to_string_lossy().into_owned(),
    ])
    .is_err());

    assert!(cli::execute(&[
        "vault-init".into(),
        "--vault".into(),
        prod_vault.to_string_lossy().into_owned(),
    ])
    .is_err());

    assert!(cli::execute(&[
        "systemd-install".into(),
        "--executable".into(),
        statememoryd_bin().to_string_lossy().into_owned(),
        "--unit-dir".into(),
        prod_units.to_string_lossy().into_owned(),
    ])
    .is_err());

    assert!(rollback_statememory(Some(&prod_prefix), Some(&safe_units), None).is_err());

    assert!(uninstall_statememory(&UninstallOptions {
        prefix: Some(root.join("safe-prefix")),
        config_path: Some(safe_cfg),
        database_path: Some(prod_db),
        unit_dir: Some(safe_units),
        ..Default::default()
    })
    .is_err());
}

#[test]
fn c05_f01_01_failed_same_binary_reinstall_preserves_units_launcher_config_and_db() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    write_wrapper_executable(&bin_v1, "f01-v1");
    let sha_v1 = sha256_path(&bin_v1);

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let units = root.join("units");
    fs::create_dir_all(&proj).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(db.clone()),
            projects_root: Some(proj.clone()),
            generated_root: Some(gen.clone()),
            unit_dir: Some(units.clone()),
            interval_minutes: 15,
            enable_developer: true,
            acknowledge_privacy: true,
            init_db: true,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();

    record_v2_event(
        &db,
        NewV2Event {
            occurred_at: T0,
            recorded_at: T0,
            event_type: "project_discovered",
            category: "developer",
            subject: "app",
            source: "test",
            confidence: "high",
            before_state: None,
            after_state: Some(&serde_json::json!({"name": "app"})),
            details: None,
        },
    )
    .unwrap();
    statememory::v2_storage::put_v2_state(
        &db,
        "developer_project",
        "app",
        T0,
        &serde_json::json!({"name": "app"}),
    )
    .unwrap();

    let foreign_unit = units.join("foreign.service");
    fs::write(&foreign_unit, b"[Unit]\nDescription=Foreign Unit\n").unwrap();

    let installed_bin = prefix.join("libexec/logiclab-statememory/statememoryd");
    let launcher = prefix.join("bin/statememoryd");
    let obs_before = fs::read(units.join(OBSERVER_SERVICE_NAME)).unwrap();
    let scan_before = fs::read(units.join(SCAN_SERVICE_NAME)).unwrap();
    let timer_before = fs::read(units.join(SCAN_TIMER_NAME)).unwrap();
    let cfg_before = fs::read(&cfg).unwrap();
    let states_before = list_all_v2_states(&db).unwrap();

    // Failing same-binary reinstall BEFORE unit writes and AFTER unit writes (post-install verify fault)
    // must preserve existing binary, launcher, all 3 units, foreign unit, config, and DB history.
    for hooks in [
        InstallFaultHooks {
            fail_unit_write: true,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_verify_after_install: true,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_after_config_write: true,
            ..Default::default()
        },
    ] {
        let interval = if hooks.fail_unit_write { 15 } else { 45 };
        let err = install_statememory_with_hooks(
            &InstallOptions {
                source_binary: Some(bin_v1.clone()),
                prefix: Some(prefix.clone()),
                config_path: Some(cfg.clone()),
                projects_root: Some(root.join("OtherProjects")),
                unit_dir: Some(units.clone()),
                interval_minutes: interval,
                ..Default::default()
            },
            hooks,
        )
        .unwrap_err();
        assert!(!err.to_string().is_empty());

        assert_eq!(sha256_path(&installed_bin), sha_v1);
        assert_eq!(
            fs::read_link(&launcher).unwrap(),
            Path::new("../libexec/logiclab-statememory/statememoryd")
        );
        assert_eq!(
            fs::read(units.join(OBSERVER_SERVICE_NAME)).unwrap(),
            obs_before,
            "observer unit must be preserved on failed same-binary reinstall"
        );
        assert_eq!(
            fs::read(units.join(SCAN_SERVICE_NAME)).unwrap(),
            scan_before
        );
        assert_eq!(fs::read(units.join(SCAN_TIMER_NAME)).unwrap(), timer_before);
        assert_eq!(
            fs::read(&foreign_unit).unwrap(),
            b"[Unit]\nDescription=Foreign Unit\n"
        );
        assert_eq!(fs::read(&cfg).unwrap(), cfg_before);
        assert_eq!(list_all_v2_states(&db).unwrap(), states_before);
    }
}

#[test]
fn c05_f01_02_failed_upgrade_reverts_config_and_restores_unit_presence() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    let bin_v2 = root.join("statememoryd-v2");
    write_wrapper_executable(&bin_v1, "f01-cfg-v1");
    write_wrapper_executable(&bin_v2, "f01-cfg-v2");
    let sha_v1 = sha256_path(&bin_v1);

    // Part A: Failed upgrade with config mutation must restore prior config atomically.
    let prefix = root.join("prefix-a");
    let cfg = root.join("cfg-a/config.json");
    let proj_initial = root.join("ProjectsA1");
    let proj_failed = root.join("ProjectsA2");
    let units = root.join("units-a");
    fs::create_dir_all(&proj_initial).unwrap();
    fs::create_dir_all(&proj_failed).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(root.join("state-a/statememory.db")),
            projects_root: Some(proj_initial),
            generated_root: Some(root.join("gen-a")),
            unit_dir: Some(units.clone()),
            interval_minutes: 15,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    let cfg_before = fs::read(&cfg).unwrap();
    let parsed_before: Value = serde_json::from_slice(&cfg_before).unwrap();
    assert_eq!(parsed_before["first_run_notice_acknowledged"], false);

    for hooks in [
        InstallFaultHooks {
            fail_unit_write: true,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_verify_after_install: true,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_after_config_write: true,
            ..Default::default()
        },
    ] {
        assert!(install_statememory_with_hooks(
            &InstallOptions {
                source_binary: Some(bin_v2.clone()),
                prefix: Some(prefix.clone()),
                config_path: Some(cfg.clone()),
                projects_root: Some(proj_failed.clone()),
                unit_dir: Some(units.clone()),
                interval_minutes: 45,
                enable_developer: true,
                acknowledge_privacy: true,
                ..Default::default()
            },
            hooks,
        )
        .is_err());
        assert_eq!(
            fs::read(&cfg).unwrap(),
            cfg_before,
            "failed upgrade must never retain mutated config"
        );
        assert_eq!(
            sha256_path(&prefix.join("libexec/logiclab-statememory/statememoryd")),
            sha_v1
        );
        assert!(fs::read_to_string(units.join(SCAN_TIMER_NAME))
            .unwrap()
            .contains("15min"));
    }

    // Part B: Upgrade from --no-systemd (absent units) to systemd-enabled failing post-unit write
    // must remove the newly created units so prior unit absence is restored accurately.
    let prefix_b = root.join("prefix-b");
    let cfg_b = root.join("cfg-b/config.json");
    let units_b = root.join("units-b");
    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1),
            prefix: Some(prefix_b.clone()),
            config_path: Some(cfg_b.clone()),
            database_path: Some(root.join("state-b/statememory.db")),
            projects_root: Some(root.join("ProjectsB")),
            generated_root: Some(root.join("gen-b")),
            unit_dir: Some(units_b.clone()),
            no_systemd: true,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    assert!(!units_b.exists());

    assert!(install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v2),
            prefix: Some(prefix_b.clone()),
            config_path: Some(cfg_b),
            unit_dir: Some(units_b.clone()),
            interval_minutes: 25,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_verify_after_install: true,
            ..Default::default()
        },
    )
    .is_err());
    assert!(!units_b.join(OBSERVER_SERVICE_NAME).exists());
    assert!(!units_b.join(SCAN_SERVICE_NAME).exists());
    assert!(!units_b.join(SCAN_TIMER_NAME).exists());
}

#[test]
fn c05_f01_04_rollback_validates_all_artifacts_before_mutating_and_uses_safe_staging() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    let bin_v2 = root.join("statememoryd-v2");
    write_wrapper_executable(&bin_v1, "rb-v1");
    write_wrapper_executable(&bin_v2, "rb-v2");
    let sha_v2 = sha256_path(&bin_v2);

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let units = root.join("units");
    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(root.join("state/statememory.db")),
            projects_root: Some(root.join("Projects")),
            generated_root: Some(root.join("Generated")),
            unit_dir: Some(units.clone()),
            interval_minutes: 12,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v2.clone()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            unit_dir: Some(units.clone()),
            interval_minutes: 33,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();

    // Part A: Corrupt rollback unit backup -> rollback must fail WITHOUT overwriting v2 binary.
    let rb_unit = prefix
        .join("libexec/logiclab-statememory/.rollback/units")
        .join(SCAN_TIMER_NAME);
    fs::write(&rb_unit, b"corrupted-unit-backup").unwrap();
    let installed_bin = prefix.join("libexec/logiclab-statememory/statememoryd");
    assert!(rollback_statememory(Some(&prefix), Some(&units), None).is_err());
    assert_eq!(
        sha256_path(&installed_bin),
        sha_v2,
        "rollback must validate unit backups before overwriting installed binary"
    );
    assert!(fs::read_to_string(units.join(SCAN_TIMER_NAME))
        .unwrap()
        .contains("33min"));

    // Part B: Preexisting symlink at .rollback/units/<unit> must never be followed during snapshot write.
    let prefix_sym = root.join("prefix-sym");
    let cfg_sym = root.join("cfg-sym/config.json");
    let units_sym = root.join("units-sym");
    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(prefix_sym.clone()),
            config_path: Some(cfg_sym.clone()),
            database_path: Some(root.join("state-sym/statememory.db")),
            projects_root: Some(root.join("ProjectsSym")),
            generated_root: Some(root.join("GeneratedSym")),
            unit_dir: Some(units_sym.clone()),
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    let outside_victim = root.join("outside-victim.txt");
    fs::write(&outside_victim, b"do-not-overwrite").unwrap();
    let rb_units_dir = prefix_sym.join("libexec/logiclab-statememory/.rollback/units");
    fs::create_dir_all(&rb_units_dir).unwrap();
    symlink(&outside_victim, rb_units_dir.join(OBSERVER_SERVICE_NAME)).unwrap();
    assert!(install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v2),
            prefix: Some(prefix_sym),
            config_path: Some(cfg_sym),
            unit_dir: Some(units_sym),
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .is_err());
    assert_eq!(
        fs::read(&outside_victim).unwrap(),
        b"do-not-overwrite",
        "rollback unit backup must refuse symlink destination without overwriting target"
    );

    // Part C: Fresh-install failure must never delete preexisting units or foreign units.
    let prefix_fresh = root.join("prefix-fresh");
    let units_fresh = root.join("units-fresh");
    fs::create_dir_all(&units_fresh).unwrap();
    fs::write(
        units_fresh.join(OBSERVER_SERVICE_NAME),
        b"preexisting-observer-unit",
    )
    .unwrap();
    fs::write(units_fresh.join("foreign.service"), b"foreign-unit").unwrap();
    assert!(install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1),
            prefix: Some(prefix_fresh),
            config_path: Some(root.join("cfg-fresh/config.json")),
            database_path: Some(root.join("state-fresh/statememory.db")),
            projects_root: Some(root.join("ProjectsFresh")),
            generated_root: Some(root.join("GeneratedFresh")),
            unit_dir: Some(units_fresh.clone()),
            ..Default::default()
        },
        InstallFaultHooks {
            fail_unit_write: true,
            ..Default::default()
        },
    )
    .is_err());
    assert_eq!(
        fs::read(units_fresh.join(OBSERVER_SERVICE_NAME)).unwrap(),
        b"preexisting-observer-unit"
    );
    assert_eq!(
        fs::read(units_fresh.join("foreign.service")).unwrap(),
        b"foreign-unit"
    );
}

#[test]
fn c05_f01_06_destructive_uninstall_dry_run_enumerates_generated_files() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let vault = root.join("Vault");
    let units = root.join("units");
    fs::create_dir_all(&proj).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(statememoryd_bin()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(db.clone()),
            projects_root: Some(proj),
            vault_root: Some(vault.clone()),
            no_obsidian: true,
            unit_dir: Some(units.clone()),
            enable_developer: true,
            acknowledge_privacy: true,
            init_db: true,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();

    let generated_root = vault.join("Generated");
    let human_generated_note = generated_root.join("human-note.md");
    fs::write(&human_generated_note, b"# Human Note Inside Generated\n").unwrap();

    let dry = uninstall_statememory(&UninstallOptions {
        prefix: Some(prefix.clone()),
        config_path: Some(cfg.clone()),
        database_path: Some(db.clone()),
        generated_root: Some(generated_root.clone()),
        unit_dir: Some(units),
        purge_data: true,
        remove_config: true,
        confirm_destructive: Some(DESTRUCTIVE_UNINSTALL_TOKEN.to_owned()),
        dry_run: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(dry["dry_run"], true);
    let removed = dry["removed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>();
    let preserved = dry["preserved"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>();

    assert!(
        removed.contains(
            &generated_root
                .join("Start Here.md")
                .to_string_lossy()
                .as_ref()
        ),
        "destructive dry-run must enumerate managed generated files in removed: {removed:?}"
    );
    assert!(
        preserved.contains(&human_generated_note.to_string_lossy().as_ref()),
        "destructive dry-run must enumerate human notes in preserved: {preserved:?}"
    );
    assert!(generated_root.join("Start Here.md").is_file());
    assert!(human_generated_note.is_file());
    assert!(db.is_file());
    assert!(cfg.is_file());
}

#[test]
fn c05_f01_03_manual_rollback_preserves_deliberate_privacy_revocation() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let cli_bin = statememoryd_bin();

    let bin_v1 = root.join("statememoryd-v1");
    let bin_v2 = root.join("statememoryd-v2");
    write_wrapper_executable(&bin_v1, "priv-v1");
    write_wrapper_executable(&bin_v2, "priv-v2");
    let sha_v1 = sha256_path(&bin_v1);

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let units = root.join("units");
    fs::create_dir_all(&proj).unwrap();

    // 1. Install v1 with developer consent enabled, then upgrade to v2.
    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(db.clone()),
            projects_root: Some(proj.clone()),
            generated_root: Some(gen.clone()),
            unit_dir: Some(units.clone()),
            interval_minutes: 15,
            enable_developer: true,
            acknowledge_privacy: true,
            init_db: true,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v2),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            unit_dir: Some(units.clone()),
            interval_minutes: 30,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();

    // 2. User deliberately revokes developer collection via setup --profiles core.
    let revoked = run_cli_json(
        &cli_bin,
        &[
            "setup",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--projects-root",
            &proj.to_string_lossy(),
            "--generated-root",
            &gen.to_string_lossy(),
            "--profile",
            "core",
            "--acknowledge-privacy",
        ],
        &home,
        root,
    );
    assert_eq!(revoked["profiles"], serde_json::json!(["core"]));
    let cfg_revoked_bytes = fs::read(&cfg).unwrap();

    // 3. Manual binary/unit rollback must restore v1 + 15min units WITHOUT undoing privacy revocation.
    let rb = rollback_statememory(Some(&prefix), Some(&units), None).unwrap();
    assert_eq!(rb["status"], "rolled_back");
    assert_eq!(rb["restored_sha256"], sha_v1);
    assert_eq!(rb["config_preserved"], true);
    assert_eq!(
        sha256_path(&prefix.join("libexec/logiclab-statememory/statememoryd")),
        sha_v1
    );
    assert!(fs::read_to_string(units.join(SCAN_TIMER_NAME))
        .unwrap()
        .contains("15min"));
    assert_eq!(
        fs::read(&cfg).unwrap(),
        cfg_revoked_bytes,
        "manual rollback must preserve deliberate privacy revocation"
    );
}

#[test]
fn c05_f01_05_post_publication_errors_and_truthful_partial_install_reporting() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    let bin_v2 = root.join("statememoryd-v2");
    write_wrapper_executable(&bin_v1, "postpub-v1");
    write_wrapper_executable(&bin_v2, "postpub-v2");
    let sha_v1 = sha256_path(&bin_v1);
    let sha_v2 = sha256_path(&bin_v2);

    // Part A: Fresh install failing immediately after binary publication (launcher hook)
    // cleans up published binary cleanly and preserves empty state.
    let prefix_a = root.join("prefix-a");
    let cfg_a = root.join("cfg-a/config.json");
    let units_a = root.join("units-a");
    let err_a = install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(prefix_a.clone()),
            config_path: Some(cfg_a.clone()),
            database_path: Some(root.join("state-a/statememory.db")),
            projects_root: Some(root.join("proj-a")),
            generated_root: Some(root.join("gen-a")),
            unit_dir: Some(units_a.clone()),
            ..Default::default()
        },
        InstallFaultHooks {
            fail_launcher_install: true,
            ..Default::default()
        },
    )
    .unwrap_err()
    .to_string();
    assert!(
        err_a.contains("automatic recovery complete"),
        "expected truthful clean recovery report: {err_a}"
    );
    assert!(!prefix_a
        .join("libexec/logiclab-statememory/statememoryd")
        .exists());
    assert!(!prefix_a.join("bin/statememoryd").exists());
    assert!(!cfg_a.exists());
    assert!(!units_a.exists());

    // Part B: Upgrade whose post-publication failure hits a corrupted rollback snapshot reports
    // truthful partial install state instead of claiming full rollback, while still reverting units & config.
    let prefix_b = root.join("prefix-b");
    let cfg_b = root.join("cfg-b/config.json");
    let units_b = root.join("units-b");
    let proj_b1 = root.join("proj-b1");
    let proj_b2 = root.join("proj-b2");
    fs::create_dir_all(&proj_b1).unwrap();
    fs::create_dir_all(&proj_b2).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1),
            prefix: Some(prefix_b.clone()),
            config_path: Some(cfg_b.clone()),
            database_path: Some(root.join("state-b/statememory.db")),
            projects_root: Some(proj_b1),
            generated_root: Some(root.join("gen-b")),
            unit_dir: Some(units_b.clone()),
            interval_minutes: 15,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    let cfg_b_before = fs::read(&cfg_b).unwrap();

    let err_b = install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v2),
            prefix: Some(prefix_b.clone()),
            config_path: Some(cfg_b.clone()),
            projects_root: Some(proj_b2),
            unit_dir: Some(units_b.clone()),
            interval_minutes: 45,
            enable_developer: true,
            acknowledge_privacy: true,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_after_config_write: true,
            fail_corrupt_rollback_before_recovery: true,
            ..Default::default()
        },
    )
    .unwrap_err()
    .to_string();

    assert!(
        err_b.contains("partial install state") && err_b.contains("rollback failed"),
        "must report truthful partial install state when automatic rollback fails: {err_b}"
    );
    // Binary stayed on v2 because rollback refused corrupted previous binary, while units & config still recovered cleanly!
    assert_eq!(
        sha256_path(&prefix_b.join("libexec/logiclab-statememory/statememoryd")),
        sha_v2
    );
    assert_ne!(
        sha256_path(&prefix_b.join("libexec/logiclab-statememory/statememoryd")),
        sha_v1
    );
    assert!(fs::read_to_string(units_b.join(SCAN_TIMER_NAME))
        .unwrap()
        .contains("15min"));
    assert_eq!(fs::read(&cfg_b).unwrap(), cfg_b_before);
}

#[test]
fn c05_l01_01_post_publish_dir_sync_failure_cleans_up_fresh_install() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    write_wrapper_executable(&bin_v1, "l01-fresh");

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let units = root.join("units");
    let err = install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(root.join("state/statememory.db")),
            projects_root: Some(root.join("proj")),
            generated_root: Some(root.join("gen")),
            unit_dir: Some(units.clone()),
            ..Default::default()
        },
        InstallFaultHooks {
            fail_post_publish_dir_sync: true,
            ..Default::default()
        },
    )
    .unwrap_err()
    .to_string();

    assert!(
        err.contains("automatic recovery complete"),
        "expected automatic recovery complete on post-publish dir sync failure: {err}"
    );
    assert!(
        !prefix
            .join("libexec/logiclab-statememory/statememoryd")
            .exists(),
        "A05-L01: newly published binary survived post-publish directory sync failure"
    );
    assert!(!prefix.join("bin/statememoryd").exists());
    assert!(!cfg.exists());
    assert!(!units.exists());
}

#[test]
fn c05_l01_02_post_publish_dir_sync_failure_rolls_back_upgrade_and_preserves_identity() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    let bin_v2 = root.join("statememoryd-v2");
    write_wrapper_executable(&bin_v1, "l01-upgrade-v1");
    write_wrapper_executable(&bin_v2, "l01-upgrade-v2");
    let raw_v1 = fs::read(&bin_v1).unwrap();
    let sha_v1 = sha256_path(&bin_v1);

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let units = root.join("units");
    let proj = root.join("proj");
    fs::create_dir_all(&proj).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(root.join("state/statememory.db")),
            projects_root: Some(proj.clone()),
            generated_root: Some(root.join("gen")),
            unit_dir: Some(units.clone()),
            interval_minutes: 15,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    let cfg_before = fs::read(&cfg).unwrap();
    let timer_before = fs::read_to_string(units.join(SCAN_TIMER_NAME)).unwrap();

    let err = install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v2),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            projects_root: Some(proj),
            unit_dir: Some(units.clone()),
            interval_minutes: 45,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_post_publish_dir_sync: true,
            ..Default::default()
        },
    )
    .unwrap_err()
    .to_string();

    assert!(
        err.contains("automatic recovery complete"),
        "expected automatic rollback recovery report: {err}"
    );
    let installed_bin = prefix.join("libexec/logiclab-statememory/statememoryd");
    assert_eq!(
        sha256_path(&installed_bin),
        sha_v1,
        "A05-L01: upgrade dir-sync failure failed to restore exact v1 binary identity"
    );
    assert_eq!(fs::read(&installed_bin).unwrap(), raw_v1);
    assert!(prefix.join("bin/statememoryd").is_symlink());
    assert_eq!(fs::read(&cfg).unwrap(), cfg_before);
    assert_eq!(
        fs::read_to_string(units.join(SCAN_TIMER_NAME)).unwrap(),
        timer_before
    );
}

#[test]
fn c05_l01_03_post_publish_dir_sync_failure_with_corrupt_rollback_reports_partial_install() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    let bin_v2 = root.join("statememoryd-v2");
    write_wrapper_executable(&bin_v1, "l01-corrupt-v1");
    write_wrapper_executable(&bin_v2, "l01-corrupt-v2");
    let sha_v1 = sha256_path(&bin_v1);
    let sha_v2 = sha256_path(&bin_v2);

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let units = root.join("units");
    let proj = root.join("proj");
    fs::create_dir_all(&proj).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(root.join("state/statememory.db")),
            projects_root: Some(proj.clone()),
            generated_root: Some(root.join("gen")),
            unit_dir: Some(units.clone()),
            interval_minutes: 15,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();
    let cfg_before = fs::read(&cfg).unwrap();
    let timer_before = fs::read_to_string(units.join(SCAN_TIMER_NAME)).unwrap();

    let err = install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v2),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            projects_root: Some(proj),
            unit_dir: Some(units.clone()),
            interval_minutes: 45,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_post_publish_dir_sync: true,
            fail_corrupt_rollback_before_recovery: true,
            ..Default::default()
        },
    )
    .unwrap_err()
    .to_string();

    assert!(
        err.contains("partial install state") && err.contains("rollback failed"),
        "expected truthful partial-install error without false success: {err}"
    );
    let installed_sha = sha256_path(&prefix.join("libexec/logiclab-statememory/statememoryd"));
    assert_eq!(installed_sha, sha_v2);
    assert_ne!(installed_sha, sha_v1);
    assert_eq!(fs::read(&cfg).unwrap(), cfg_before);
    assert_eq!(
        fs::read_to_string(units.join(SCAN_TIMER_NAME)).unwrap(),
        timer_before
    );
}

#[test]
fn c05_l01_04_identical_binary_reinstall_skips_post_publish_dir_sync() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin_v1 = root.join("statememoryd-v1");
    write_wrapper_executable(&bin_v1, "l01-noop");
    let sha_v1 = sha256_path(&bin_v1);

    let prefix = root.join("prefix");
    let cfg = root.join("cfg/config.json");
    let units = root.join("units");
    let proj = root.join("proj");
    fs::create_dir_all(&proj).unwrap();

    install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1.clone()),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            database_path: Some(root.join("state/statememory.db")),
            projects_root: Some(proj.clone()),
            generated_root: Some(root.join("gen")),
            unit_dir: Some(units.clone()),
            interval_minutes: 15,
            ..Default::default()
        },
        InstallFaultHooks::default(),
    )
    .unwrap();

    let report = install_statememory_with_hooks(
        &InstallOptions {
            source_binary: Some(bin_v1),
            prefix: Some(prefix.clone()),
            config_path: Some(cfg.clone()),
            projects_root: Some(proj),
            unit_dir: Some(units.clone()),
            interval_minutes: 15,
            ..Default::default()
        },
        InstallFaultHooks {
            fail_post_publish_dir_sync: true,
            ..Default::default()
        },
    )
    .unwrap();

    assert_eq!(report["status"], "installed");
    assert_eq!(report["binary_action"], "unchanged");
    assert_eq!(
        sha256_path(&prefix.join("libexec/logiclab-statememory/statememoryd")),
        sha_v1
    );
    assert!(fs::read_to_string(units.join(SCAN_TIMER_NAME))
        .unwrap()
        .contains("15min"));
}
