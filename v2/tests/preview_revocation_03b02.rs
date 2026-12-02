//! Synthetic standalone preview revocation, with no workstation collectors.
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt};
use tempfile::tempdir;
#[test]
fn standalone_toolchain_preview_rejects_changed_missing_and_malformed_policy() {
    for replacement in ["reduced", "missing", "malformed"] {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let path = root.join("policy.json");
        let mut cfg = json!({"database_path":root.join("state/state.db"),"projects_root":root.join("projects"),"generated_root":root.join("generated"),"project_metadata_path":root.join("metadata.json"),"profiles":["developer"],"first_run_notice_acknowledged":true,"consented_profiles":["developer"]});
        fs::create_dir(root.join("projects")).unwrap();
        fs::write(&path, cfg.to_string()).unwrap();
        statememory::storage::initialize_database(&root.join("state/state.db")).unwrap();
        statememory::v2_storage::initialize_v2_extension(&root.join("state/state.db")).unwrap();
        let project = root.join("projects/demo");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("mise.toml"), "[tools]\n").unwrap();
        statememory::storage::put_observed_state(
            &root.join("state/state.db"),
            "project",
            "demo",
            "2026-12-01T00:00:00Z",
            &json!({"path":project,"name":"demo"}),
        )
        .unwrap();
        cfg["profiles"] = json!([]);
        fs::write(root.join("next.json"), cfg.to_string()).unwrap();
        let action = match replacement {
            "reduced" => "/bin/cp \"$fixture/next.json\" \"$fixture/policy.json\"",
            "missing" => "/bin/rm \"$fixture/policy.json\"",
            _ => "printf 'invalid' > \"$fixture/policy.json\"",
        };
        let mise = root.join("mise");
        fs::write(&mise,format!("#!/bin/sh\nfixture=${{0%/*}}\nprintf x >> \"$fixture/dispatches\"\n{action}\nprintf '%s\\n' '{{\"synthetic-tool\":[{{\"version\":\"1.0\",\"installed\":true,\"active\":true}}]}}'\n")).unwrap();
        fs::set_permissions(&mise, fs::Permissions::from_mode(0o700)).unwrap();
        let result = statememory::cli::execute(&[
            "toolchain-preview".into(),
            "--config".into(),
            path.to_string_lossy().into_owned(),
            "--mise-executable".into(),
            mise.to_string_lossy().into_owned(),
        ]);
        assert_eq!(
            fs::read_to_string(root.join("dispatches")).unwrap(),
            "x",
            "no local command after recognized revocation"
        );
        assert!(
            result.is_err(),
            "{replacement}: returned ordinary evidence after policy change: {result:?}"
        );
    }
}

#[test]
fn core_dispatch_denied_before_first_collector_does_not_read_sources() {
    let mut calls = 0;
    let evidence = statememory::collectors::core::collect_core_preview_guarded(
        &statememory::collectors::core::CorePaths::default(),
        || {
            calls += 1;
            false
        },
    );
    assert!(evidence.is_empty());
    assert_eq!(calls, 1); // the first refusal stops the entire preview
}

#[test]
fn core_path_dispatch_stops_after_recognized_revocation() {
    let temp = tempdir().unwrap();
    let missing = temp.path().join("missing");
    let paths = statememory::collectors::core::CorePaths {
        os_release: missing.clone(),
        kernel_release: missing.clone(),
        boot_id: missing.clone(),
        cpuinfo: missing.clone(),
        meminfo: missing.clone(),
        dmi_root: missing.clone(),
        block_root: missing.clone(),
        drm_root: missing.clone(),
        net_root: missing.clone(),
        power_root: missing.clone(),
        thermal_root: missing.clone(),
        sound_root: missing.clone(),
        input_root: missing.clone(),
        usb_root: missing.clone(),
        mountinfo: missing.clone(),
        pressure_root: missing,
    };
    let mut calls = 0;
    let evidence = statememory::collectors::core::collect_core_path_preview_guarded(&paths, || {
        calls += 1;
        calls == 1
    });
    assert_eq!(evidence.len(), 1);
    assert_eq!(calls, 2);
}

#[test]
fn toolchain_dispatch_refuses_revocation_before_any_command() {
    let temp = tempdir().unwrap();
    let result = statememory::collectors::toolchain::collect_toolchain_context_guarded(
        &temp.path().join("never-created.db"),
        None,
        || false,
    );
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("collection_policy_changed"));
    assert!(!temp.path().join("never-created.db").exists());
}
