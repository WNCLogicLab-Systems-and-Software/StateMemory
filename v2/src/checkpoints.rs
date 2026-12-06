use crate::storage::{
    current_revision, get_developer_observed_state, list_developer_observed_states,
    open_database_read_only, open_database_read_write, StorageError,
};
use crate::v2_protocol::{
    validate_v2_label_text, validate_v2_structural_object, validate_v2_subject_text,
    validate_v2_timestamp_text,
};
use crate::v2_storage::{
    initialize_v2_extension, record_v2_event_conn, v2_current_revision, NewV2Event,
};
#[cfg(test)]
use rusqlite::Connection;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

const MAX_RUNTIME_EVIDENCE: usize = 128;
const CHECKPOINT_PROVENANCE_SCOPE: &str = "developer-resolved-v1";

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

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectCheckpointDiff {
    pub checkpoint_id: String,
    pub project_id: String,
    pub checkpoint_observed_at: String,
    pub comparison_qualification: Value,
    pub project_state_changed: bool,
    pub project_environment_changed: bool,
    pub git_head_before: Option<String>,
    pub git_head_now: Option<String>,
    pub git_head_changed: bool,
    pub runtime_added: Vec<Value>,
    pub runtime_removed: Vec<Value>,
    pub runtime_changed: Vec<Value>,
    pub changed: bool,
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
                write!(
                    formatter,
                    "project has no observed StateMemory state: {project}"
                )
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

    let project_state = get_developer_observed_state(database_path, "project", request.project_id)?
        .ok_or_else(|| CheckpointError::ProjectNotObserved(request.project_id.to_owned()))?;
    let project_environment =
        get_developer_observed_state(database_path, "project_environment", request.project_id)?;
    let runtime_evidence = runtime_evidence(database_path, request.project_id)?;

    let git_head = project_git_head(&project_state);

    let evidence = json!({
        "provenance_scope": CHECKPOINT_PROVENANCE_SCOPE,
        "project_state_hash": hash_json(&project_state)?,
        "project_environment_hash": project_environment
            .as_ref()
            .map(hash_json)
            .transpose()?,
        "git_head": git_head,
        "runtime_evidence": runtime_evidence,
    });
    validate_v2_structural_object(&evidence).map_err(|_| {
        CheckpointError::Invalid("checkpoint evidence violates V2 privacy protocol")
    })?;
    let evidence_hash = hash_json(&evidence)?;
    let v1_revision = current_revision(database_path)?;

    initialize_v2_extension(database_path)?;
    let v2_revision = v2_current_revision(database_path)?;

    let checkpoint_id = checkpoint_id(
        request.project_id,
        request.observed_at,
        request.success_source.as_str(),
        &evidence_hash,
    );

    let attr = crate::attribution::classify_v2_checkpoint("project");
    let mut connection = open_database_read_write(database_path)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let inserted = tx.execute(
        "
        INSERT INTO v2_checkpoints (
            checkpoint_id, checkpoint_type, subject, observed_at, status,
            success_source, v1_revision, v2_revision, evidence_json, evidence_hash,
            attribution_profile, attribution_status
        ) VALUES (?, 'project', ?, ?, 'known_good', ?, ?, ?, ?, ?, ?, ?)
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
            attr.profile_str(),
            attr.status_str(),
        ],
    )? > 0;

    if !inserted {
        tx.commit()?;
        drop(connection);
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
    record_v2_event_conn(
        &tx,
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
    tx.commit()?;
    drop(connection);

    get_project_checkpoint(database_path, &checkpoint_id)?.ok_or(CheckpointError::Invalid(
        "checkpoint insert completed without durable row",
    ))
}

/// Returns the latest provenance-qualified checkpoint, not an unqualified legacy baseline.
/// Caller establishes Developer consent and revalidates policy before publication.
pub fn list_project_checkpoints(
    database_path: &Path,
    project_id: &str,
    limit: usize,
) -> Result<(Vec<ProjectCheckpoint>, bool), CheckpointError> {
    validate_v2_subject_text(project_id)
        .map_err(|_| CheckpointError::Invalid("invalid project checkpoint subject"))?;
    if !(1..=100).contains(&limit) {
        return Err(CheckpointError::Invalid(
            "checkpoint list limit must be 1 through 100",
        ));
    }
    let c = open_database_read_only(database_path)?;
    let exists: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='v2_checkpoints')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok((Vec::new(), false));
    }
    let mut statement=c.prepare(
        "SELECT checkpoint_id,subject,observed_at,status,success_source,v1_revision,v2_revision,evidence_json,evidence_hash
         FROM v2_checkpoints WHERE checkpoint_type='project' AND subject=?1
           AND attribution_status='resolved' AND attribution_profile='developer'
           AND CASE WHEN json_valid(evidence_json) THEN json_extract(evidence_json,'$.provenance_scope') END='developer-resolved-v1'
         ORDER BY sm_time(observed_at) DESC,id DESC LIMIT ?2")?;
    let rows = statement.query_map(
        params![project_id, (limit + 1) as i64],
        decode_checkpoint_row,
    )?;
    let mut rows = rows.collect::<Result<Vec<_>, _>>()?;
    let truncated = rows.len() > limit;
    rows.truncate(limit);
    Ok((rows, truncated))
}

