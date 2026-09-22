use crate::collectors::context::{
    collect_context_snapshot, ContextCollectorResult, CONTEXT_STATE_SUBJECT, CONTEXT_STATE_TYPE,
};
use crate::storage::{current_revision, StorageError};
use crate::v2_observation::record_v2_observation;
use crate::v2_protocol::validate_v2_timestamp_text;
use crate::v2_snapshot::{publish_v2_snapshot, V2SnapshotError};
use crate::v2_storage::{
    get_v2_state, initialize_v2_extension, put_v2_coverage, put_v2_state, v2_current_revision,
};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextScanResult {
    pub evidence: usize,
    pub baselines: usize,
    pub transitions: usize,
    pub coverage_status: String,
    pub reason_code: Option<String>,
    pub v1_revision_before: i64,
    pub v1_revision_after: i64,
    pub v2_revision: i64,
    pub snapshot_path: PathBuf,
}

#[derive(Debug)]
pub enum ContextScanError {
    Storage(StorageError),
    Snapshot(V2SnapshotError),
}

impl fmt::Display for ContextScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for ContextScanError {}

impl From<StorageError> for ContextScanError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<V2SnapshotError> for ContextScanError {
    fn from(value: V2SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

pub fn preview_context_scan(snapshot_path: &Path) -> ContextCollectorResult {
    collect_context_snapshot(snapshot_path)
}

pub fn run_context_scan(
    database_path: &Path,
    snapshot_path: &Path,
    observed_at: &str,
) -> Result<ContextScanResult, ContextScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        ContextScanError::Storage(StorageError::Invalid("invalid Context scan observed_at"))
    })?;

    let result = collect_context_snapshot(snapshot_path);
    persist_context_result(database_path, observed_at, result, true)
}

pub fn run_context_scan_deferred_snapshot(
    database_path: &Path,
    snapshot_path: &Path,
    observed_at: &str,
) -> Result<ContextScanResult, ContextScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        ContextScanError::Storage(StorageError::Invalid("invalid Context scan observed_at"))
    })?;

    let result = collect_context_snapshot(snapshot_path);
    persist_context_result(database_path, observed_at, result, false)
}

