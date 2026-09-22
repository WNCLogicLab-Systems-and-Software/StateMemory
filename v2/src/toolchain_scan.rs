use crate::collectors::toolchain::{
    collect_toolchain_context, ToolchainCollectorResult, ToolchainEvidence, TOOLCHAIN_STATE_TYPES,
};
use crate::storage::{current_revision, StorageError};
use crate::v2_observation::{record_v2_observation, remove_v2_observation, RemoveV2Observation};
use crate::v2_protocol::validate_v2_timestamp_text;
use crate::v2_snapshot::{publish_v2_snapshot, V2SnapshotError};
use crate::v2_storage::{
    initialize_v2_extension, list_v2_states, put_v2_coverage, v2_current_revision,
};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainScanResult {
    pub evidence: usize,
    pub changes: usize,
    pub removals: usize,
    pub v1_revision_before: i64,
    pub v1_revision_after: i64,
    pub v2_revision: i64,
    pub snapshot_path: PathBuf,
}

#[derive(Debug)]
pub enum ToolchainScanError {
    Storage(StorageError),
    Snapshot(V2SnapshotError),
}

impl fmt::Display for ToolchainScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for ToolchainScanError {}

impl From<StorageError> for ToolchainScanError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<V2SnapshotError> for ToolchainScanError {
    fn from(value: V2SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

pub fn preview_toolchain_scan(
    database_path: &Path,
    mise_executable: Option<&Path>,
) -> Result<ToolchainCollectorResult, ToolchainScanError> {
    collect_toolchain_context(database_path, mise_executable).map_err(ToolchainScanError::from)
}

pub fn run_toolchain_scan(
    database_path: &Path,
    observed_at: &str,
    mise_executable: Option<&Path>,
) -> Result<ToolchainScanResult, ToolchainScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        ToolchainScanError::Storage(StorageError::Invalid(
            "invalid toolchain scan observed_at",
        ))
    })?;

    let result = collect_toolchain_context(database_path, mise_executable)?;
    persist_toolchain_result(database_path, observed_at, result, true)
}

pub fn run_toolchain_scan_deferred_snapshot(
    database_path: &Path,
    observed_at: &str,
    mise_executable: Option<&Path>,
) -> Result<ToolchainScanResult, ToolchainScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        ToolchainScanError::Storage(StorageError::Invalid("invalid toolchain scan observed_at"))
    })?;

    let result = collect_toolchain_context(database_path, mise_executable)?;
    persist_toolchain_result(database_path, observed_at, result, false)
}

fn persist_toolchain_result(
    database_path: &Path,
    observed_at: &str,
    result: ToolchainCollectorResult,
    publish_snapshot: bool,
) -> Result<ToolchainScanResult, ToolchainScanError> {
    initialize_v2_extension(database_path)?;
    let v1_revision_before = current_revision(database_path)?;
    let mut changes = 0_usize;
    let mut removals = 0_usize;

    let mut current_subjects = BTreeMap::<String, HashSet<String>>::new();
    for evidence in &result.evidence {
        current_subjects
            .entry(evidence.state_type.clone())
            .or_default()
            .insert(evidence.subject.clone());
        changes += if persist_evidence(database_path, observed_at, evidence)? {
            1
        } else {
            0
        };
    }

    if result.complete {
        for state_type in TOOLCHAIN_STATE_TYPES {
            let subjects = current_subjects.get(*state_type);
            for existing in list_v2_states(database_path, state_type)? {
                if subjects.is_some_and(|subjects| subjects.contains(&existing.subject)) {
                    continue;
                }
                remove_v2_observation(
                    database_path,
                    RemoveV2Observation {
                        state_type,
                        subject: &existing.subject,
                        previous_state: &existing.state,
                        observed_at,
                        category: "toolchain",
                        event_type: "toolchain_state_removed",
                        source: "statememory-v2-toolchain",
                    },
                )?;
                removals += 1;
            }
        }
    }

    put_v2_coverage(
        database_path,
        &result.collector_id,
        if result.complete {
            "healthy"
        } else {
            "degraded"
        },
        observed_at,
        result.status.as_deref(),
    )?;

    let snapshot_path = database_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("export/current-v2.json");
    if publish_snapshot {
        publish_v2_snapshot(database_path, &snapshot_path, observed_at)?;
    }

    Ok(ToolchainScanResult {
        evidence: result.evidence.len(),
        changes,
        removals,
        v1_revision_before,
        v1_revision_after: current_revision(database_path)?,
        v2_revision: v2_current_revision(database_path)?,
        snapshot_path,
    })
}