pub fn latest_project_checkpoint(
    database_path: &Path,
    project_id: &str,
) -> Result<Option<ProjectCheckpoint>, CheckpointError> {
    latest_project_checkpoint_projection(database_path, project_id, false)
}

fn latest_project_checkpoint_projection(
    database_path: &Path,
    project_id: &str,
    context: bool,
) -> Result<Option<ProjectCheckpoint>, CheckpointError> {
    validate_v2_subject_text(project_id)
        .map_err(|_| CheckpointError::Invalid("invalid project checkpoint subject"))?;
    let connection = open_database_read_only(database_path)?;
    let has_table: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_checkpoints')",
        [],
        |row| row.get(0),
    )?;
    if !has_table {
        return Ok(None);
    }

    let payload = if context {
        "CASE WHEN length(CAST(evidence_json AS BLOB))<=131072 THEN evidence_json END"
    } else {
        "evidence_json"
    };
    connection
        .query_row(
            &format!(
                "
            SELECT checkpoint_id, subject, observed_at, status, success_source,
                   v1_revision, v2_revision, {payload}, evidence_hash
            FROM v2_checkpoints
            WHERE checkpoint_type = 'project' AND subject = ?
              AND attribution_status = 'resolved' AND attribution_profile = 'developer'
              AND (?2 OR CASE WHEN json_valid(evidence_json) THEN
                  json_extract(evidence_json, '$.provenance_scope')
                  ELSE NULL END = 'developer-resolved-v1')
            ORDER BY sm_time(observed_at) DESC, id DESC
            LIMIT 1
            "
            ),
            params![project_id, context],
            decode_checkpoint_row,
        )
        .optional()
        .map_err(CheckpointError::from)
}

/// Compact producer compares available project/environment/Git facts only; runtime
/// comparison is explicitly not performed, avoiding complete runtime acquisition.
pub(crate) fn project_context_checkpoint(
    database: &Path,
    project: &str,
    states: &[crate::storage::ObservedStateRecord],
) -> Result<Value, CheckpointError> {
    let Some(cp) = latest_project_checkpoint_projection(database, project, true)? else {
        return Ok(json!({"status":"absent","historical_comparison_performed":false}));
    };
    // Context metadata is a trusted schema boundary; legacy readers remain unchanged.
    if !qualified_checkpoint_metadata(&cp) {
        return Err(CheckpointError::Invalid(
            "invalid context checkpoint metadata",
        ));
    }
    let current = states.iter().find(|r| r.state_type == "project");
    let environment = states
        .iter()
        .find(|r| r.state_type == "project_environment");
    let project_changed = qualified_state_change(
        current.map(|r| &r.state),
        &cp.evidence["project_state_hash"],
    )?;
    let environment_changed = qualified_state_change(
        environment.map(|r| &r.state),
        &cp.evidence["project_environment_hash"],
    )?;
    let git_changed = qualified_git_head(current.map(|r| &r.state))
        .zip(qualified_hash(&cp.evidence["git_head"], 40))
        .map(|(now, before)| now != before);
    Ok(
        json!({"status":"known_good","checkpoint_id":cp.checkpoint_id,"observed_at":cp.observed_at,"success_source":cp.success_source,
        "historical_comparison_performed":project_changed.is_some() || environment_changed.is_some() || git_changed.is_some(),"project_state_changed":project_changed,"environment_state_changed":environment_changed,
        "git_head_changed":git_changed,"runtime_comparison":"not-performed","comparison_scope":"available-project-environment-git-only"}),
    )
}

