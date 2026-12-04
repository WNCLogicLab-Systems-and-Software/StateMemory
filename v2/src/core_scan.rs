use crate::collectors::core::{
    collect_core_path_preview, collect_core_preview, CoreCollectorResult, CorePaths,
};
use crate::storage::{current_revision, initialize_database, StorageError};
use crate::v2_observation::{record_v2_observation, remove_v2_observation, RemoveV2Observation};
use crate::v2_protocol::validate_v2_timestamp_text;
use crate::v2_snapshot::{publish_v2_snapshot, V2SnapshotError};
use crate::v2_storage::{
    initialize_v2_extension, list_v2_states, put_v2_coverage, v2_current_revision,
};
use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreScanResult {
    pub collectors: usize,
    pub evidence: usize,
    pub changes: usize,
    pub removals: usize,
    pub v1_revision_before: i64,
    pub v1_revision_after: i64,
    pub v2_revision: i64,
    pub snapshot_path: PathBuf,
}

#[derive(Debug)]
pub enum CoreScanError {
    Storage(StorageError),
    Snapshot(V2SnapshotError),
}

impl fmt::Display for CoreScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for CoreScanError {}

impl From<StorageError> for CoreScanError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<V2SnapshotError> for CoreScanError {
    fn from(value: V2SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

pub fn run_core_scan(
    database_path: &Path,
    observed_at: &str,
) -> Result<CoreScanResult, CoreScanError> {
    let paths = CorePaths::default();
    persist_core_results(
        database_path,
        observed_at,
        collect_core_preview(&paths),
        true,
    )
}

pub fn run_core_scan_deferred_snapshot(
    database_path: &Path,
    observed_at: &str,
) -> Result<CoreScanResult, CoreScanError> {
    let paths = CorePaths::default();
    persist_core_results(
        database_path,
        observed_at,
        collect_core_preview(&paths),
        false,
    )
}

pub fn run_core_scan_with_paths(
    database_path: &Path,
    observed_at: &str,
    paths: &CorePaths,
) -> Result<CoreScanResult, CoreScanError> {
    persist_core_results(
        database_path,
        observed_at,
        collect_core_path_preview(paths),
        true,
    )
}

#[cfg(test)]
pub(crate) fn run_core_scan_with_paths_deferred_snapshot(
    database_path: &Path,
    observed_at: &str,
    paths: &CorePaths,
) -> Result<CoreScanResult, CoreScanError> {
    persist_core_results(
        database_path,
        observed_at,
        collect_core_path_preview(paths),
        false,
    )
}

fn persist_core_results(
    database_path: &Path,
    observed_at: &str,
    results: Vec<CoreCollectorResult>,
    publish_snapshot: bool,
) -> Result<CoreScanResult, CoreScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        CoreScanError::Storage(StorageError::Invalid("invalid Core scan observed_at"))
    })?;
    initialize_database(database_path)?;
    initialize_v2_extension(database_path)?;

    let v1_revision_before = current_revision(database_path)?;
    let mut evidence_count = 0_usize;
    let mut changes = 0_usize;
    let mut removals = 0_usize;

    for result in &results {
        let mut effective_complete = result.complete;
        evidence_count += result.evidence.len();
        let current_subjects = result
            .evidence
            .iter()
            .map(|item| item.subject.clone())
            .collect::<HashSet<_>>();

        for evidence in &result.evidence {
            let ignored_fields = ignored_fields_for(&result.collector_id);
            let outcome = if crate::hardware_observation::is_hardware(&result.collector_id) {
                let (outcome, complete) = crate::hardware_observation::record(
                    database_path,
                    &result.collector_id,
                    &evidence.subject,
                    &evidence.state,
                    observed_at,
                )?;
                effective_complete &= complete;
                outcome
            } else {
                record_v2_observation(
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
                )?
            };
            changes += if outcome.changed { 1 } else { 0 };
        }

        if effective_complete {
            for existing in list_v2_states(database_path, &result.collector_id)? {
                if current_subjects.contains(&existing.subject) {
                    continue;
                }
                remove_v2_observation(
                    database_path,
                    RemoveV2Observation {
                        state_type: &result.collector_id,
                        subject: &existing.subject,
                        previous_state: &existing.state,
                        observed_at,
                        category: "system",
                        event_type: "core_state_removed",
                        source: "statememory-v2-core",
                    },
                )?;
                removals += 1;
            }
        }

        if !effective_complete && crate::hardware_observation::is_hardware(&result.collector_id) {
            for previous in list_v2_states(database_path, &result.collector_id)? {
                if !current_subjects.contains(&previous.subject) {
                    crate::hardware_observation::record(
                        database_path,
                        &result.collector_id,
                        &previous.subject,
                        &crate::hardware_observation::retained(&previous.state),
                        observed_at,
                    )?;
                }
            }
        }

        let mut effective = result.clone();
        effective.complete = effective_complete;
        if !effective_complete && effective.status.is_none() {
            effective.status = Some("retained-hardware-evidence".into());
        }
        let coverage_status = coverage_status(&effective);
        put_v2_coverage(
            database_path,
            &result.collector_id,
            coverage_status,
            observed_at,
            effective.status.as_deref(),
        )?;
    }

    let snapshot_path = database_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("export/current-v2.json");
    if publish_snapshot {
        publish_v2_snapshot(database_path, &snapshot_path, observed_at)?;
    }

    Ok(CoreScanResult {
        collectors: results.len(),
        evidence: evidence_count,
        changes,
        removals,
        v1_revision_before,
        v1_revision_after: current_revision(database_path)?,
        v2_revision: v2_current_revision(database_path)?,
        snapshot_path,
    })
}