fn persist_evidence(
    database_path: &Path,
    observed_at: &str,
    evidence: &ToolchainEvidence,
) -> Result<bool, StorageError> {
    let outcome = record_v2_observation(
        database_path,
        &evidence.state_type,
        &evidence.subject,
        &evidence.state,
        observed_at,
        "toolchain",
        "toolchain_state_discovered",
        "toolchain_state_changed",
        "statememory-v2-toolchain",
        &[],
    )?;
    Ok(outcome.changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
    use crate::storage::{
        initialize_database, put_collector_coverage, put_observed_state,
    };
    use crate::v2_storage::{get_v2_state, list_v2_coverage};
    use serde_json::json;
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::tempdir;

    fn healthy_coverage(database: &Path, collector: &str) {
        put_collector_coverage(
            database,
            &CoverageRecord::new(
                collector,
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-09-22T00:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    }

    fn seed_v1(database: &Path, project: &Path) {
        initialize_database(database).unwrap();
        put_observed_state(
            database,
            "project",
            "demo",
            "2026-09-22T00:00:00Z",
            &json!({"name":"demo","path":project.to_string_lossy(),"types":["node"]}),
        )
        .unwrap();
        put_observed_state(
            database,
            "runtime",
            "node-path",
            "2026-09-22T00:00:00Z",
            &json!({
                "name":"node",
                "version":"v20.19.5",
                "manager":"system",
                "source":"path",
                "active_on_path":true
            }),
        )
        .unwrap();
        for collector in [
            "projects",
            "path",
            "nvm",
            "uv",
            "rustup",
            "project-python-environments",
            "project-descriptors",
        ] {
            healthy_coverage(database, collector);
        }
    }

    fn fake_mise(path: &Path) {
        let mut file = fs::File::create(path).unwrap();
        file.write_all(
            br#"#!/bin/sh
case " $* " in
  *" --local "*)
    printf '%s\n' '{"node":[{"version":"22.14.0","requested_version":"22","install_path":"/private/project/node","source":{"MiseToml":"/private/project/mise.toml"},"installed":true,"active":true}]}'
    ;;
  *)
    printf '%s\n' '{"node":[{"version":"22.14.0","requested_version":"22","install_path":"/private/global/node","source":{"MiseToml":"/private/global/config.toml"},"installed":true,"active":true}]}'
    ;;
esac
"#,
        )
        .unwrap();
        let mut permissions = file.metadata().unwrap().permissions();
        permissions.set_mode(0o700);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn toolchain_scan_preserves_v1_and_publishes_bounded_v2_state() {
        let root = tempdir().unwrap();
        let project = root.path().join("Projects/demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("mise.toml"), "[tools]\nnode='22'\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_v1(&database, &project);
        let v1_before = current_revision(&database).unwrap();
        let mise = root.path().join("mise");
        fake_mise(&mise);

        let result =
            run_toolchain_scan(&database, "2026-09-22T00:10:00Z", Some(&mise)).unwrap();

        assert_eq!(result.v1_revision_before, v1_before);
        assert_eq!(result.v1_revision_after, v1_before);
        assert!(result.v2_revision > 0);
        assert!(result.snapshot_path.exists());

        let coverage = list_v2_coverage(&database).unwrap();
        assert!(coverage.iter().any(|record| {
            record.collector_id == "developer-toolchains"
                && record.coverage_status == "healthy"
        }));

        let snapshot = serde_json::from_slice::<serde_json::Value>(
            &fs::read(&result.snapshot_path).unwrap(),
        )
        .unwrap();
        assert_eq!(snapshot["profiles"], json!(["core", "developer"]));
        assert!(snapshot["states"]["developer-toolchain-mise"].is_array());
        assert!(snapshot["states"]["developer-toolchain-mise-project"].is_array());
        assert!(snapshot["states"]["developer-toolchain-path-active"].is_array());

        let serialized = snapshot.to_string();
        assert!(!serialized.contains("/private/"));
        assert!(!serialized.contains("install_path"));
    }

    #[test]
    fn degraded_collection_preserves_previous_toolchain_state() {
        let root = tempdir().unwrap();
        let project = root.path().join("Projects/demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("mise.toml"), "[tools]\nnode='22'\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_v1(&database, &project);
        let mise = root.path().join("mise");
        fake_mise(&mise);
        run_toolchain_scan(&database, "2026-09-22T00:10:00Z", Some(&mise)).unwrap();

        let subject = crate::v2_storage::list_v2_states(&database, "developer-toolchain-mise")
            .unwrap()[0]
            .subject
            .clone();

        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Degraded,
                Some("2026-09-22T00:11:00Z".to_owned()),
                Some("projects-root-partial".to_owned()),
            )
            .unwrap(),
        )
        .unwrap();
        fs::remove_file(&mise).unwrap();

        let result =
            run_toolchain_scan(&database, "2026-09-22T00:12:00Z", Some(&mise)).unwrap();

        assert_eq!(result.removals, 0);
        assert!(
            get_v2_state(&database, "developer-toolchain-mise", &subject)
                .unwrap()
                .is_some()
        );
    }
}
