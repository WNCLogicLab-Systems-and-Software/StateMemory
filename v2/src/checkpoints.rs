use crate::storage::{
    current_revision, get_observed_state, list_observed_states, StorageError,
};
use crate::v2_protocol::{
    validate_v2_label_text, validate_v2_structural_object, validate_v2_subject_text,
    validate_v2_timestamp_text,
};
use crate::v2_storage::{
    initialize_v2_extension, record_v2_event, v2_current_revision, NewV2Event,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::Path;

const MAX_RUNTIME_EVIDENCE: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointSuccessSource {
    ExplicitUser,
    BuildPassed,
    TestsPassed,
    BuildAndTestsPassed,
}

impl CheckpointSuccessSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ExplicitUser => "explicit-user",
            Self::BuildPassed => "build-passed",
            Self::TestsPassed => "tests-passed",
            Self::BuildAndTestsPassed => "build-and-tests-passed",
        }
    }

    pub fn parse(value: &str) -> Result<Self, CheckpointError> {
        match value {
            "explicit-user" => Ok(Self::ExplicitUser),
            "build-passed" => Ok(Self::BuildPassed),
            "tests-passed" => Ok(Self::TestsPassed),
            "build-and-tests-passed" => Ok(Self::BuildAndTestsPassed),
            _ => Err(CheckpointError::Invalid(
                "unsupported checkpoint success source",
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectCheckpoint {
    pub checkpoint_id: String,
    pub project_id: String,
    pub observed_at: String,
    pub status: String,
    pub success_source: String,
    pub v1_revision: i64,
    pub v2_revision: i64,
    pub evidence: Value,
    pub evidence_hash: String,
}

#[derive(Debug, Clone, Copy)]
pub struct ProjectCheckpointRequest<'a> {
    pub project_id: &'a str,
    pub observed_at: &'a str,
    pub success_source: CheckpointSuccessSource,
}

#[derive(Debug)]
pub enum CheckpointError {
    Storage(StorageError),
    Sql(rusqlite::Error),
    Json(serde_json::Error),
    Invalid(&'static str),
    ProjectNotObserved(String),
}

impl fmt::Display for CheckpointError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Sql(error) => write!(formatter, "{error}"),
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
            Self::ProjectNotObserved(project) => {
                write!(formatter, "project has no observed StateMemory state: {project}")
            }
        }
    }
}

impl std::error::Error for CheckpointError {}

impl From<StorageError> for CheckpointError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<rusqlite::Error> for CheckpointError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sql(value)
    }
}

impl From<serde_json::Error> for CheckpointError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