fn ignored_fields_for(collector_id: &str) -> &'static [&'static str] {
    match collector_id {
        "core-thermal" => &["temperature_millicelsius"],
        "core-power" => &["capacity_percent"],
        "core-pressure" => &[
            "some_avg10",
            "some_avg60",
            "some_avg300",
            "full_avg10",
            "full_avg60",
            "full_avg300",
        ],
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
            .is_some_and(|status| status.contains("unavailable"))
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
    use crate::snapshot::publish_current_snapshot;
    use crate::storage::{put_observed_state, record_event, NewEvent};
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
            sound_root: root.join("sys/class/sound"),
            input_root: root.join("sys/class/input"),
            usb_root: root.join("sys/bus/usb/devices"),
            mountinfo: root.join("proc/self/mountinfo"),
            pressure_root: root.join("proc/pressure"),
        }
    }

    fn write(path: &Path, value: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value).unwrap();
    }

    fn seed_minimal_core(paths: &CorePaths) {
        write(&paths.os_release, "ID=kubuntu\nVERSION_ID=26.04\n");
        write(&paths.kernel_release, "7.0.0-31-generic\n");
        write(&paths.boot_id, "11111111-2222-3333-4444-555555555555\n");
        write(&paths.dmi_root.join("sys_vendor"), "Example Vendor\n");
        write(&paths.cpuinfo, "processor : 0\nmodel name : Example CPU\n");
        write(&paths.meminfo, "MemTotal: 16000000 kB\n");
        fs::create_dir_all(&paths.block_root).unwrap();
        fs::create_dir_all(&paths.drm_root).unwrap();
        fs::create_dir_all(&paths.net_root).unwrap();
        fs::create_dir_all(&paths.power_root).unwrap();
        fs::create_dir_all(&paths.thermal_root).unwrap();
    }

    #[test]
    fn core_scan_persists_only_v2_namespace_and_preserves_v1_revision() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(&paths);

        let result = run_core_scan_with_paths(&database, "2026-09-20T20:00:00Z", &paths).unwrap();

        assert_eq!(result.v1_revision_before, 0);
        assert_eq!(result.v1_revision_after, 0);
        assert!(result.v2_revision > 0);
        assert!(get_v2_state(&database, "core-os", "system:os")
            .unwrap()
            .is_some());
        assert!(result.snapshot_path.exists());
        assert!(!database
            .parent()
            .unwrap()
            .join("export/current-v1.json")
            .exists());
    }

    #[test]
    fn core_scan_preserves_existing_v1_revision_and_snapshot_bytes() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(&paths);
        initialize_database(&database).unwrap();

        let runtime = serde_json::json!({
            "name": "rust",
            "version": "1.93.1",
            "executable_path": "/usr/bin/rustc",
            "real_path": "/usr/bin/rustc",
            "manager": "system",
            "source": "path",
            "scope": "system",
            "project": null,
            "active_on_path": true
        });
        put_observed_state(
            &database,
            "runtime",
            "runtime:test-rust",
            "2026-09-20T19:59:00Z",
            &runtime,
        )
        .unwrap();
        record_event(
            &database,
            NewEvent {
                occurred_at: "2026-09-20T19:59:00Z",
                recorded_at: "2026-09-20T19:59:00Z",
                event_type: "runtime_discovered",
                category: "software",
                subject: "runtime:test-rust",
                source: "statememory-scan",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&runtime),
                details: None,
                event_key: None,
            },
        )
        .unwrap();

        let v1_path = database.parent().unwrap().join("export/current-v1.json");
        publish_current_snapshot(&database, &v1_path, "2026-09-20T19:59:01Z").unwrap();
        let revision_before = current_revision(&database).unwrap();
        let snapshot_before = fs::read(&v1_path).unwrap();

        let result = run_core_scan_with_paths(&database, "2026-09-20T20:00:00Z", &paths).unwrap();

        assert_eq!(result.v1_revision_before, revision_before);
        assert_eq!(result.v1_revision_after, revision_before);
        assert_eq!(fs::read(&v1_path).unwrap(), snapshot_before);
        assert!(database
            .parent()
            .unwrap()
            .join("export/current-v2.json")
            .exists());
    }

    #[test]
    fn deferred_core_scan_persists_v2_state_without_publishing_snapshot() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(&paths);

        let result =
            run_core_scan_with_paths_deferred_snapshot(&database, "2026-09-20T20:00:00Z", &paths)
                .unwrap();

        assert!(result.v2_revision > 0);
        assert!(get_v2_state(&database, "core-os", "system:os")
            .unwrap()
            .is_some());
        assert!(!result.snapshot_path.exists());
    }

    #[test]
    fn invalid_observed_at_is_rejected_before_database_creation() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(&paths);

        assert!(run_core_scan_with_paths(&database, "not-a-timestamp", &paths).is_err());
        assert!(!database.exists());
    }

    #[test]
    fn power_capacity_only_change_does_not_advance_v2_history() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(&paths);

        let battery = paths.power_root.join("BAT0");
        write(&battery.join("type"), "Battery\n");
        write(&battery.join("capacity"), "80\n");
        let first = run_core_scan_with_paths(&database, "2026-09-20T20:00:00Z", &paths).unwrap();

        write(&battery.join("capacity"), "79\n");
        let second = run_core_scan_with_paths(&database, "2026-09-20T20:01:00Z", &paths).unwrap();

        assert_eq!(first.v2_revision, second.v2_revision);
        assert_eq!(
            get_v2_state(&database, "core-power", "power:BAT0")
                .unwrap()
                .unwrap()["capacity_percent"],
            79
        );
    }

    #[test]
    fn pressure_only_change_does_not_advance_v2_history() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(&paths);
        fs::create_dir_all(&paths.pressure_root).unwrap();

        for resource in ["cpu", "memory", "io"] {
            write(
                &paths.pressure_root.join(resource),
                "some avg10=0.10 avg60=0.20 avg300=0.30 total=10\n",
            );
        }
        let first = run_core_scan_with_paths(&database, "2026-09-20T20:00:00Z", &paths).unwrap();

        for resource in ["cpu", "memory", "io"] {
            write(
                &paths.pressure_root.join(resource),
                "some avg10=1.10 avg60=1.20 avg300=1.30 total=20\n",
            );
        }
        let second = run_core_scan_with_paths(&database, "2026-09-20T20:01:00Z", &paths).unwrap();

        assert_eq!(first.v2_revision, second.v2_revision);
        let pressure = get_v2_state(&database, "core-pressure", "pressure:cpu")
            .unwrap()
            .unwrap()["some_avg10"]
            .as_f64()
            .unwrap();
        assert!((pressure - 1.10).abs() < f64::EPSILON);
    }

    #[test]
    fn incomplete_collector_does_not_remove_previous_evidence() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(&paths);

        let device = paths.block_root.join("nvme0n1");
        write(&device.join("removable"), "0\n");
        write(&device.join("queue/rotational"), "0\n");
        write(&device.join("size"), "1000\n");

        run_core_scan_with_paths(&database, "2026-09-20T20:00:00Z", &paths).unwrap();
        assert_eq!(list_v2_states(&database, "core-storage").unwrap().len(), 1);

        fs::remove_dir_all(&paths.block_root).unwrap();
        run_core_scan_with_paths(&database, "2026-09-20T20:01:00Z", &paths).unwrap();

        assert_eq!(list_v2_states(&database, "core-storage").unwrap().len(), 1);
    }

    #[test]
    fn thermal_only_change_does_not_advance_v2_history() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let paths = paths(root.path());
        seed_minimal_core(&paths);

        let zone = paths.thermal_root.join("thermal_zone0");
        write(&zone.join("type"), "x86_pkg_temp\n");
        write(&zone.join("temp"), "45000\n");
        let first = run_core_scan_with_paths(&database, "2026-09-20T20:00:00Z", &paths).unwrap();

        write(&zone.join("temp"), "47000\n");
        let second = run_core_scan_with_paths(&database, "2026-09-20T20:01:00Z", &paths).unwrap();

        assert_eq!(first.v2_revision, second.v2_revision);
        assert_eq!(
            get_v2_state(&database, "core-thermal", "thermal:thermal_zone0")
                .unwrap()
                .unwrap()["temperature_millicelsius"],
            47000
        );
    }
}
