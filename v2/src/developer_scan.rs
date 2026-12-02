use crate::collectors::developer::{
    collect_developer_descriptors, DeveloperCollectorResult, DeveloperEvidence,
};
use crate::storage::{current_revision, StorageError};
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
pub struct DeveloperScanResult {
    pub evidence: usize,
    pub changes: usize,
    pub removals: usize,
    pub v1_revision_before: i64,
    pub v1_revision_after: i64,
    pub v2_revision: i64,
    pub snapshot_path: PathBuf,
}

#[derive(Debug)]
pub enum DeveloperScanError {
    Storage(StorageError),
    Snapshot(V2SnapshotError),
}

impl fmt::Display for DeveloperScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for DeveloperScanError {}

impl From<StorageError> for DeveloperScanError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<V2SnapshotError> for DeveloperScanError {
    fn from(value: V2SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

pub fn preview_developer_scan(
    database_path: &Path,
) -> Result<DeveloperCollectorResult, DeveloperScanError> {
    collect_developer_descriptors(database_path).map_err(DeveloperScanError::from)
}

pub fn run_developer_scan(
    database_path: &Path,
    observed_at: &str,
) -> Result<DeveloperScanResult, DeveloperScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        DeveloperScanError::Storage(StorageError::Invalid("invalid Developer scan observed_at"))
    })?;

    let result = collect_developer_descriptors(database_path)?;
    persist_developer_result(database_path, observed_at, result, true)
}

pub fn run_developer_scan_deferred_snapshot(
    database_path: &Path,
    observed_at: &str,
) -> Result<DeveloperScanResult, DeveloperScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        DeveloperScanError::Storage(StorageError::Invalid("invalid Developer scan observed_at"))
    })?;

    let result = collect_developer_descriptors(database_path)?;
    persist_developer_result(database_path, observed_at, result, false)
}

pub fn preview_developer_scan_rooted_guarded(
    database_path: &Path,
    root: &Path,
    guard: impl FnMut() -> bool,
) -> Result<DeveloperCollectorResult, DeveloperScanError> {
    crate::collectors::developer::collect_developer_descriptors_rooted_guarded(
        database_path,
        root,
        guard,
    )
    .map_err(DeveloperScanError::from)
}
pub fn run_developer_scan_rooted_guarded(
    database_path: &Path,
    root: &Path,
    observed_at: &str,
    guard: impl FnMut() -> bool,
    publish_snapshot: bool,
) -> Result<DeveloperScanResult, DeveloperScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        DeveloperScanError::Storage(StorageError::Invalid("invalid Developer scan observed_at"))
    })?;
    let result = preview_developer_scan_rooted_guarded(database_path, root, guard)?;
    persist_developer_result(database_path, observed_at, result, publish_snapshot)
}