pub fn record_project_checkpoint(
    database_path: &Path,
    request: ProjectCheckpointRequest<'_>,
) -> Result<ProjectCheckpoint, CheckpointError> {
    validate_v2_subject_text(request.project_id)
        .map_err(|_| CheckpointError::Invalid("invalid project checkpoint subject"))?;
    validate_v2_timestamp_text(request.observed_at)
        .map_err(|_| CheckpointError::Invalid("invalid project checkpoint timestamp"))?;
    validate_v2_label_text(request.success_source.as_str())
        .map_err(|_| CheckpointError::Invalid("invalid checkpoint success source"))?;

    initialize_v2_extension(database_path)?;

    let project_state = get_observed_state(database_path, "project", request.project_id)?
        .ok_or_else(|| CheckpointError::ProjectNotObserved(request.project_id.to_owned()))?;
    let project_environment =
        get_observed_state(database_path, "project_environment", request.project_id)?;
    let runtime_evidence = runtime_evidence(database_path, request.project_id)?;

    let git_head = project_state
        .get("git")
        .and_then(Value::as_object)
        .and_then(|git| git.get("head"))
        .and_then(Value::as_str)
        .filter(|head| head.len() == 40 && head.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(ToOwned::to_owned);

    let evidence = json!({
        "project_state_hash": hash_json(&project_state)?,
        "project_environment_hash": project_environment
            .as_ref()
            .map(hash_json)
            .transpose()?,
        "git_head": git_head,
        "runtime_evidence": runtime_evidence,
    });
    validate_v2_structural_object(&evidence)
        .map_err(|_| CheckpointError::Invalid("checkpoint evidence violates V2 privacy protocol"))?;
    let evidence_hash = hash_json(&evidence)?;
    let v1_revision = current_revision(database_path)?;
    let v2_revision = v2_current_revision(database_path)?;

    let checkpoint_id = checkpoint_id(
        request.project_id,
        request.observed_at,
        request.success_source.as_str(),
        &evidence_hash,
    );

    let connection = Connection::open(database_path)?;
    let inserted = connection.execute(
        "
        INSERT INTO v2_checkpoints (
            checkpoint_id, checkpoint_type, subject, observed_at, status,
            success_source, v1_revision, v2_revision, evidence_json, evidence_hash
        ) VALUES (?, 'project', ?, ?, 'known_good', ?, ?, ?, ?, ?)
        ON CONFLICT(checkpoint_id) DO NOTHING
        ",
        params![
            checkpoint_id,
            request.project_id,
            request.observed_at,
            request.success_source.as_str(),
            v1_revision,
            v2_revision,
            serde_json::to_string(&evidence)?,
            evidence_hash,
        ],
    )? > 0;

    if !inserted {
        return get_project_checkpoint(database_path, &checkpoint_id)?.ok_or(
            CheckpointError::Invalid("checkpoint conflict did not resolve to durable row"),
        );
    }

    let event_state = json!({
        "checkpoint_id": checkpoint_id,
        "checkpoint_type": "project",
        "status": "known_good",
        "success_source": request.success_source.as_str(),
        "baseline_v1_revision": v1_revision,
        "baseline_v2_revision": v2_revision,
        "evidence_hash": evidence_hash,
    });
    record_v2_event(
        database_path,
        NewV2Event {
            occurred_at: request.observed_at,
            recorded_at: request.observed_at,
            event_type: "project_checkpoint_recorded",
            category: "project",
            subject: request.project_id,
            source: "statememory-v2-checkpoints",
            confidence: "direct",
            before_state: None,
            after_state: Some(&event_state),
            details: None,
        },
    )?;

    get_project_checkpoint(database_path, &checkpoint_id)?.ok_or(CheckpointError::Invalid(
        "checkpoint insert completed without durable row",
    ))
}

pub fn latest_project_checkpoint(
    database_path: &Path,
    project_id: &str,
) -> Result<Option<ProjectCheckpoint>, CheckpointError> {
    validate_v2_subject_text(project_id)
        .map_err(|_| CheckpointError::Invalid("invalid project checkpoint subject"))?;
    let connection = Connection::open(database_path)?;
    let has_table: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_checkpoints')",
        [],
        |row| row.get(0),
    )?;
    if !has_table {
        return Ok(None);
    }

    connection
        .query_row(
            "
            SELECT checkpoint_id, subject, observed_at, status, success_source,
                   v1_revision, v2_revision, evidence_json, evidence_hash
            FROM v2_checkpoints
            WHERE checkpoint_type = 'project' AND subject = ?
            ORDER BY observed_at DESC, id DESC
            LIMIT 1
            ",
            params![project_id],
            decode_checkpoint_row,
        )
        .optional()
        .map_err(CheckpointError::from)
}

pub fn get_project_checkpoint(
    database_path: &Path,
    checkpoint_id: &str,
) -> Result<Option<ProjectCheckpoint>, CheckpointError> {
    validate_v2_label_text(checkpoint_id)
        .map_err(|_| CheckpointError::Invalid("invalid checkpoint id"))?;
    let connection = Connection::open(database_path)?;
    connection
        .query_row(
            "
            SELECT checkpoint_id, subject, observed_at, status, success_source,
                   v1_revision, v2_revision, evidence_json, evidence_hash
            FROM v2_checkpoints
            WHERE checkpoint_id = ? AND checkpoint_type = 'project'
            ",
            params![checkpoint_id],
            decode_checkpoint_row,
        )
        .optional()
        .map_err(CheckpointError::from)
}

fn runtime_evidence(
    database_path: &Path,
    project_id: &str,
) -> Result<Vec<Value>, CheckpointError> {
    let mut evidence = list_observed_states(database_path, "runtime")?
        .into_iter()
        .filter(|(_, state)| {
            state.get("project").and_then(Value::as_str) == Some(project_id)
                || state
                    .get("active_on_path")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
        })
        .map(|(subject, state)| {
            Ok(json!({
                "subject": subject,
                "state_hash": hash_json(&state)?,
            }))
        })
        .collect::<Result<Vec<_>, CheckpointError>>()?;

    evidence.sort_by_key(|entry| {
        entry
            .get("subject")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    });
    evidence.truncate(MAX_RUNTIME_EVIDENCE);
    Ok(evidence)
}

fn decode_checkpoint_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectCheckpoint> {
    let evidence_json: String = row.get(7)?;
    let evidence = serde_json::from_str(&evidence_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            evidence_json.len(),
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })?;

    Ok(ProjectCheckpoint {
        checkpoint_id: row.get(0)?,
        project_id: row.get(1)?,
        observed_at: row.get(2)?,
        status: row.get(3)?,
        success_source: row.get(4)?,
        v1_revision: row.get(5)?,
        v2_revision: row.get(6)?,
        evidence,
        evidence_hash: row.get(8)?,
    })
}

