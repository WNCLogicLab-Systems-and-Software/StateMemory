use crate::collectors::gaming::{
    collect_gaming, GamingCollectorResult, GamingPaths, GAMING_PLATFORM_COLLECTOR_ID,
    GAMING_PROTON_COLLECTOR_ID, GAMING_WINE_COLLECTOR_ID,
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
pub struct GamingScanResult {
    pub evidence: usize,
    pub changes: usize,
    pub removals: usize,
    pub v1_revision_before: i64,
    pub v1_revision_after: i64,
    pub v2_revision: i64,
    pub snapshot_path: PathBuf,
}

#[derive(Debug)]
pub enum GamingScanError {
    Storage(StorageError),
    Snapshot(V2SnapshotError),
}

impl fmt::Display for GamingScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for GamingScanError {}

impl From<StorageError> for GamingScanError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<V2SnapshotError> for GamingScanError {
    fn from(value: V2SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

pub fn run_gaming_scan(
    database_path: &Path,
    observed_at: &str,
) -> Result<GamingScanResult, GamingScanError> {
    run_gaming_scan_with_paths(database_path, observed_at, &GamingPaths::default(), true)
}

pub fn run_gaming_scan_deferred_snapshot(
    database_path: &Path,
    observed_at: &str,
) -> Result<GamingScanResult, GamingScanError> {
    run_gaming_scan_with_paths(database_path, observed_at, &GamingPaths::default(), false)
}

pub fn run_gaming_scan_with_paths(
    database_path: &Path,
    observed_at: &str,
    paths: &GamingPaths,
    publish_snapshot: bool,
) -> Result<GamingScanResult, GamingScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        GamingScanError::Storage(StorageError::Invalid("invalid Gaming scan observed_at"))
    })?;

    let results = collect_gaming(paths);
    persist_gaming_results(database_path, observed_at, results, publish_snapshot)
}

fn persist_gaming_results(
    database_path: &Path,
    observed_at: &str,
    results: Vec<GamingCollectorResult>,
    publish_snapshot: bool,
) -> Result<GamingScanResult, GamingScanError> {
    initialize_v2_extension(database_path)?;
    let v1_revision_before = current_revision(database_path)?;
    let mut evidence_count = 0_usize;
    let mut changes = 0_usize;
    let mut removals = 0_usize;

    for result in results {
        let current_subjects = result
            .evidence
            .iter()
            .map(|item| item.subject.clone())
            .collect::<HashSet<_>>();

        for item in &result.evidence {
            evidence_count += 1;
            let outcome = record_v2_observation(
                database_path,
                &item.state_type,
                &item.subject,
                &item.state,
                observed_at,
                "gaming",
                "gaming_state_discovered",
                "gaming_state_changed",
                "statememory-v2-gaming",
                &[],
            )?;
            if outcome.changed {
                changes += 1;
            }
        }

        let state_type = match result.collector_id.as_str() {
            GAMING_PLATFORM_COLLECTOR_ID => "gaming-platform",
            GAMING_PROTON_COLLECTOR_ID => "gaming-runtime",
            GAMING_WINE_COLLECTOR_ID => "gaming-runtime",
            _ => "gaming-platform",
        };

        if result.complete {
            for existing in list_v2_states(database_path, state_type)? {
                if existing
                    .subject
                    .starts_with(collector_prefix(&result.collector_id))
                    && !current_subjects.contains(&existing.subject)
                {
                    remove_v2_observation(
                        database_path,
                        RemoveV2Observation {
                            state_type,
                            subject: &existing.subject,
                            previous_state: &existing.state,
                            observed_at,
                            category: "gaming",
                            event_type: "gaming_state_removed",
                            source: "statememory-v2-gaming",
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
    }

    let snapshot_path = database_path
        .parent()
        .and_then(Path::parent)
        .unwrap_or(database_path)
        .join("snapshots/v2-state.json");

    if publish_snapshot {
        publish_v2_snapshot(database_path, &snapshot_path, observed_at)?;
    }

    Ok(GamingScanResult {
        evidence: evidence_count,
        changes,
        removals,
        v1_revision_before,
        v1_revision_after: current_revision(database_path)?,
        v2_revision: v2_current_revision(database_path)?,
        snapshot_path,
    })
}

fn collector_prefix(collector_id: &str) -> &'static str {
    match collector_id {
        GAMING_PLATFORM_COLLECTOR_ID => "platform:steam",
        GAMING_PROTON_COLLECTOR_ID => "runtime:proton",
        GAMING_WINE_COLLECTOR_ID => "runtime:wine",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::initialize_database;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn gaming_scan_persists_v2_states_and_coverage_without_affecting_v1() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();

        let home = root.path().join("user");
        let steam = home.join(".local/share/Steam");
        let proton = steam.join("steamapps/common/Proton 9.0");
        fs::create_dir_all(&proton).unwrap();

        let paths = GamingPaths {
            home,
            path_search: Some(Vec::new()),
        };

        let result =
            run_gaming_scan_with_paths(&database, "2026-09-22T22:30:00Z", &paths, false).unwrap();

        assert_eq!(result.v1_revision_before, result.v1_revision_after);
        assert!(result.evidence >= 2);
        assert_eq!(result.changes, result.evidence);

        let states = list_v2_states(&database, "gaming-runtime").unwrap();
        assert!(states
            .iter()
            .any(|s| s.subject == "runtime:proton:Proton 9.0"));
    }
}