fn persist_developer_result(
    database_path: &Path,
    observed_at: &str,
    result: DeveloperCollectorResult,
    publish_snapshot: bool,
) -> Result<DeveloperScanResult, DeveloperScanError> {
    initialize_v2_extension(database_path)?;
    let v1_revision_before = current_revision(database_path)?;
    let mut changes = 0_usize;
    let mut removals = 0_usize;

    let current_subjects = result
        .evidence
        .iter()
        .map(|item| item.subject.clone())
        .collect::<HashSet<_>>();

    for evidence in &result.evidence {
        let outcome = persist_evidence(database_path, observed_at, evidence)?;
        changes += if outcome { 1 } else { 0 };
    }

    if result.complete {
        for existing in list_v2_states(database_path, "developer-descriptors")? {
            if current_subjects.contains(&existing.subject) {
                continue;
            }
            remove_v2_observation(
                database_path,
                RemoveV2Observation {
                    state_type: "developer-descriptors",
                    subject: &existing.subject,
                    previous_state: &existing.state,
                    observed_at,
                    category: "project",
                    event_type: "developer_state_removed",
                    source: "statememory-v2-developer",
                },
            )?;
            removals += 1;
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

    Ok(DeveloperScanResult {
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
    evidence: &DeveloperEvidence,
) -> Result<bool, StorageError> {
    let outcome = record_v2_observation(
        database_path,
        "developer-descriptors",
        &evidence.subject,
        &evidence.state,
        observed_at,
        "project",
        "developer_state_discovered",
        "developer_state_changed",
        "statememory-v2-developer",
        &[],
    )?;
    Ok(outcome.changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
    use crate::storage::{
        delete_observed_state, initialize_database, put_collector_coverage, put_observed_state,
    };
    use crate::v2_storage::get_v2_state;
    use serde_json::json;
    use std::fs;
    use tempfile::tempdir;

    fn seed_project(database: &Path, project_path: &Path) {
        initialize_database(database).unwrap();
        put_observed_state(
            database,
            "project",
            "demo",
            "2026-09-20T20:00:00Z",
            &json!({
                "name": "demo",
                "path": project_path.to_string_lossy(),
                "types": ["rust"]
            }),
        )
        .unwrap();
        put_collector_coverage(
            database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-09-20T20:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn incomplete_descriptor_source_preserves_previous_complete_project() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM before").unwrap();
        fs::write(project.join("Makefile"), "all:").unwrap();
        let db = root.path().join("statememory.db");
        seed_project(&db, &project);
        run_developer_scan(&db, "2026-09-20T20:10:00Z").unwrap();
        let previous = get_v2_state(&db, "developer-descriptors", "developer-project:demo")
            .unwrap()
            .unwrap();
        fs::write(project.join("Dockerfile"), "FROM after").unwrap();
        fs::remove_file(project.join("Makefile")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", project.join("Makefile")).unwrap();
        let result = run_developer_scan(&db, "2026-09-20T20:11:00Z").unwrap();
        assert_eq!(result.changes, 0);
        assert_eq!(result.removals, 0);
        assert_eq!(
            get_v2_state(&db, "developer-descriptors", "developer-project:demo")
                .unwrap()
                .unwrap(),
            previous
        );
    }

    #[test]
    fn developer_scan_persists_only_v2_state_and_preserves_v1_revision() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:latest\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_project(&database, &project);
        let v1_before = current_revision(&database).unwrap();

        let result = run_developer_scan(&database, "2026-09-20T20:10:00Z").unwrap();

        assert_eq!(result.v1_revision_before, v1_before);
        assert_eq!(result.v1_revision_after, v1_before);
        assert!(result.v2_revision > 0);
        assert!(
            get_v2_state(&database, "developer-descriptors", "developer-project:demo")
                .unwrap()
                .is_some()
        );
        assert!(result.snapshot_path.exists());
    }

    #[test]
    fn deferred_developer_scan_persists_v2_state_without_publishing_snapshot() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:latest\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_project(&database, &project);

        let result =
            run_developer_scan_deferred_snapshot(&database, "2026-09-20T20:10:00Z").unwrap();

        assert!(result.v2_revision > 0);
        assert!(
            get_v2_state(&database, "developer-descriptors", "developer-project:demo")
                .unwrap()
                .is_some()
        );
        assert!(!result.snapshot_path.exists());
    }

    #[test]
    fn developer_descriptor_change_advances_v2_history() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:1\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_project(&database, &project);

        let first = run_developer_scan(&database, "2026-09-20T20:10:00Z").unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:2\n").unwrap();
        let second = run_developer_scan(&database, "2026-09-20T20:11:00Z").unwrap();

        assert!(second.v2_revision > first.v2_revision);
        assert_eq!(second.changes, 1);
    }

    #[test]
    fn degraded_project_coverage_with_zero_rows_preserves_previous_developer_state() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:latest\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_project(&database, &project);
        run_developer_scan(&database, "2026-09-20T20:10:00Z").unwrap();

        delete_observed_state(&database, "project", "demo").unwrap();
        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Degraded,
                Some("2026-09-20T20:00:00Z".to_owned()),
                Some("projects-root-partial".to_owned()),
            )
            .unwrap(),
        )
        .unwrap();

        let second = run_developer_scan(&database, "2026-09-20T20:11:00Z").unwrap();

        assert_eq!(second.evidence, 0);
        assert_eq!(second.removals, 0);
        assert!(
            get_v2_state(&database, "developer-descriptors", "developer-project:demo")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn healthy_zero_project_coverage_can_remove_previous_developer_state() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:latest\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_project(&database, &project);
        run_developer_scan(&database, "2026-09-20T20:10:00Z").unwrap();

        delete_observed_state(&database, "project", "demo").unwrap();
        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-09-20T20:10:30Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();

        let second = run_developer_scan(&database, "2026-09-20T20:11:00Z").unwrap();

        assert_eq!(second.evidence, 0);
        assert_eq!(second.removals, 1);
        assert!(
            get_v2_state(&database, "developer-descriptors", "developer-project:demo")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn degraded_collection_preserves_previous_developer_state() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:latest\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_project(&database, &project);
        run_developer_scan(&database, "2026-09-20T20:10:00Z").unwrap();

        fs::remove_dir_all(&project).unwrap();
        let second = run_developer_scan(&database, "2026-09-20T20:11:00Z").unwrap();

        assert_eq!(second.removals, 0);
        assert!(
            get_v2_state(&database, "developer-descriptors", "developer-project:demo")
                .unwrap()
                .is_some()
        );
    }
}
