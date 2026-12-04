//! Native hardware fixture sources only; never reads live owner hardware.
use statememory::collectors::core::{
    collect_graphics, collect_hardware, collect_storage, CorePaths,
};
use statememory::core_scan::run_core_scan_with_paths;
use statememory::v2_storage::{get_v2_state, list_v2_states};
use std::{fs, path::Path};
use tempfile::tempdir;
fn paths(r: &Path) -> CorePaths {
    CorePaths {
        os_release: r.join("etc/os-release"),
        kernel_release: r.join("proc/kernel"),
        boot_id: r.join("proc/boot"),
        cpuinfo: r.join("proc/cpuinfo"),
        meminfo: r.join("proc/meminfo"),
        dmi_root: r.join("sys/class/dmi/id"),
        block_root: r.join("sys/block"),
        drm_root: r.join("sys/class/drm"),
        net_root: r.join("sys/class/net"),
        power_root: r.join("sys/class/power_supply"),
        thermal_root: r.join("sys/class/thermal"),
        sound_root: r.join("sys/class/sound"),
        input_root: r.join("sys/class/input"),
        usb_root: r.join("sys/bus/usb/devices"),
        mountinfo: r.join("proc/mountinfo"),
        pressure_root: r.join("proc/pressure"),
    }
}
fn put(p: &Path, s: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, s).unwrap();
}
fn seed(p: &CorePaths) {
    put(&p.cpuinfo,"processor: 0\nmodel name: Synthetic CPU\nphysical id: 0\ncore id: 0\nflags: sse2 vmx\n\nprocessor: 1\nmodel name: Synthetic CPU\nphysical id: 0\ncore id: 0\nflags: sse2 vmx\n");
    put(&p.meminfo, "MemTotal: 1024 kB\nMemFree: 512 kB\n");
    put(&p.dmi_root.join("sys_vendor"), "Fixture");
    fs::create_dir_all(&p.block_root).unwrap();
    fs::create_dir_all(&p.drm_root).unwrap();
}
#[test]
fn h05_f07_empty_cpu_and_dmi_cannot_be_complete() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    put(&p.cpuinfo, "");
    fs::remove_file(p.dmi_root.join("sys_vendor")).unwrap();
    let s = collect_hardware(&p);
    assert!(!s.complete, "F07 empty CPU/DMI falsely complete");
    assert!(s.evidence[0].state.get("logical_processors").is_none());
}
#[test]
fn h05_malformed_cpu_processor_indices_cannot_verify_topology() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    put(&p.cpuinfo, "processor: no\nmodel name: Fixture\n");
    assert!(
        !collect_hardware(&p).complete,
        "malformed CPU falsely complete"
    );
}
#[test]
fn h05_failed_memory_preserves_capacity_and_does_not_change_hardware() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, "2026-12-01T00:00:00Z", &p).unwrap();
    fs::remove_file(&p.meminfo).unwrap();
    let s = run_core_scan_with_paths(&db, "2026-12-01T00:01:00Z", &p).unwrap();
    assert_eq!(
        get_v2_state(&db, "core-hardware", "system:hardware")
            .unwrap()
            .unwrap()["memory_total_kib"],
        1024,
        "failed read removed valid memory"
    );
    assert_eq!(s.changes, 0);
    let rows = list_v2_states(&db, "core-hardware").unwrap();
    assert_eq!(
        rows[0].last_verified_at.as_deref(),
        Some("2026-12-01T00:00:00Z")
    );
}
fn gpu(p: &CorePaths, n: &str) {
    let d = p.drm_root.join(n).join("device");
    put(&d.join("vendor"), "0x1002");
    put(&d.join("device"), "0x1234");
}
fn disk(p: &CorePaths, n: &str) {
    let d = p.block_root.join(n);
    put(&d.join("removable"), "0");
    put(&d.join("queue/rotational"), "0");
    put(&d.join("size"), "1000");
    put(&d.join("device/model"), "Fixture Disk");
}
const A: &str = "2026-12-01T00:00:00Z";
const B: &str = "2026-12-01T00:01:00Z";
const C: &str = "2026-12-01T00:02:00Z";
#[test]
fn h05_complete_inventory_and_core_snapshot_contract() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    gpu(&p, "card0");
    disk(&p, "sda");
    assert!(collect_hardware(&p).complete);
    assert!(collect_graphics(&p).complete);
    assert!(collect_storage(&p).complete);
    let db = t.path().join("state/db");
    let s = run_core_scan_with_paths(&db, A, &p).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&fs::read(s.snapshot_path).unwrap()).unwrap();
    statememory::v2_protocol::validate_v2_snapshot(&v).unwrap();
}
#[test]
fn h05_physical_cores_logical_processors_and_feature_intersection() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    let s = collect_hardware(&p).evidence.remove(0).state;
    assert_eq!(s["logical_processors"], 2);
    assert_eq!(s["physical_cores"], 1);
    assert_eq!(s["sockets"], 1);
    assert_eq!(s["virtualization_capable"], true);
    assert_eq!(
        s["instruction_capabilities"],
        serde_json::json!(["sse2", "vmx"])
    );
}
#[test]
fn h05_heterogeneous_models_do_not_infer_missing_topology() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    put(&p.cpuinfo,"processor: 0\nmodel name: Big\nFeatures: asimd sve\n\nprocessor: 1\nmodel name: Small\nFeatures: asimd\n");
    let s = collect_hardware(&p);
    assert!(s.complete);
    let v = &s.evidence[0].state;
    assert_eq!(v["cpu_models"], serde_json::json!(["Big", "Small"]));
    assert!(v.get("physical_cores").is_none());
    assert_eq!(v["instruction_capabilities"], serde_json::json!(["asimd"]));
}
#[test]
fn h05_cpu_topology_partial_and_duplicate_processor_ids_are_malformed() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    for data in [
        "processor: 0\nmodel name: X\nphysical id: bad\ncore id: 0\n",
        "processor: 0\nmodel name: X\n\nprocessor: 0\nmodel name: X\n",
    ] {
        put(&p.cpuinfo, data);
        assert!(!collect_hardware(&p).complete);
    }
}
#[test]
fn h05_free_memory_clock_and_temperature_samples_do_not_change_inventory() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    put(&p.meminfo, "MemTotal: 1024 kB\nMemFree: 1 kB\n");
    let data = fs::read_to_string(&p.cpuinfo).unwrap();
    put(&p.cpuinfo, &format!("{data}\ncpu MHz: 9999\n"));
    assert_eq!(run_core_scan_with_paths(&db, B, &p).unwrap().changes, 0);
}
#[test]
fn h05_identical_gpu_display_metadata_remains_distinct_components() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    gpu(&p, "card0");
    gpu(&p, "card1");
    let s = collect_graphics(&p);
    assert_eq!(s.evidence.len(), 2);
    assert_ne!(
        s.evidence[0].state["component_ref"],
        s.evidence[1].state["component_ref"]
    );
    assert_eq!(
        s.evidence[0].state["vendor_id"],
        s.evidence[1].state["vendor_id"]
    );
}
#[test]
fn h05_gpu_driver_failure_retains_then_recovers_without_change() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    gpu(&p, "card0");
    let driver = p.drm_root.join("card0/device/driver");
    let target = t.path().join("sys/bus/pci/drivers/test-driver");
    fs::create_dir_all(&target).unwrap();
    std::os::unix::fs::symlink(&target, &driver).unwrap();
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    fs::remove_dir(&target).unwrap();
    let s = run_core_scan_with_paths(&db, B, &p).unwrap();
    assert_eq!(s.changes, 0);
    let v = get_v2_state(&db, "core-graphics", "graphics:card0")
        .unwrap()
        .unwrap();
    assert_eq!(v["driver"], "test-driver");
    assert_eq!(v["hardware_observation"]["complete"], false);
    fs::create_dir(&target).unwrap();
    assert_eq!(run_core_scan_with_paths(&db, C, &p).unwrap().changes, 0);
}
#[test]
fn h05_confirmed_gpu_driver_unbind_is_a_real_change() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    gpu(&p, "card0");
    let driver = p.drm_root.join("card0/device/driver");
    let target = t.path().join("sys/bus/pci/drivers/test-driver");
    fs::create_dir_all(&target).unwrap();
    std::os::unix::fs::symlink(&target, &driver).unwrap();
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    fs::remove_file(&driver).unwrap();
    assert_eq!(run_core_scan_with_paths(&db, B, &p).unwrap().changes, 1);
    assert_eq!(
        get_v2_state(&db, "core-graphics", "graphics:card0")
            .unwrap()
            .unwrap()["driver_bound"],
        false
    );
}
#[test]
fn h05_failed_dedicated_vram_probe_is_retained_not_shared_memory() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    gpu(&p, "card0");
    let file = p.drm_root.join("card0/device/mem_info_vram_total");
    put(&file, "4096");
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    put(&file, "bad");
    assert_eq!(run_core_scan_with_paths(&db, B, &p).unwrap().changes, 0);
    let v = get_v2_state(&db, "core-graphics", "graphics:card0")
        .unwrap()
        .unwrap();
    assert_eq!(v["dedicated_memory_bytes"], 4096);
    assert_eq!(
        v["hardware_observation"]["sources"]["dedicated_memory_bytes"],
        "malformed"
    );
}
#[test]
fn h05_gpu_inaccessible_inventory_retains_and_authoritative_empty_removes() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    gpu(&p, "card0");
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    fs::rename(&p.drm_root, p.drm_root.with_extension("held")).unwrap();
    assert_eq!(run_core_scan_with_paths(&db, B, &p).unwrap().removals, 0);
    let v = get_v2_state(&db, "core-graphics", "graphics:card0")
        .unwrap()
        .unwrap();
    assert_eq!(v["hardware_observation"]["complete"], false);
    fs::create_dir(&p.drm_root).unwrap();
    assert_eq!(run_core_scan_with_paths(&db, C, &p).unwrap().removals, 1);
}
#[test]
fn h05_multiple_storage_disks_and_partitions_have_parent_relations() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    disk(&p, "sda");
    disk(&p, "sdb");
    let part = p.block_root.join("sda/sda1");
    put(&part.join("partition"), "1");
    put(&part.join("size"), "500");
    let s = collect_storage(&p);
    assert!(s.complete);
    assert_eq!(s.evidence.len(), 3);
    let partition = s
        .evidence
        .iter()
        .find(|v| v.subject == "storage:sda:sda1")
        .unwrap();
    let parent = s
        .evidence
        .iter()
        .find(|v| v.subject == "storage:sda")
        .unwrap();
    assert_eq!(partition.state["device_kind"], "partition");
    assert_eq!(
        partition.state["parent_component_ref"],
        parent.state["component_ref"]
    );
    assert_eq!(parent.state["size_bytes"], 512000);
    assert_eq!(partition.state["size_bytes"], 256000);
}
#[test]
fn h05_storage_partial_fields_preserve_and_recovery_is_not_change() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    disk(&p, "sda");
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    fs::remove_file(p.block_root.join("sda/size")).unwrap();
    assert_eq!(run_core_scan_with_paths(&db, B, &p).unwrap().changes, 0);
    assert_eq!(
        get_v2_state(&db, "core-storage", "storage:sda")
            .unwrap()
            .unwrap()["size_bytes"],
        512000
    );
    put(&p.block_root.join("sda/size"), "1000");
    assert_eq!(run_core_scan_with_paths(&db, C, &p).unwrap().changes, 0);
}
#[test]
fn h05_storage_root_unavailable_vs_removed() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    disk(&p, "sda");
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    fs::rename(&p.block_root, p.block_root.with_extension("held")).unwrap();
    assert_eq!(run_core_scan_with_paths(&db, B, &p).unwrap().removals, 0);
    assert_eq!(list_v2_states(&db, "core-storage").unwrap().len(), 1);
    fs::create_dir(&p.block_root).unwrap();
    assert_eq!(run_core_scan_with_paths(&db, C, &p).unwrap().removals, 1);
}
#[test]
fn h05_storage_name_change_preserves_reference_only_with_structural_anchor() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    disk(&p, "sda");
    let device = p.block_root.join("sda/device");
    let target = t.path().join("sys/devices/pci/controller/disk");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::rename(&device, &target).unwrap();
    std::os::unix::fs::symlink(&target, &device).unwrap();
    put(&target.join("nsid"), "1");
    let old = collect_storage(&p).evidence[0].state["component_ref"].clone();
    fs::rename(p.block_root.join("sda"), p.block_root.join("sdb")).unwrap();
    let s = collect_storage(&p);
    assert_eq!(s.evidence[0].state["component_ref"], old);
    assert_eq!(
        s.evidence[0].state["identity_status"],
        "structural_namespace"
    );
}
#[test]
fn h05_no_structural_metadata_identity_is_ambiguous() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    disk(&p, "sda");
    fs::remove_dir_all(p.block_root.join("sda/device")).unwrap();
    assert_eq!(
        collect_storage(&p).evidence[0].state["identity_status"],
        "ambiguous"
    );
}
#[test]
fn h05_serial_identifier_canaries_are_never_collected() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    disk(&p, "sda");
    gpu(&p, "card0");
    for dir in [
        &p.dmi_root,
        &p.block_root.join("sda/device"),
        &p.drm_root.join("card0/device"),
    ] {
        for file in [
            "serial",
            "product_uuid",
            "board_serial",
            "asset_tag",
            "wwid",
        ] {
            put(&dir.join(file), "UNIQUE-HARDWARE-CANARY");
        }
    }
    let json = serde_json::to_string(&vec![
        format!("{:?}", collect_hardware(&p)),
        format!("{:?}", collect_storage(&p)),
        format!("{:?}", collect_graphics(&p)),
    ])
    .unwrap();
    assert!(!json.contains("UNIQUE-HARDWARE-CANARY"));
    let db = t.path().join("state/db");
    let s = run_core_scan_with_paths(&db, A, &p).unwrap();
    assert!(!fs::read_to_string(s.snapshot_path)
        .unwrap()
        .contains("UNIQUE-HARDWARE-CANARY"));
}
#[test]
fn h05_denied_source_escape_and_malformed_bytes_fail_closed() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    let outside = t.path().join("outside");
    put(&outside, "DO-NOT-COLLECT");
    fs::remove_file(&p.cpuinfo).unwrap();
    std::os::unix::fs::symlink(&outside, &p.cpuinfo).unwrap();
    let s = collect_hardware(&p);
    assert!(!s.complete);
    assert_eq!(
        s.evidence[0].state["hardware_observation"]["sources"]["cpu"],
        "permission_denied"
    );
    assert!(!s.evidence[0].state.to_string().contains("DO-NOT-COLLECT"));
    fs::remove_file(&p.cpuinfo).unwrap();
    fs::write(&p.cpuinfo, [255, 254]).unwrap();
    assert_eq!(
        collect_hardware(&p).evidence[0].state["hardware_observation"]["sources"]["cpu"],
        "malformed"
    );
}
#[test]
fn h05_first_partial_observation_has_no_invented_verified_clock() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    fs::remove_file(&p.meminfo).unwrap();
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    assert_eq!(
        list_v2_states(&db, "core-hardware").unwrap()[0].last_verified_at,
        None
    );
}
#[test]
fn h05_real_capacity_and_firmware_changes_remain_detectable() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    put(&p.dmi_root.join("bios_version"), "1");
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    put(&p.meminfo, "MemTotal: 2048 kB\n");
    put(&p.dmi_root.join("bios_version"), "2");
    assert_eq!(run_core_scan_with_paths(&db, B, &p).unwrap().changes, 1);
    let s = get_v2_state(&db, "core-hardware", "system:hardware")
        .unwrap()
        .unwrap();
    assert_eq!(s["memory_total_kib"], 2048);
    assert_eq!(s["bios_version"], "2");
}
#[test]
fn h05_source_byte_cap_and_special_files_are_bounded() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    fs::write(&p.cpuinfo, vec![b'x'; 1_048_577]).unwrap();
    assert!(!collect_hardware(&p).complete);
    fs::remove_file(&p.cpuinfo).unwrap();
    fs::create_dir(&p.cpuinfo).unwrap();
    assert!(!collect_hardware(&p).complete);
}
#[test]
fn h05_retained_optional_attribute_degrades_effective_coverage() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    gpu(&p, "card0");
    let f = p.drm_root.join("card0/device/mem_info_vram_total");
    put(&f, "1024");
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    fs::remove_file(&f).unwrap();
    run_core_scan_with_paths(&db, B, &p).unwrap();
    let c = statememory::v2_storage::list_v2_coverage(&db).unwrap();
    let c = c
        .iter()
        .find(|c| c.collector_id == "core-graphics")
        .unwrap();
    assert_eq!(c.coverage_status, "degraded");
    assert_eq!(c.last_success_at.as_deref(), Some(A));
}
#[test]
fn h05_shared_storage_controller_namespace_addition_preserves_existing_refs() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    disk(&p, "nvme0n1");
    let shared = t.path().join("sys/devices/controller");
    fs::rename(p.block_root.join("nvme0n1/device"), &shared).unwrap_or_else(|_| {
        fs::create_dir_all(shared.parent().unwrap()).unwrap();
        fs::rename(p.block_root.join("nvme0n1/device"), &shared).unwrap()
    });
    std::os::unix::fs::symlink(&shared, p.block_root.join("nvme0n1/device")).unwrap();
    let first = collect_storage(&p).evidence[0].state["component_ref"].clone();
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    disk(&p, "nvme0n2");
    fs::remove_dir_all(p.block_root.join("nvme0n2/device")).unwrap();
    std::os::unix::fs::symlink(&shared, p.block_root.join("nvme0n2/device")).unwrap();
    let s = collect_storage(&p);
    assert_eq!(s.evidence[0].state["component_ref"], first);
    assert_ne!(
        s.evidence[0].state["component_ref"],
        s.evidence[1].state["component_ref"]
    );
    assert_eq!(run_core_scan_with_paths(&db, B, &p).unwrap().changes, 1);
}
#[test]
fn h05_failed_multi_gpu_render_aliases_are_unavailable_and_retained() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    gpu(&p, "card0");
    gpu(&p, "card1");
    let render = p.drm_root.join("renderD128");
    fs::create_dir(&render).unwrap();
    std::os::unix::fs::symlink(p.drm_root.join("card0/device"), render.join("device")).unwrap();
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    fs::remove_file(render.join("device")).unwrap();
    std::os::unix::fs::symlink(t.path().join("missing"), render.join("device")).unwrap();
    assert_eq!(run_core_scan_with_paths(&db, B, &p).unwrap().changes, 0);
    let v = get_v2_state(&db, "core-graphics", "graphics:card0")
        .unwrap()
        .unwrap();
    assert_eq!(v["render_node_count"], 1);
    assert_eq!(
        v["hardware_observation"]["sources"]["render_nodes"],
        "unavailable"
    );
}
#[test]
fn h05_actual_permission_denied_source_is_explicit() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    fs::set_permissions(&p.cpuinfo, fs::Permissions::from_mode(0o0)).unwrap();
    let v = collect_hardware(&p);
    fs::set_permissions(&p.cpuinfo, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!v.complete);
    assert_eq!(
        v.evidence[0].state["hardware_observation"]["sources"]["cpu"],
        "permission_denied"
    );
}
#[test]
fn h05_hardware_generated_views_evidence_and_core_revocation() {
    use statememory::profile::Profile;
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    gpu(&p, "card0");
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    let core = [Profile::Core];
    let records = statememory::v2_storage::read_scoped_v2_evidence(&db, &core).unwrap();
    let evidence =
        statememory::evidence_protocol::build_evidence_preview(records, &core, B).unwrap();
    assert!(evidence.to_string().contains("component_ref"));
    let map = statememory::computer_map::build_computer_map_with_options(
        &db,
        &statememory::computer_map::ComputerMapOptions {
            profiles: Some(core.to_vec()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(map.to_string().contains("graphics:card0"));
    let generated = t.path().join("generated");
    let r = statememory::obsidian_semantics::render_hardware_inventory_views_safely_with_profiles(
        &generated,
        &db,
        B,
        Some(&core),
    );
    assert_eq!(r.status, "healthy");
    for f in ["Systems/Hardware.md", "Systems/hardware.json"] {
        assert!(fs::read_to_string(generated.join(f))
            .unwrap()
            .contains("component_ref"));
    }
    statememory::generated_cleanup::prune_disabled_profile_views(&generated, &[]).unwrap();
    assert!(!generated.join("Systems/Hardware.md").exists());
    assert!(!generated.join("Systems/hardware.json").exists());
    assert!(!list_v2_states(&db, "core-hardware").unwrap().is_empty());
}
#[test]
fn h05_fixture_cli_and_disabled_missing_malformed_policy_do_not_probe_live_sources() {
    use std::process::Command;
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    let cfg = t.path().join("policy.json");
    let call = || {
        Command::new(env!("CARGO_BIN_EXE_statememoryd"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .env("STATEMEMORY_CORE_FIXTURE_ROOT", t.path())
            .env("XDG_STATE_HOME", t.path().join("default-state"))
            .env("STATEMEMORY_GENERATED_ROOT", t.path().join("generated"))
            .env("STATEMEMORY_PROJECTS_ROOT", t.path().join("projects"))
            .args(["core-preview", "--config", cfg.to_str().unwrap()])
            .output()
            .unwrap()
    };
    put(
        &cfg,
        "{\"profiles\":[\"core\"],\"first_run_notice_acknowledged\":true}",
    );
    let out = call();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["collectors"].as_array().unwrap().len(), 16);
    assert!(v.to_string().contains("Synthetic CPU"));
    for value in ["{\"profiles\":[]}", "malformed"] {
        put(&cfg, value);
        let out = call();
        assert!(
            !out.status.success()
                || !String::from_utf8_lossy(&out.stdout).contains("Synthetic CPU")
        );
    }
    fs::remove_file(&cfg).unwrap();
    assert!(!call().status.success());
}
#[test]
fn h05_hidden_profile_evidence_cannot_interfere_with_hardware_views() {
    use statememory::profile::Profile;
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    let options = statememory::computer_map::ComputerMapOptions {
        profiles: Some(vec![Profile::Core]),
        ..Default::default()
    };
    let before = statememory::computer_map::build_computer_map_with_options(&db, &options).unwrap();
    statememory::v2_storage::put_v2_state(
        &db,
        "developer-toolchain-path-active",
        "hidden",
        A,
        &serde_json::json!({"name":"HIDDEN-HARDWARE-CANARY"}),
    )
    .unwrap();
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute(
        "UPDATE v2_states SET state_json='malformed' WHERE subject='hidden'",
        [],
    )
    .unwrap();
    let after = statememory::computer_map::build_computer_map_with_options(&db, &options).unwrap();
    assert_eq!(before, after);
    let snapshot =
        statememory::v2_snapshot::build_v2_snapshot_with_profiles(&db, B, Some(&[Profile::Core]))
            .unwrap();
    assert!(!snapshot.to_string().contains("HIDDEN-HARDWARE-CANARY"));
    let generated = t.path().join("hidden-generated");
    assert_eq!(
        statememory::obsidian_semantics::render_hardware_inventory_views_safely_with_profiles(
            &generated,
            &db,
            B,
            Some(&[Profile::Core])
        )
        .status,
        "healthy"
    );
    let records = statememory::v2_storage::read_scoped_v2_evidence(&db, &[Profile::Core]).unwrap();
    assert!(
        !statememory::evidence_protocol::build_evidence_preview(records, &[Profile::Core], B)
            .unwrap()
            .to_string()
            .contains("HIDDEN-HARDWARE-CANARY")
    );
}
#[test]
fn h05_failed_namespace_probe_retains_identity_and_partition_relations() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    disk(&p, "nvme0n1");
    let file = p.block_root.join("nvme0n1/device/nsid");
    put(&file, "1");
    put(&p.block_root.join("nvme0n1/nvme0n1p1/partition"), "1");
    put(&p.block_root.join("nvme0n1/nvme0n1p1/size"), "500");
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    let before = get_v2_state(&db, "core-storage", "storage:nvme0n1")
        .unwrap()
        .unwrap();
    let part = get_v2_state(&db, "core-storage", "storage:nvme0n1:nvme0n1p1")
        .unwrap()
        .unwrap();
    fs::remove_file(&file).unwrap();
    let result = run_core_scan_with_paths(&db, B, &p).unwrap();
    assert_eq!(result.changes, 0);
    let after = get_v2_state(&db, "core-storage", "storage:nvme0n1")
        .unwrap()
        .unwrap();
    let part_after = get_v2_state(&db, "core-storage", "storage:nvme0n1:nvme0n1p1")
        .unwrap()
        .unwrap();
    assert_eq!(after["component_ref"], before["component_ref"]);
    assert_eq!(
        part_after["parent_component_ref"],
        part["parent_component_ref"]
    );
    assert_eq!(part_after["component_ref"], part["component_ref"]);
    assert_eq!(after["hardware_observation"]["complete"], false);
    put(&file, "1");
    assert_eq!(run_core_scan_with_paths(&db, C, &p).unwrap().changes, 0);
}
#[test]
fn h05_failed_device_anchor_retains_location_and_partition_relations() {
    let t = tempdir().unwrap();
    let p = paths(t.path());
    seed(&p);
    disk(&p, "nvme0n1");
    let file = p.block_root.join("nvme0n1/nsid");
    put(&file, "1");
    put(&p.block_root.join("nvme0n1/nvme0n1p1/partition"), "1");
    put(&p.block_root.join("nvme0n1/nvme0n1p1/size"), "500");
    let db = t.path().join("state/db");
    run_core_scan_with_paths(&db, A, &p).unwrap();
    let before = get_v2_state(&db, "core-storage", "storage:nvme0n1")
        .unwrap()
        .unwrap();
    let part = get_v2_state(&db, "core-storage", "storage:nvme0n1:nvme0n1p1")
        .unwrap()
        .unwrap();
    let anchor = p.block_root.join("nvme0n1/device");
    let saved = p.block_root.join("nvme0n1/saved-device");
    fs::rename(&anchor, &saved).unwrap();
    std::os::unix::fs::symlink("missing-device", &anchor).unwrap();
    let result = run_core_scan_with_paths(&db, B, &p).unwrap();
    assert_eq!(result.changes, 0);
    let after = get_v2_state(&db, "core-storage", "storage:nvme0n1")
        .unwrap()
        .unwrap();
    let part_after = get_v2_state(&db, "core-storage", "storage:nvme0n1:nvme0n1p1")
        .unwrap()
        .unwrap();
    assert_eq!(after["component_ref"], before["component_ref"]);
    assert_eq!(after["location_ref"], before["location_ref"]);
    assert_eq!(
        part_after["parent_location_ref"],
        part["parent_location_ref"]
    );
    assert_eq!(
        part_after["parent_component_ref"],
        part["parent_component_ref"]
    );
    assert_eq!(part_after["component_ref"], part["component_ref"]);
    assert_eq!(after["hardware_observation"]["complete"], false);
    fs::remove_file(&anchor).unwrap();
    fs::rename(&saved, &anchor).unwrap();
    assert_eq!(run_core_scan_with_paths(&db, C, &p).unwrap().changes, 0);
}
