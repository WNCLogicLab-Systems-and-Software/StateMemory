use crate::storage::{get_developer_observed_state, StorageError};
use crate::v2_protocol::{validate_v2_subject_text, validate_v2_timestamp_text};
use crate::v2_storage::{initialize_v2_extension, record_v2_event, NewV2Event};
use serde_json::json;
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectOutcomeKind {
    Build,
    Tests,
}

impl ProjectOutcomeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Tests => "tests",
        }
    }

    pub fn parse(value: &str) -> Result<Self, ProjectOutcomeError> {
        match value {
            "build" => Ok(Self::Build),
            "tests" => Ok(Self::Tests),
            _ => Err(ProjectOutcomeError::Invalid(
                "project outcome kind must be build or tests",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectOutcomeStatus {
    Failed,
    Degraded,
}

impl ProjectOutcomeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Degraded => "degraded",
        }
    }

    pub fn parse(value: &str) -> Result<Self, ProjectOutcomeError> {
        match value {
            "failed" => Ok(Self::Failed),
            "degraded" => Ok(Self::Degraded),
            _ => Err(ProjectOutcomeError::Invalid(
                "project outcome status must be failed or degraded",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProjectOutcomeRequest<'a> {
    pub project_id: &'a str,
    pub observed_at: &'a str,
    pub kind: ProjectOutcomeKind,
    pub status: ProjectOutcomeStatus,
    pub source_label: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectOutcomeRecord {
    pub event_id: i64,
    pub project_id: String,
    pub observed_at: String,
    pub kind: String,
    pub status: String,
    pub source_label: String,
}

#[derive(Debug)]
pub enum ProjectOutcomeError {
    Storage(StorageError),
    Invalid(&'static str),
    ProjectNotObserved(String),
}

impl fmt::Display for ProjectOutcomeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
            Self::ProjectNotObserved(project) => {
                write!(
                    formatter,
                    "project has no observed StateMemory state: {project}"
                )
            }
        }
    }
}

impl std::error::Error for ProjectOutcomeError {}

impl From<StorageError> for ProjectOutcomeError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

pub fn record_project_outcome(
    database_path: &Path,
    request: ProjectOutcomeRequest<'_>,
) -> Result<ProjectOutcomeRecord, ProjectOutcomeError> {
    validate_v2_subject_text(request.project_id)
        .map_err(|_| ProjectOutcomeError::Invalid("invalid project outcome subject"))?;
    validate_v2_timestamp_text(request.observed_at)
        .map_err(|_| ProjectOutcomeError::Invalid("invalid project outcome timestamp"))?;
    validate_source_label(request.source_label)?;

    if get_developer_observed_state(database_path, "project", request.project_id)?.is_none() {
        return Err(ProjectOutcomeError::ProjectNotObserved(
            request.project_id.to_owned(),
        ));
    }

    initialize_v2_extension(database_path)?;
    let state = json!({
        "kind": request.kind.as_str(),
        "status": request.status.as_str(),
        "source_label": request.source_label,
    });
    let event_id = record_v2_event(
        database_path,
        NewV2Event {
            occurred_at: request.observed_at,
            recorded_at: request.observed_at,
            event_type: "project_outcome_observed",
            category: "project",
            subject: request.project_id,
            source: "statememory-v2-project-outcome",
            confidence: "direct",
            before_state: None,
            after_state: Some(&state),
            details: None,
        },
    )?;

    Ok(ProjectOutcomeRecord {
        event_id,
        project_id: request.project_id.to_owned(),
        observed_at: request.observed_at.to_owned(),
        kind: request.kind.as_str().to_owned(),
        status: request.status.as_str().to_owned(),
        source_label: request.source_label.to_owned(),
    })
}

fn validate_source_label(value: &str) -> Result<(), ProjectOutcomeError> {
    if value.is_empty() || value.len() > 64 {
        return Err(ProjectOutcomeError::Invalid(
            "project outcome source label must be 1-64 bytes",
        ));
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(ProjectOutcomeError::Invalid(
            "project outcome source label contains unsupported characters",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{initialize_database, put_observed_state};
    use crate::v2_storage::v2_current_revision;
    use rusqlite::Connection;
    use serde_json::json;
    use tempfile::tempdir;

    fn seed_project(database: &Path) {
        initialize_database(database).unwrap();
        put_observed_state(
            database,
            "project",
            "demo",
            "2026-09-20T20:00:00Z",
            &json!({
                "name": "demo",
                "path": "/tmp/demo",
                "types": ["rust"]
            }),
        )
        .unwrap();
    }

    #[test]
    fn project_outcome_requires_existing_observed_project() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let error = record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "missing",
                observed_at: "2026-09-20T20:10:00Z",
                kind: ProjectOutcomeKind::Tests,
                status: ProjectOutcomeStatus::Failed,
                source_label: "cargo-test",
            },
        )
        .unwrap_err();
        assert!(matches!(error, ProjectOutcomeError::ProjectNotObserved(_)));
    }

    #[test]
    fn project_outcome_records_bounded_failure_without_logs_or_commands() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);

        let outcome = record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:10:00Z",
                kind: ProjectOutcomeKind::Tests,
                status: ProjectOutcomeStatus::Failed,
                source_label: "cargo-test",
            },
        )
        .unwrap();

        let connection = Connection::open(&database).unwrap();
        let after_state: String = connection
            .query_row(
                "SELECT after_state FROM v2_events WHERE id = ?",
                [outcome.event_id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(after_state.contains("cargo-test"));
        assert!(after_state.contains("failed"));
        for forbidden in ["stdout", "stderr", "command", "log", "message", "reason"] {
            assert!(!after_state.contains(forbidden));
        }
    }

    #[test]
    fn identical_outcome_observation_is_idempotent() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);

        let request = ProjectOutcomeRequest {
            project_id: "demo",
            observed_at: "2026-09-20T20:10:00Z",
            kind: ProjectOutcomeKind::Build,
            status: ProjectOutcomeStatus::Degraded,
            source_label: "cargo-build",
        };
        let first = record_project_outcome(&database, request).unwrap();
        let second = record_project_outcome(&database, request).unwrap();

        assert_eq!(first.event_id, second.event_id);
        assert_eq!(v2_current_revision(&database).unwrap(), first.event_id);
    }

    #[test]
    fn source_label_rejects_free_form_text() {
        for source_label in [
            "",
            "cargo test --all",
            "failure: secret detail",
            "contains/slash",
            "contains@symbol",
        ] {
            assert!(
                validate_source_label(source_label).is_err(),
                "{source_label}"
            );
        }
        assert!(validate_source_label("cargo-test").is_ok());
        assert!(validate_source_label("pytest_8.4").is_ok());
    }
}
