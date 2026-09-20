use crate::collectors::core::{collect_core_preview, CoreCollectorResult, CorePaths};
use crate::storage::{current_revision, initialize_database, StorageError};
use crate::v2_observation::{record_v2_observation, remove_v2_observation};
use crate::v2_storage::{
    initialize_v2_extension, list_v2_states, put_v2_coverage, v2_current_revision,
};
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreScanResult {
    pub collectors: usize,
    pub evidence: usize,
    pub changes: usize,
    pub removals: usize,
    pub v1_revision_before: i64,
    pub v1_revision_after: i64,
    pub v2_revision: i64,
}

pub fn run_core_scan(
    database_path: &Path,
    observed_at: &str,
) -> Result<CoreScanResult, StorageError> {
    run_core_scan_with_paths(database_path, observed_at, &CorePaths::default())
}

pub fn run_core_scan_with_paths(
    database_path: &Path,
    observed_at: &str,
    paths: &CorePaths,
) -> Result<CoreScanResult, StorageError> {
    initialize_database(database_path)?;
    initialize_v2_extension(database_path)?;

    let v1_revision_before = current_revision(database_path)?;
    let results = collect_core_preview(paths);
    let mut evidence_count = 0_usize;
    let mut changes = 0_usize;
    let mut removals = 0_usize;

    for result in &results {
        evidence_count += result.evidence.len();
        let current_subjects = result
            .evidence
            .iter()
            .map(|item| item.subject.clone())
            .collect::<HashSet<_>>();

        for evidence in &result.evidence {
            let ignored_fields = ignored_fields_for(&result.collector_id);
            let outcome = record_v2_observation(
                database_path,
                &result.collector_id,
                &evidence.subject,
                &evidence.state,
                observed_at,
                "system",
                "core_state_discovered",
                "core_state_changed",
                "statememory-v2-core",
                ignored_fields,
            )?;
            changes += usize::from(outcome.changed);
        }

        if result.complete {
            for existing in list_v2_states(database_path, &result.collector_id)? {
                if current_subjects.contains(&existing.subject) {
                    continue;
                }
                remove_v2_observation(
                    database_path,
                    &result.collector_id,
                    &existing.subject,
                    &existing.state,
                    observed_at,
                    "system",
                    "core_state_removed",
                    "statememory-v2-core",
                )?;
                removals += 1;
            }
        }

        let coverage_status = coverage_status(result);
        put_v2_coverage(
            database_path,
            &result.collector_id,
            coverage_status,
            observed_at,
            result.status.as_deref(),
        )?;
    }

    Ok(CoreScanResult {
        collectors: results.len(),
        evidence: evidence_count,
        changes,
        removals,
        v1_revision_before,
        v1_revision_after: current_revision(database_path)?,
        v2_revision: v2_current_revision(database_path)?,
    })
}

fn ignored_fields_for(collector_id: &str) -> &'static [&'static str] {
    match collector_id {
        "core-thermal" => &["temperature_millicelsius"],
        "core-power" => &["capacity_percent"],
        _ => &[],
    }
}

fn coverage_status(result: &CoreCollectorResult) -> &'static str {
    if result.complete {
        "healthy"
    } else if result.evidence.is_empty()
        && result
            .status
            .as_deref()
            .map(|status| status.contains("unavailable"))
            .unwrap_or(false)
    {
        "unavailable"
    } else {
        "degraded"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collectors::core::CorePaths;
    use crate::v2_storage::{get_v2_state, list_v2_states};
    use std::fs;
    use tempfile::tempdir;

    fn paths(root: &Path) -> CorePaths {
        CorePaths {
            os_release: root.join("etc/os-release"),
            kernel_release: root.join("proc/sys/kernel/osrelease"),
            boot_id: root.join("proc/sys/kernel/random/boot_id"),
            cpuinfo: root.join("proc/cpuinfo"),
            meminfo: root.join("proc/meminfo"),
            dmi_root: root.join("sys/class/dmi/id"),
            block_root: root.join("sys/block"),
            drm_root: root.join("sys/class/drm"),
            net_root: root.join("sys/class/net"),
            power_root: root.join("sys/class/power_supply"),
            thermal_root: root.join("sys/class/thermal"),
        }
    }

    fn write(path: &Path, value: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value).unwrap();
    }

    fn seed_minimal_core(root: &Path, paths: &CorePaths) {
        write(&paths.os_release, "ID=kubuntu\nVERSION_ID=26.04\n");
        write(&paths.kernel_release, "7.0.0-31-generic\n");
        write(
            &paths.boot_id,
            "11111111-2222-3333-4444-555555555555\n",
        );
        write(&paths.dmi_root.join("sys_vendor"), "Example Vendor\n");
        write(&paths.cpuinfo, "processor : 0\nmodel name : Example CPU\n");
        write(&paths.meminfo, "MemTotal: 16000000 kB\n");
        fs::create_dir_all(&paths.block_root).unwrap();
        fs::create_dir_all(&paths.drm_root).unwrap();
        fs::create_dir_all(&paths.net_root).unwrap();
        fs::create_dir_all(&paths.power_root).unwrap();
        fs::create_dir_all(&paths.thermal_root).unwrap();
        let _ = root;
    }

    #[test]
    fn core_scan_persists_only_v2_namespace_and_preserves_v1_revision() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(root.path(), &paths);

        let result = run_core_scan_with_paths(
            &database,
            "2026-09-20T20:00:00Z",
            &paths,
        )
        .unwrap();

        assert_eq!(result.v1_revision_before, 0);
        assert_eq!(result.v1_revision_after, 0);
        assert!(result.v2_revision > 0);
        assert!(get_v2_state(&database, "core-os", "system:os")
            .unwrap()
            .is_some());
    }

    #[test]
    fn incomplete_collector_does_not_remove_previous_evidence() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(root.path(), &paths);

        let device = paths.block_root.join("nvme0n1");
        write(&device.join("removable"), "0\n");
        write(&device.join("queue/rotational"), "0\n");
        write(&device.join("size"), "1000\n");

        run_core_scan_with_paths(
            &database,
            "2026-09-20T20:00:00Z",
            &paths,
        )
        .unwrap();
        assert_eq!(list_v2_states(&database, "core-storage").unwrap().len(), 1);

        fs::remove_dir_all(&paths.block_root).unwrap();
        run_core_scan_with_paths(
            &database,
            "2026-09-20T20:01:00Z",
            &paths,
        )
        .unwrap();

        assert_eq!(list_v2_states(&database, "core-storage").unwrap().len(), 1);
    }

    #[test]
    fn thermal_only_change_does_not_advance_v2_history() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(root.path(), &paths);

        let zone = paths.thermal_root.join("thermal_zone0");
        write(&zone.join("type"), "x86_pkg_temp\n");
        write(&zone.join("temp"), "45000\n");
        let first = run_core_scan_with_paths(
            &database,
            "2026-09-20T20:00:00Z",
            &paths,
        )
        .unwrap();

        write(&zone.join("temp"), "47000\n");
        let second = run_core_scan_with_paths(
            &database,
            "2026-09-20T20:01:00Z",
            &paths,
        )
        .unwrap();

        assert_eq!(first.v2_revision, second.v2_revision);
        assert_eq!(
            get_v2_state(&database, "core-thermal", "thermal:thermal_zone0")
                .unwrap()
                .unwrap()["temperature_millicelsius"],
            47000
        );
    }
}