fn checkpoint_id(
    project_id: &str,
    observed_at: &str,
    success_source: &str,
    evidence_hash: &str,
) -> String {
    let payload =
        format!("project\0{project_id}\0{observed_at}\0{success_source}\0{evidence_hash}");
    let digest = Sha256::digest(payload.as_bytes());
    let suffix = digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("pcp-{suffix}")
}

fn hash_json(value: &Value) -> Result<String, CheckpointError> {
    let bytes = serde_json::to_vec(value)?;
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{initialize_database, put_observed_state};
    use crate::v2_storage::V2_EXTENSION_SCHEMA_VERSION;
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
                "path": "/home/user/Projects/demo",
                "types": ["rust"],
                "git": {
                    "is_repo": true,
                    "branch": "main",
                    "head": "0123456789abcdef0123456789abcdef01234567",
                    "last_commit_at": "2026-09-20T19:59:00Z",
                    "remote": "https://example.invalid/demo.git",
                    "dirty": false
                }
            }),
        )
        .unwrap();
        put_observed_state(
            database,
            "project_environment",
            "demo",
            "2026-09-20T20:00:00Z",
            &json!({
                "project": "demo",
                "project_path": "/home/user/Projects/demo",
                "descriptors": [{
                    "path": "Cargo.toml",
                    "size": 100,
                    "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "requirements": {}
                }]
            }),
        )
        .unwrap();
        put_observed_state(
            database,
            "runtime",
            "runtime:rustc",
            "2026-09-20T20:00:00Z",
            &json!({
                "name": "rustc",
                "version": "rustc 1.93.1",
                "active_on_path": true,
                "project": null
            }),
        )
        .unwrap();
    }

    #[test]
    fn checkpoint_requires_existing_project_observation() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let error = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "missing",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::ExplicitUser,
            },
        )
        .unwrap_err();
        assert!(matches!(error, CheckpointError::ProjectNotObserved(_)));
    }

    #[test]
    fn project_checkpoint_stores_hashes_not_project_contents() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);

        let checkpoint = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::BuildAndTestsPassed,
            },
        )
        .unwrap();

        assert_eq!(checkpoint.status, "known_good");
        assert_eq!(checkpoint.success_source, "build-and-tests-passed");
        assert_eq!(
            checkpoint.evidence["git_head"],
            "0123456789abcdef0123456789abcdef01234567"
        );
        let serialized = checkpoint.evidence.to_string();
        assert!(!serialized.contains("/home/user/Projects/demo"));
        assert!(!serialized.contains("example.invalid"));
        assert!(serialized.contains("project_state_hash"));
        assert!(serialized.contains("runtime_evidence"));
    }

    #[test]
    fn identical_checkpoint_request_is_idempotent() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);

        let request = ProjectCheckpointRequest {
            project_id: "demo",
            observed_at: "2026-09-20T20:05:00Z",
            success_source: CheckpointSuccessSource::TestsPassed,
        };
        let first = record_project_checkpoint(&database, request).unwrap();
        let second = record_project_checkpoint(&database, request).unwrap();

        assert_eq!(first.checkpoint_id, second.checkpoint_id);
        let connection = Connection::open(&database).unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM v2_checkpoints", [], |row| row.get(0))
            .unwrap();
        let events: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM v2_events WHERE event_type = 'project_checkpoint_recorded'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(events, 1);
    }

    #[test]
    fn latest_checkpoint_returns_newest_known_good_state() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);

        let first = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::BuildPassed,
            },
        )
        .unwrap();
        let second = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:06:00Z",
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();

        let latest = latest_project_checkpoint(&database, "demo")
            .unwrap()
            .unwrap();
        assert_ne!(first.checkpoint_id, second.checkpoint_id);
        assert_eq!(latest.checkpoint_id, second.checkpoint_id);
    }

    #[test]
    fn checkpoint_advances_only_v2_history_revision() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);
        initialize_v2_extension(&database).unwrap();

        let v1_before = current_revision(&database).unwrap();
        let v2_before = v2_current_revision(&database).unwrap();
        record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::ExplicitUser,
            },
        )
        .unwrap();

        assert_eq!(current_revision(&database).unwrap(), v1_before);
        assert!(v2_current_revision(&database).unwrap() > v2_before);

        let connection = Connection::open(&database).unwrap();
        let version: i64 = connection
            .query_row("SELECT version FROM v2_schema_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, V2_EXTENSION_SCHEMA_VERSION);
    }
}