pub(crate) fn qualified_checkpoint_metadata(cp: &ProjectCheckpoint) -> bool {
    !(cp.status != "known_good"
        || !cp
            .checkpoint_id
            .strip_prefix("pcp-")
            .is_some_and(|s| s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        || cp.observed_at.len() > 128
        || crate::chronology::parse(&cp.observed_at).is_none()
        || CheckpointSuccessSource::parse(&cp.success_source).is_err())
}

fn qualified_hash(value: &Value, size: usize) -> Option<&str> {
    value
        .as_str()
        .filter(|s| s.len() == size && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn qualified_state(state: Option<&Value>) -> Option<&Value> {
    state.filter(|s| {
        s.is_object()
            && crate::diagnostic_current::freshness(s, true) == "verification-recorded"
            && s["complete"] != false
            && s["incomplete"] != true
    })
}
fn qualified_state_change(
    state: Option<&Value>,
    before: &Value,
) -> Result<Option<bool>, CheckpointError> {
    qualified_state(state)
        .zip(qualified_hash(before, 64))
        .map(|(now, before)| hash_json(now).map(|h| h != before))
        .transpose()
}
fn qualified_git_head(state: Option<&Value>) -> Option<String> {
    qualified_state(state).and_then(project_git_head)
}

pub fn compare_project_to_latest_checkpoint(
    database_path: &Path,
    project_id: &str,
) -> Result<Option<ProjectCheckpointDiff>, CheckpointError> {
    let Some(checkpoint) = latest_project_checkpoint(database_path, project_id)? else {
        return Ok(None);
    };
    compare_project_to_checkpoint(database_path, &checkpoint).map(Some)
}

pub fn compare_project_to_checkpoint(
    database_path: &Path,
    checkpoint: &ProjectCheckpoint,
) -> Result<ProjectCheckpointDiff, CheckpointError> {
    validate_checkpoint_evidence(&checkpoint.evidence, &checkpoint.evidence_hash)?;
    let project_id = &checkpoint.project_id;
    let current_project = get_developer_observed_state(database_path, "project", project_id)?;
    let current_environment =
        get_developer_observed_state(database_path, "project_environment", project_id)?;
    let (current_runtime, current_runtime_qualified) =
        runtime_evidence_qualified(database_path, project_id)?;
    let runtime_qualified = current_runtime_qualified
        && checkpoint.evidence["runtime_evidence"]
            .as_array()
            .is_some_and(|rows| {
                // Stored checkpoints have no truncation marker; a cap hit is ambiguous.
                rows.len() < MAX_RUNTIME_EVIDENCE
                    && rows.iter().all(|r| {
                        r["runtime_id"]
                            .as_str()
                            .and_then(|s| s.strip_prefix("runtime-"))
                            .is_some_and(|s| {
                                s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit())
                            })
                            && qualified_hash(&r["state_hash"], 64).is_some()
                    })
            });

    let git_head_before = checkpoint
        .evidence
        .get("git_head")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let git_head_now = qualified_git_head(current_project.as_ref());

    let before_runtime = runtime_evidence_map(
        checkpoint
            .evidence
            .get("runtime_evidence")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    );
    let now_runtime = runtime_evidence_map(&current_runtime);

    let mut runtime_added = now_runtime
        .iter()
        .filter(|(runtime_id, _)| !before_runtime.contains_key(*runtime_id))
        .map(|(_, value)| runtime_label(value))
        .collect::<Vec<_>>();
    let mut runtime_removed = before_runtime
        .iter()
        .filter(|(runtime_id, _)| !now_runtime.contains_key(*runtime_id))
        .map(|(_, value)| runtime_label(value))
        .collect::<Vec<_>>();
    let mut runtime_changed = now_runtime
        .iter()
        .filter_map(|(runtime_id, current)| {
            let before = before_runtime.get(runtime_id)?;
            (before.get("state_hash") != current.get("state_hash")).then(|| runtime_label(current))
        })
        .collect::<Vec<_>>();

    if !runtime_qualified {
        runtime_added.clear();
        runtime_removed.clear();
        runtime_changed.clear();
    }
    let project_change = qualified_state_change(
        current_project.as_ref(),
        &checkpoint.evidence["project_state_hash"],
    )?;
    let environment_change = qualified_state_change(
        current_environment.as_ref(),
        &checkpoint.evidence["project_environment_hash"],
    )?;
    let git_change = git_head_now
        .as_deref()
        .zip(qualified_hash(&checkpoint.evidence["git_head"], 40))
        .map(|(now, before)| now != before);
    let comparison_qualification = json!({"project":project_change.is_some(),"environment":environment_change.is_some(),"git_head":git_change.is_some(),"runtime":runtime_qualified});
    let project_state_changed = project_change.unwrap_or(false);
    let project_environment_changed = environment_change.unwrap_or(false);
    let git_head_changed = git_change.unwrap_or(false);
    let changed = project_state_changed
        || project_environment_changed
        || git_head_changed
        || !runtime_added.is_empty()
        || !runtime_removed.is_empty()
        || !runtime_changed.is_empty();

    Ok(ProjectCheckpointDiff {
        checkpoint_id: checkpoint.checkpoint_id.clone(),
        project_id: checkpoint.project_id.clone(),
        checkpoint_observed_at: checkpoint.observed_at.clone(),
        comparison_qualification,
        project_state_changed,
        project_environment_changed,
        git_head_before,
        git_head_now,
        git_head_changed,
        runtime_added,
        runtime_removed,
        runtime_changed,
        changed,
    })
}

/// Returns the first provenance-qualified checkpoint after the requested time.
pub fn first_project_checkpoint_after(
    database_path: &Path,
    project_id: &str,
    after: &str,
) -> Result<Option<ProjectCheckpoint>, CheckpointError> {
    validate_v2_subject_text(project_id)
        .map_err(|_| CheckpointError::Invalid("invalid project checkpoint subject"))?;
    validate_v2_timestamp_text(after)
        .map_err(|_| CheckpointError::Invalid("invalid project checkpoint timestamp"))?;

    let connection = open_database_read_only(database_path)?;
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
            WHERE checkpoint_type = 'project'
              AND attribution_status = 'resolved' AND attribution_profile = 'developer'
              AND CASE WHEN json_valid(evidence_json) THEN
                  json_extract(evidence_json, '$.provenance_scope')
                  ELSE NULL END = 'developer-resolved-v1'
              AND subject = ?
              AND sm_time(observed_at) > sm_time(?)
            ORDER BY sm_time(observed_at) ASC, id ASC
            LIMIT 1
            ",
            params![project_id, after],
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
    let connection = open_database_read_only(database_path)?;
    connection
        .query_row(
            "
            SELECT checkpoint_id, subject, observed_at, status, success_source,
                   v1_revision, v2_revision, evidence_json, evidence_hash
            FROM v2_checkpoints
            WHERE checkpoint_id = ? AND checkpoint_type = 'project'
              AND attribution_status = 'resolved' AND attribution_profile = 'developer'
              AND CASE WHEN json_valid(evidence_json) THEN
                  json_extract(evidence_json, '$.provenance_scope')
                  ELSE NULL END = 'developer-resolved-v1'
            ",
            params![checkpoint_id],
            decode_checkpoint_row,
        )
        .optional()
        .map_err(CheckpointError::from)
}

fn runtime_evidence(database_path: &Path, project_id: &str) -> Result<Vec<Value>, CheckpointError> {
    runtime_evidence_qualified(database_path, project_id).map(|r| r.0)
}
fn runtime_evidence_qualified(
    database_path: &Path,
    project_id: &str,
) -> Result<(Vec<Value>, bool), CheckpointError> {
    let mut qualified = true;
    let mut evidence = list_developer_observed_states(database_path, "runtime")?
        .into_iter()
        .filter(|(_, state)| {
            state.get("project").and_then(Value::as_str) == Some(project_id)
                || state
                    .get("active_on_path")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
        })
        .map(|(subject, state)| {
            qualified &= qualified_state(Some(&state)).is_some();
            let name = state
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| state.get("kind").and_then(Value::as_str))
                .unwrap_or("runtime");
            let manager = state
                .get("manager")
                .and_then(Value::as_str)
                .unwrap_or("path");
            Ok(json!({
                "runtime_id": opaque_runtime_id(&subject),
                "name": name,
                "manager": manager,
                "state_hash": hash_json(&state)?,
            }))
        })
        .collect::<Result<Vec<_>, CheckpointError>>()?;

    evidence.sort_by_key(|entry| {
        entry
            .get("runtime_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    });
    qualified &= evidence.len() <= MAX_RUNTIME_EVIDENCE;
    evidence.truncate(MAX_RUNTIME_EVIDENCE);
    Ok((evidence, qualified))
}

fn project_git_head(project_state: &Value) -> Option<String> {
    project_state
        .get("git")
        .and_then(Value::as_object)
        .and_then(|git| git.get("head"))
        .and_then(Value::as_str)
        .filter(|head| head.len() == 40 && head.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(ToOwned::to_owned)
}

fn opaque_runtime_id(subject: &str) -> String {
    let digest = Sha256::digest(subject.as_bytes());
    let suffix = digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("runtime-{suffix}")
}

fn runtime_evidence_map(entries: &[Value]) -> BTreeMap<String, Value> {
    entries
        .iter()
        .filter_map(|entry| {
            let runtime_id = entry.get("runtime_id")?.as_str()?.to_owned();
            Some((runtime_id, entry.clone()))
        })
        .collect()
}

fn runtime_label(entry: &Value) -> Value {
    json!({
        "runtime_id": entry.get("runtime_id").cloned().unwrap_or(Value::Null),
        "name": entry.get("name").cloned().unwrap_or(Value::Null),
        "manager": entry.get("manager").cloned().unwrap_or(Value::Null),
    })
}

// A marker records the writer contract, not cryptographic proof of collection or consent.
// The hash detects accidental evidence mismatch; it is not an authentication mechanism.
fn validate_checkpoint_evidence(
    evidence: &Value,
    evidence_hash: &str,
) -> Result<(), CheckpointError> {
    if evidence.get("provenance_scope").and_then(Value::as_str) != Some(CHECKPOINT_PROVENANCE_SCOPE)
        || validate_v2_structural_object(evidence).is_err()
        || hash_json(evidence)? != evidence_hash
    {
        return Err(CheckpointError::Invalid(
            "checkpoint evidence provenance or integrity is unqualified",
        ));
    }
    Ok(())
}

pub(crate) fn decode_checkpoint_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<ProjectCheckpoint> {
    let evidence_json: String = row.get(7)?;
    let evidence = serde_json::from_str(&evidence_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            evidence_json.len(),
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })?;

    let evidence_hash: String = row.get(8)?;
    validate_checkpoint_evidence(&evidence, &evidence_hash).map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            7,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "checkpoint evidence provenance or integrity is unqualified",
            )),
        )
    })?;

    let checkpoint = ProjectCheckpoint {
        checkpoint_id: row.get(0)?,
        project_id: row.get(1)?,
        observed_at: row.get(2)?,
        status: row.get(3)?,
        success_source: row.get(4)?,
        v1_revision: row.get(5)?,
        v2_revision: row.get(6)?,
        evidence,
        evidence_hash,
    };
    if !qualified_checkpoint_metadata(&checkpoint) {
        return Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "unqualified checkpoint metadata",
            )),
        ));
    }
    Ok(checkpoint)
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

        let connection = Connection::open(&database).unwrap();
        for table in [
            "v2_schema_version",
            "v2_events",
            "v2_states",
            "v2_collector_coverage",
            "v2_checkpoints",
        ] {
            let exists: bool = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?)",
                    [table],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(!exists, "{table}");
        }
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
        assert!(!serialized.contains("/usr/bin"));
        assert!(!serialized.contains("runtime:rustc"));
    }

    #[test]
    fn checkpoint_provenance_excludes_legacy_before_selection_and_decode() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);
        let record = |observed_at: &str| {
            record_project_checkpoint(
                &database,
                ProjectCheckpointRequest {
                    project_id: "demo",
                    observed_at,
                    success_source: CheckpointSuccessSource::TestsPassed,
                },
            )
            .unwrap()
        };
        let first = record("2026-09-20T20:05:00Z");
        let mut legacy = record("2026-09-20T20:06:00Z");
        let malformed = record("2026-09-20T20:07:00Z");
        let later = record("2026-09-20T20:08:00Z");
        assert_eq!(
            first.evidence["provenance_scope"],
            CHECKPOINT_PROVENANCE_SCOPE
        );
        legacy
            .evidence
            .as_object_mut()
            .unwrap()
            .remove("provenance_scope");
        legacy.evidence["runtime_evidence"][0]["name"] = json!("synthetic-hidden-runtime");
        legacy.evidence_hash = hash_json(&legacy.evidence).unwrap();
        let connection = Connection::open(&database).unwrap();
        connection
            .execute(
                "UPDATE v2_checkpoints SET evidence_json=?, evidence_hash=? WHERE checkpoint_id=?",
                params![
                    legacy.evidence.to_string(),
                    legacy.evidence_hash,
                    legacy.checkpoint_id
                ],
            )
            .unwrap();
        connection
            .execute(
                "UPDATE v2_checkpoints SET evidence_json='not-json' WHERE checkpoint_id=?",
                [&malformed.checkpoint_id],
            )
            .unwrap();
        assert!(get_project_checkpoint(&database, &legacy.checkpoint_id)
            .unwrap()
            .is_none());
        assert!(get_project_checkpoint(&database, &malformed.checkpoint_id)
            .unwrap()
            .is_none());
        assert!(compare_project_to_checkpoint(&database, &legacy).is_err());
        assert_eq!(
            first_project_checkpoint_after(&database, "demo", &first.observed_at)
                .unwrap()
                .unwrap(),
            later
        );
        assert_eq!(
            latest_project_checkpoint(&database, "demo")
                .unwrap()
                .unwrap(),
            later
        );
        // Move the qualified checkpoint outside ordinary visibility; legacy rows must not win.
        connection
            .execute(
                "UPDATE v2_checkpoints SET attribution_status='unresolved' WHERE checkpoint_id=?",
                [&later.checkpoint_id],
            )
            .unwrap();
        assert_eq!(
            latest_project_checkpoint(&database, "demo")
                .unwrap()
                .unwrap(),
            first
        );
        let preserved: String = connection
            .query_row(
                "SELECT evidence_json FROM v2_checkpoints WHERE checkpoint_id=?",
                [&legacy.checkpoint_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(preserved, legacy.evidence.to_string());
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM v2_checkpoints", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 4);
    }

    #[test]
    fn checkpoint_provenance_rejects_mismatched_qualified_evidence() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);
        let mut checkpoint = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();
        checkpoint.evidence["git_head"] = json!(null);
        assert!(compare_project_to_checkpoint(&database, &checkpoint).is_err());
        let connection = Connection::open(&database).unwrap();
        connection
            .execute(
                "UPDATE v2_checkpoints SET evidence_json=? WHERE checkpoint_id=?",
                params![checkpoint.evidence.to_string(), checkpoint.checkpoint_id],
            )
            .unwrap();
        assert!(get_project_checkpoint(&database, &checkpoint.checkpoint_id).is_err());
        assert!(latest_project_checkpoint(&database, "demo").is_err());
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
    fn first_checkpoint_after_returns_earliest_later_known_good() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);

        let first = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();
        let second = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:10:00Z",
                success_source: CheckpointSuccessSource::BuildPassed,
            },
        )
        .unwrap();
        record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:12:00Z",
                success_source: CheckpointSuccessSource::BuildAndTestsPassed,
            },
        )
        .unwrap();

        let recovery = first_project_checkpoint_after(&database, "demo", "2026-09-20T20:07:00Z")
            .unwrap()
            .unwrap();
        assert_ne!(first.checkpoint_id, recovery.checkpoint_id);
        assert_eq!(second.checkpoint_id, recovery.checkpoint_id);
        assert_eq!(recovery.observed_at, "2026-09-20T20:10:00Z");
    }

    #[test]
    fn compare_project_to_explicit_checkpoint_does_not_follow_latest() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);

        let first = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();

        put_observed_state(
            &database,
            "project",
            "demo",
            "2026-09-20T20:06:00Z",
            &json!({
                "name": "demo",
                "path": "/home/user/Projects/demo",
                "types": ["rust"],
                "git": {
                    "is_repo": true,
                    "branch": "main",
                    "head": "fedcba9876543210fedcba9876543210fedcba98",
                    "last_commit_at": "2026-09-20T20:06:00Z",
                    "remote": "https://example.invalid/demo.git",
                    "dirty": false
                }
            }),
        )
        .unwrap();

        record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:07:00Z",
                success_source: CheckpointSuccessSource::BuildAndTestsPassed,
            },
        )
        .unwrap();

        let diff = compare_project_to_checkpoint(&database, &first).unwrap();
        assert_eq!(diff.checkpoint_id, first.checkpoint_id);
        assert!(diff.project_state_changed);
        assert!(diff.git_head_changed);
    }

    #[test]
    fn compares_current_project_to_latest_known_good_without_claiming_causation() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);

        record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::BuildAndTestsPassed,
            },
        )
        .unwrap();

        put_observed_state(
            &database,
            "project",
            "demo",
            "2026-09-20T20:06:00Z",
            &json!({
                "name": "demo",
                "path": "/home/user/Projects/demo",
                "types": ["rust"],
                "git": {
                    "is_repo": true,
                    "branch": "main",
                    "head": "fedcba9876543210fedcba9876543210fedcba98",
                    "last_commit_at": "2026-09-20T20:06:00Z",
                    "remote": "https://example.invalid/demo.git",
                    "dirty": false
                }
            }),
        )
        .unwrap();
        put_observed_state(
            &database,
            "runtime",
            "runtime:rustc",
            "2026-09-20T20:06:00Z",
            &json!({
                "name": "rustc",
                "version": "rustc 1.94.0",
                "active_on_path": true,
                "project": null
            }),
        )
        .unwrap();

        let diff = compare_project_to_latest_checkpoint(&database, "demo")
            .unwrap()
            .unwrap();

        assert!(diff.changed);
        assert!(diff.project_state_changed);
        assert!(diff.git_head_changed);
        assert_eq!(
            diff.git_head_before.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(
            diff.git_head_now.as_deref(),
            Some("fedcba9876543210fedcba9876543210fedcba98")
        );
        assert_eq!(diff.runtime_changed.len(), 1);
        assert_eq!(diff.runtime_changed[0]["name"], "rustc");
        assert!(diff.runtime_added.is_empty());
        assert!(diff.runtime_removed.is_empty());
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
            .query_row("SELECT version FROM v2_schema_version", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(version, V2_EXTENSION_SCHEMA_VERSION);
    }
}