fn persist_context_result(
    database_path: &Path,
    observed_at: &str,
    result: ContextCollectorResult,
    publish_snapshot: bool,
) -> Result<ContextScanResult, ContextScanError> {
    initialize_v2_extension(database_path)?;
    let v1_revision_before = current_revision(database_path)?;

    let mut evidence = 0_usize;
    let mut baselines = 0_usize;
    let mut transitions = 0_usize;

    if let Some(projection) = result.projection.as_ref() {
        evidence = 1;
        match get_v2_state(database_path, CONTEXT_STATE_TYPE, CONTEXT_STATE_SUBJECT)? {
            None => {
                put_v2_state(
                    database_path,
                    CONTEXT_STATE_TYPE,
                    CONTEXT_STATE_SUBJECT,
                    observed_at,
                    projection,
                )?;
                baselines = 1;
            }
            Some(previous) if previous == *projection => {
                put_v2_state(
                    database_path,
                    CONTEXT_STATE_TYPE,
                    CONTEXT_STATE_SUBJECT,
                    observed_at,
                    projection,
                )?;
            }
            Some(_) => {
                let outcome = record_v2_observation(
                    database_path,
                    CONTEXT_STATE_TYPE,
                    CONTEXT_STATE_SUBJECT,
                    projection,
                    observed_at,
                    "context",
                    "context_projection_observed",
                    "context_projection_changed",
                    "bjarki-context-snapshot",
                    &[],
                )?;
                transitions = if outcome.changed { 1 } else { 0 };
            }
        }
    }

    put_v2_coverage(
        database_path,
        &result.collector_id,
        &result.coverage_status,
        observed_at,
        result.reason_code.as_deref(),
    )?;

    let snapshot_export_path = database_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("export/current-v2.json");
    if publish_snapshot {
        publish_v2_snapshot(database_path, &snapshot_export_path, observed_at)?;
    }

    Ok(ContextScanResult {
        evidence,
        baselines,
        transitions,
        coverage_status: result.coverage_status,
        reason_code: result.reason_code,
        v1_revision_before,
        v1_revision_after: current_revision(database_path)?,
        v2_revision: v2_current_revision(database_path)?,
        snapshot_path: snapshot_export_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::initialize_database;
    use crate::v2_storage::{get_v2_state, list_v2_coverage};
    use serde_json::{json, Value};
    use std::fs;
    use tempfile::tempdir;

    fn valid_snapshot() -> Value {
        json!({
            "protocol": "bjarki-context",
            "schema_version": 1,
            "context_id": "ctx-fixture",
            "generated_at": "2026-08-20T06:00:00Z",
            "activity": {
                "id": "activity-dev",
                "name": "Development",
                "profile_id": "development",
                "source": "kde",
                "observed_at": "2026-08-20T06:00:00Z"
            },
            "machine": {
                "id": "gaming-pc",
                "display_name": "Gaming PC",
                "recognition": "automatic",
                "enrollment_status": "enrolled",
                "hardware_profile": {}
            },
            "project": {
                "active": null,
                "detected": null,
                "mismatch": false,
                "ambiguous": false
            },
            "workspace": {
                "profile_id": "development",
                "mode": "development",
                "preferred_tools": [],
                "restore_profile": "development-default"
            },
            "evidence": {
                "project_detection": {
                    "confidence": "unknown",
                    "signals": [],
                    "last_updated": "2026-08-20T06:00:00Z"
                }
            },
            "health": {
                "status": "current",
                "activity": "current",
                "machine": "current",
                "project": "unknown",
                "detectors": "current"
            }
        })
    }

    fn write_snapshot(path: &Path, value: &Value) {
        fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
    }

    #[test]
    fn startup_baseline_persists_without_inventing_history() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        let context = root.path().join("context.json");
        write_snapshot(&context, &valid_snapshot());
        let source_bytes = fs::read(&context).unwrap();

        let v1_before = current_revision(&database).unwrap();
        let result =
            run_context_scan(&database, &context, "2026-09-22T05:30:00Z").unwrap();

        assert_eq!(result.evidence, 1);
        assert_eq!(result.baselines, 1);
        assert_eq!(result.transitions, 0);
        assert_eq!(result.v2_revision, 0);
        assert_eq!(result.v1_revision_before, v1_before);
        assert_eq!(result.v1_revision_after, v1_before);
        assert!(result.snapshot_path.exists());
        assert_eq!(fs::read(&context).unwrap(), source_bytes);
        assert!(
            get_v2_state(&database, CONTEXT_STATE_TYPE, CONTEXT_STATE_SUBJECT)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn duplicate_snapshot_refreshes_observation_without_fake_history() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        let context = root.path().join("context.json");
        write_snapshot(&context, &valid_snapshot());

        run_context_scan(&database, &context, "2026-09-22T05:30:00Z").unwrap();
        let before_revision = v2_current_revision(&database).unwrap();

        let mut restarted = valid_snapshot();
        restarted["context_id"] = json!("ctx-after-restart");
        restarted["generated_at"] = json!("2026-08-20T06:02:00Z");
        restarted["activity"]["observed_at"] = json!("2026-08-20T06:02:00Z");
        restarted["evidence"]["project_detection"]["last_updated"] =
            json!("2026-08-20T06:02:00Z");
        write_snapshot(&context, &restarted);

        let second =
            run_context_scan(&database, &context, "2026-09-22T05:31:00Z").unwrap();

        assert_eq!(second.baselines, 0);
        assert_eq!(second.transitions, 0);
        assert_eq!(second.v2_revision, before_revision);
    }

    #[test]
    fn one_meaningful_projection_change_creates_one_bounded_transition() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        let context = root.path().join("context.json");
        let first = valid_snapshot();
        write_snapshot(&context, &first);
        run_context_scan(&database, &context, "2026-09-22T05:30:00Z").unwrap();

        let mut second = first.clone();
        second["context_id"] = json!("ctx-next");
        second["generated_at"] = json!("2026-08-20T06:01:00Z");
        second["activity"]["name"] = json!("Renamed Development");
        second["activity"]["profile_id"] = json!("personal");
        second["workspace"]["profile_id"] = json!("personal");
        write_snapshot(&context, &second);

        let result =
            run_context_scan(&database, &context, "2026-09-22T05:31:00Z").unwrap();

        assert_eq!(result.baselines, 0);
        assert_eq!(result.transitions, 1);
        assert_eq!(result.v2_revision, 1);
        let state = get_v2_state(&database, CONTEXT_STATE_TYPE, CONTEXT_STATE_SUBJECT)
            .unwrap()
            .unwrap();
        assert_eq!(state["profile"]["profile_id"], "personal");
        assert!(!state.to_string().contains("Renamed Development"));
    }

    #[test]
    fn unavailable_or_invalid_context_preserves_prior_projection_and_reports_coverage() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        let context = root.path().join("context.json");
        write_snapshot(&context, &valid_snapshot());

        run_context_scan(&database, &context, "2026-09-22T05:30:00Z").unwrap();
        let baseline = get_v2_state(&database, CONTEXT_STATE_TYPE, CONTEXT_STATE_SUBJECT)
            .unwrap()
            .unwrap();

        fs::write(&context, b"{").unwrap();
        let invalid =
            run_context_scan(&database, &context, "2026-09-22T05:31:00Z").unwrap();
        assert_eq!(invalid.coverage_status, "degraded");
        assert_eq!(invalid.transitions, 0);
        assert_eq!(
            get_v2_state(&database, CONTEXT_STATE_TYPE, CONTEXT_STATE_SUBJECT)
                .unwrap()
                .unwrap(),
            baseline
        );

        fs::remove_file(&context).unwrap();
        let unavailable =
            run_context_scan(&database, &context, "2026-09-22T05:32:00Z").unwrap();
        assert_eq!(unavailable.coverage_status, "unavailable");
        assert_eq!(unavailable.transitions, 0);
        assert_eq!(
            get_v2_state(&database, CONTEXT_STATE_TYPE, CONTEXT_STATE_SUBJECT)
                .unwrap()
                .unwrap(),
            baseline
        );

        let coverage = list_v2_coverage(&database).unwrap();
        let record = coverage
            .iter()
            .find(|record| record.collector_id == "context-bjarki")
            .unwrap();
        assert_eq!(record.coverage_status, "unavailable");
        assert_eq!(
            record.reason_code.as_deref(),
            Some("context-snapshot-unavailable")
        );

        let mut recovered_snapshot = valid_snapshot();
        recovered_snapshot["context_id"] = json!("ctx-reconnected");
        recovered_snapshot["activity"]["profile_id"] = json!("personal");
        recovered_snapshot["workspace"]["profile_id"] = json!("personal");
        write_snapshot(&context, &recovered_snapshot);

        let recovered =
            run_context_scan(&database, &context, "2026-09-22T05:33:00Z").unwrap();
        assert_eq!(recovered.coverage_status, "healthy");
        assert_eq!(recovered.transitions, 1);
        let state = get_v2_state(&database, CONTEXT_STATE_TYPE, CONTEXT_STATE_SUBJECT)
            .unwrap()
            .unwrap();
        assert_eq!(state["profile"]["profile_id"], "personal");
    }
}
