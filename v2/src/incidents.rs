use crate::storage::{open_database_read_only, StorageError};
use crate::v2_protocol::validate_v2_subject_text;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::fmt;
use std::path::Path;

pub const DEFAULT_INCIDENT_LIMIT: usize = 32;
pub const MAX_INCIDENT_LIMIT: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentCheckpointRef {
    pub checkpoint_id: String,
    pub observed_at: String,
    pub success_source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncidentFailureRef {
    pub event_id: i64,
    pub observed_at: String,
    pub kind: String,
    pub status: String,
    pub source_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectIncident {
    pub incident_id: String,
    pub project_id: String,
    pub state: String,
    pub anchor: IncidentCheckpointRef,
    pub failure: IncidentFailureRef,
    pub recovery: Option<IncidentCheckpointRef>,
    pub observed_outcome_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectIncidentIndex {
    pub project_id: String,
    pub incidents: Vec<ProjectIncident>,
    pub truncated: bool,
}

#[derive(Debug)]
pub enum IncidentError {
    Storage(StorageError),
    Sql(rusqlite::Error),
    Invalid(&'static str),
}

impl fmt::Display for IncidentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Sql(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for IncidentError {}

impl From<StorageError> for IncidentError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<rusqlite::Error> for IncidentError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sql(value)
    }
}

pub fn list_project_incidents(
    database_path: &Path,
    project_id: &str,
    limit: usize,
) -> Result<ProjectIncidentIndex, IncidentError> {
    validate_v2_subject_text(project_id)
        .map_err(|_| IncidentError::Invalid("invalid project incident subject"))?;
    let effective_limit = if limit == 0 {
        DEFAULT_INCIDENT_LIMIT
    } else {
        limit.min(MAX_INCIDENT_LIMIT)
    };

    if !database_path.exists() {
        return Ok(ProjectIncidentIndex {
            project_id: project_id.to_owned(),
            incidents: Vec::new(),
            truncated: false,
        });
    }

    let connection = open_database_read_only(database_path)?;
    if !has_table(&connection, "v2_checkpoints")? || !has_table(&connection, "v2_events")? {
        return Ok(ProjectIncidentIndex {
            project_id: project_id.to_owned(),
            incidents: Vec::new(),
            truncated: false,
        });
    }

    let checkpoints = load_checkpoints(&connection, project_id)?;
    let outcomes = load_outcomes(&connection, project_id)?;
    let mut incidents = derive_incidents(project_id, &checkpoints, &outcomes)?;

    incidents.sort_by(|left, right| {
        compare_timestamp(&right.failure.observed_at, &left.failure.observed_at)
            .then_with(|| right.failure.event_id.cmp(&left.failure.event_id))
    });

    let truncated = incidents.len() > effective_limit;
    incidents.truncate(effective_limit);

    Ok(ProjectIncidentIndex {
        project_id: project_id.to_owned(),
        incidents,
        truncated,
    })
}

pub fn incident_index_to_json(
    index: &ProjectIncidentIndex,
    database_path: &Path,
    profiles: &[crate::profile::Profile],
) -> Result<Value, IncidentError> {
    let ids = index
        .incidents
        .iter()
        .map(|incident| incident.failure.event_id)
        .collect::<Vec<_>>();
    let ordinals = crate::storage::scoped_event_ordinals(database_path, "v2", profiles, &ids)?;
    let incidents =
        index
            .incidents
            .iter()
            .map(|incident| {
                let ordinal = ordinals.get(&incident.failure.event_id).copied().ok_or(
                    IncidentError::Invalid("diagnostic reference is no longer visible"),
                )?;
                Ok(incident_to_json(incident, ordinal))
            })
            .collect::<Result<Vec<_>, IncidentError>>()?;
    Ok(json!({
        "project_id": index.project_id,
        "incidents": incidents,
        "reference_scope": "visible-profile-prefix",
        "truncated": index.truncated,
        "interpretation": "derived-project-incident-index",
        "causation": "not-inferred",
    }))
}

fn derive_incidents(
    project_id: &str,
    checkpoints: &[IncidentCheckpointRef],
    outcomes: &[IncidentFailureRef],
) -> Result<Vec<ProjectIncident>, IncidentError> {
    let checkpoint_times = checkpoints
        .iter()
        .map(|checkpoint| parse_timestamp(&checkpoint.observed_at))
        .collect::<Result<Vec<_>, _>>()?;
    let outcome_times = outcomes
        .iter()
        .map(|outcome| parse_timestamp(&outcome.observed_at))
        .collect::<Result<Vec<_>, _>>()?;

    let mut incidents = Vec::new();

    for (index, anchor) in checkpoints.iter().enumerate() {
        let anchor_time = &checkpoint_times[index];
        let recovery = checkpoints.get(index + 1);
        let recovery_time = checkpoint_times.get(index + 1);

        let interval_outcomes = outcomes
            .iter()
            .zip(outcome_times.iter())
            .filter_map(|(outcome, outcome_time)| {
                let before_recovery = recovery_time
                    .map(|recovery_time| outcome_time < recovery_time)
                    .unwrap_or(true);
                (outcome_time > anchor_time && before_recovery).then_some(outcome)
            })
            .collect::<Vec<_>>();
        let Some(failure) = interval_outcomes.first() else {
            continue;
        };

        incidents.push(ProjectIncident {
            incident_id: format!("incident:{}:{}", anchor.checkpoint_id, failure.event_id),
            project_id: project_id.to_owned(),
            state: if recovery.is_some() {
                "recovered".to_owned()
            } else {
                "open".to_owned()
            },
            anchor: anchor.clone(),
            failure: (*failure).clone(),
            recovery: recovery.cloned(),
            observed_outcome_count: interval_outcomes.len(),
        });
    }

    Ok(incidents)
}

fn parse_timestamp(value: &str) -> Result<crate::chronology::Timestamp, IncidentError> {
    crate::chronology::parse(value).ok_or(IncidentError::Invalid("invalid incident timestamp"))
}

fn compare_timestamp(left: &str, right: &str) -> std::cmp::Ordering {
    crate::chronology::parse(left).cmp(&crate::chronology::parse(right))
}

fn load_checkpoints(
    connection: &Connection,
    project_id: &str,
) -> Result<Vec<IncidentCheckpointRef>, IncidentError> {
    load_checkpoints_selected(connection, project_id, false)
}
fn load_checkpoints_selected(
    connection: &Connection,
    project_id: &str,
    bounded: bool,
) -> Result<Vec<IncidentCheckpointRef>, IncidentError> {
    let mut statement = connection.prepare(
        "
        SELECT checkpoint_id, subject, observed_at, status, success_source,
               v1_revision, v2_revision, CASE WHEN NOT ?2 OR length(CAST(evidence_json AS BLOB))<=131072 THEN evidence_json END, evidence_hash
        FROM v2_checkpoints
        WHERE checkpoint_type = 'project'
          AND attribution_status = 'resolved' AND attribution_profile = 'developer'
          AND subject = ?1
          AND status = 'known_good'
          AND CASE WHEN json_valid(evidence_json) THEN
              json_extract(evidence_json, '$.provenance_scope')
              ELSE NULL END = 'developer-resolved-v1'
        ORDER BY CASE WHEN ?2 THEN sm_time(observed_at) END DESC, sm_time(observed_at) ASC, id ASC LIMIT ?3
        ",
    )?;
    let rows = statement.query_map(
        params![project_id, bounded, if bounded { 32 } else { -1 }],
        |row| {
            let checkpoint = crate::checkpoints::decode_checkpoint_row(row)?;
            if !crate::checkpoints::qualified_checkpoint_metadata(&checkpoint) {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Ok(IncidentCheckpointRef {
                checkpoint_id: checkpoint.checkpoint_id,
                observed_at: checkpoint.observed_at,
                success_source: checkpoint.success_source,
            })
        },
    )?;

    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

fn load_outcomes(
    connection: &Connection,
    project_id: &str,
) -> Result<Vec<IncidentFailureRef>, IncidentError> {
    load_outcomes_selected(connection, project_id, false)
}
fn load_outcomes_selected(
    connection: &Connection,
    project_id: &str,
    bounded: bool,
) -> Result<Vec<IncidentFailureRef>, IncidentError> {
    let mut statement = connection.prepare(
        "
        SELECT id, occurred_at, CASE WHEN NOT ?2 OR length(CAST(after_state AS BLOB))<=4096 THEN after_state END
        FROM v2_events
        WHERE event_type = 'project_outcome_observed'
          AND attribution_status = 'resolved' AND attribution_profile = 'developer'
          AND category = 'project'
          AND subject = ?1
          AND source = 'statememory-v2-project-outcome'
        ORDER BY CASE WHEN ?2 THEN sm_time(occurred_at) END DESC, sm_time(occurred_at) ASC, id ASC LIMIT ?3
        ",
    )?;
    let rows = statement.query_map(
        params![project_id, bounded, if bounded { 32 } else { -1 }],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        },
    )?;

    let mut result = Vec::new();
    for row in rows {
        let (event_id, observed_at, state_json) = row?;
        let state: Value = serde_json::from_str(&state_json)
            .map_err(|_| IncidentError::Invalid("invalid project outcome state"))?;
        let object = state.as_object().ok_or(IncidentError::Invalid(
            "project outcome state must be an object",
        ))?;
        let kind = object
            .get("kind")
            .and_then(Value::as_str)
            .filter(|value| matches!(*value, "build" | "tests"))
            .ok_or(IncidentError::Invalid("invalid project outcome kind"))?;
        let status = object
            .get("status")
            .and_then(Value::as_str)
            .filter(|value| matches!(*value, "failed" | "degraded"))
            .ok_or(IncidentError::Invalid("invalid project outcome status"))?;
        let source_label = object
            .get("source_label")
            .and_then(Value::as_str)
            .filter(|value| safe_source_label(value))
            .ok_or(IncidentError::Invalid(
                "invalid project outcome source label",
            ))?;

        result.push(IncidentFailureRef {
            event_id,
            observed_at,
            kind: kind.to_owned(),
            status: status.to_owned(),
            source_label: source_label.to_owned(),
        });
    }
    Ok(result)
}

fn has_table(connection: &Connection, name: &str) -> Result<bool, IncidentError> {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?)",
            [name],
            |row| row.get(0),
        )
        .map_err(IncidentError::from)
}

fn safe_source_label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn incident_to_json(incident: &ProjectIncident, visible_id: i64) -> Value {
    json!({
        "incident_id": format!("incident:{}:{}", incident.anchor.checkpoint_id, visible_id),
        "project_id": incident.project_id,
        "state": incident.state,
        "anchor": {
            "checkpoint_id": incident.anchor.checkpoint_id,
            "observed_at": incident.anchor.observed_at,
            "success_source": incident.anchor.success_source,
        },
        "failure": {
            "event_id": visible_id,
            "observed_at": incident.failure.observed_at,
            "kind": incident.failure.kind,
            "status": incident.failure.status,
            "source_label": incident.failure.source_label,
        },
        "recovery": incident.recovery.as_ref().map(|recovery| json!({
            "checkpoint_id": recovery.checkpoint_id,
            "observed_at": recovery.observed_at,
            "success_source": recovery.success_source,
        })),
        "observed_outcome_count": incident.observed_outcome_count,
        "interpretation": "derived-project-incident",
        "causation": "not-inferred",
    })
}

pub(crate) fn visual_project_incidents(
    db: &Path,
    project: &str,
) -> Result<ProjectIncidentIndex, IncidentError> {
    let c = open_database_read_only(db)?;
    if !has_table(&c, "v2_checkpoints")? || !has_table(&c, "v2_events")? {
        return Ok(ProjectIncidentIndex {
            project_id: project.into(),
            incidents: Vec::new(),
            truncated: false,
        });
    }
    let mut checkpoints = load_checkpoints_selected(&c, project, true)?;
    let mut outcomes = load_outcomes_selected(&c, project, true)?;
    checkpoints.sort_by(|a, b| compare_timestamp(&a.observed_at, &b.observed_at));
    outcomes.sort_by(|a, b| {
        compare_timestamp(&a.observed_at, &b.observed_at).then(a.event_id.cmp(&b.event_id))
    });
    let mut incidents = derive_incidents(project, &checkpoints, &outcomes)?;
    incidents.reverse();
    incidents.truncate(4);
    Ok(ProjectIncidentIndex {
        project_id: project.into(),
        incidents,
        truncated: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkpoints::{
        record_project_checkpoint, CheckpointSuccessSource, ProjectCheckpointRequest,
    };
    use crate::project_outcome::{
        record_project_outcome, ProjectOutcomeKind, ProjectOutcomeRequest, ProjectOutcomeStatus,
    };
    use crate::storage::{initialize_database, put_observed_state};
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

    fn checkpoint(database: &Path, observed_at: &str) -> IncidentCheckpointRef {
        let checkpoint = record_project_checkpoint(
            database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at,
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();
        IncidentCheckpointRef {
            checkpoint_id: checkpoint.checkpoint_id,
            observed_at: checkpoint.observed_at,
            success_source: checkpoint.success_source,
        }
    }

    #[test]
    fn incident_index_derives_recovered_and_open_incidents() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);

        let first = checkpoint(&database, "2026-09-20T20:05:00Z");
        let first_failure = record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:06:00Z",
                kind: ProjectOutcomeKind::Tests,
                status: ProjectOutcomeStatus::Failed,
                source_label: "cargo-test",
            },
        )
        .unwrap();
        record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:06:30Z",
                kind: ProjectOutcomeKind::Build,
                status: ProjectOutcomeStatus::Degraded,
                source_label: "cargo-build",
            },
        )
        .unwrap();
        let second = checkpoint(&database, "2026-09-20T20:07:00Z");
        let second_failure = record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:08:00Z",
                kind: ProjectOutcomeKind::Build,
                status: ProjectOutcomeStatus::Failed,
                source_label: "cargo-build",
            },
        )
        .unwrap();

        let index = list_project_incidents(&database, "demo", 20).unwrap();
        assert_eq!(index.incidents.len(), 2);
        assert_eq!(index.incidents[0].state, "open");
        assert_eq!(
            index.incidents[0].anchor.checkpoint_id,
            second.checkpoint_id
        );
        assert_eq!(index.incidents[0].failure.event_id, second_failure.event_id);
        assert!(index.incidents[0].recovery.is_none());

        assert_eq!(index.incidents[1].state, "recovered");
        assert_eq!(index.incidents[1].anchor.checkpoint_id, first.checkpoint_id);
        assert_eq!(index.incidents[1].failure.event_id, first_failure.event_id);
        assert_eq!(index.incidents[1].observed_outcome_count, 2);
        assert_eq!(
            index.incidents[1].recovery.as_ref().unwrap().checkpoint_id,
            second.checkpoint_id
        );
    }

    #[test]
    fn missing_database_query_is_non_mutating() {
        let root = tempdir().unwrap();
        let database = root.path().join("missing/statememory.db");

        let index = list_project_incidents(&database, "demo", 20).unwrap();
        assert!(index.incidents.is_empty());
        assert!(!database.exists());
    }

    #[test]
    fn checkpoint_without_failure_does_not_create_incident() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);
        checkpoint(&database, "2026-09-20T20:05:00Z");
        checkpoint(&database, "2026-09-20T20:07:00Z");

        let index = list_project_incidents(&database, "demo", 20).unwrap();
        assert!(index.incidents.is_empty());
    }

    #[test]
    fn failures_before_first_known_good_are_not_incidents() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_project(&database);
        record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:04:00Z",
                kind: ProjectOutcomeKind::Tests,
                status: ProjectOutcomeStatus::Failed,
                source_label: "cargo-test",
            },
        )
        .unwrap();
        checkpoint(&database, "2026-09-20T20:05:00Z");

        let index = list_project_incidents(&database, "demo", 20).unwrap();
        assert!(index.incidents.is_empty());
    }

    #[test]
    fn incident_pairing_respects_rfc3339_offsets() {
        let checkpoints = vec![
            IncidentCheckpointRef {
                checkpoint_id: "a".to_owned(),
                observed_at: "2026-09-20T16:00:00-04:00".to_owned(),
                success_source: "tests-passed".to_owned(),
            },
            IncidentCheckpointRef {
                checkpoint_id: "b".to_owned(),
                observed_at: "2026-09-20T20:10:00Z".to_owned(),
                success_source: "tests-passed".to_owned(),
            },
        ];
        let outcomes = vec![IncidentFailureRef {
            event_id: 1,
            observed_at: "2026-09-20T20:05:00Z".to_owned(),
            kind: "tests".to_owned(),
            status: "failed".to_owned(),
            source_label: "cargo-test".to_owned(),
        }];

        let incidents = derive_incidents("demo", &checkpoints, &outcomes).unwrap();
        assert_eq!(incidents.len(), 1);
        assert_eq!(incidents[0].state, "recovered");
        assert_eq!(incidents[0].anchor.checkpoint_id, "a");
        assert_eq!(incidents[0].recovery.as_ref().unwrap().checkpoint_id, "b");
    }

    #[test]
    fn incident_index_is_bounded_most_recent_first() {
        let checkpoints = vec![
            IncidentCheckpointRef {
                checkpoint_id: "a".to_owned(),
                observed_at: "2026-09-20T20:00:00Z".to_owned(),
                success_source: "tests-passed".to_owned(),
            },
            IncidentCheckpointRef {
                checkpoint_id: "b".to_owned(),
                observed_at: "2026-09-20T20:10:00Z".to_owned(),
                success_source: "tests-passed".to_owned(),
            },
            IncidentCheckpointRef {
                checkpoint_id: "c".to_owned(),
                observed_at: "2026-09-20T20:20:00Z".to_owned(),
                success_source: "tests-passed".to_owned(),
            },
        ];
        let outcomes = vec![
            IncidentFailureRef {
                event_id: 1,
                observed_at: "2026-09-20T20:05:00Z".to_owned(),
                kind: "tests".to_owned(),
                status: "failed".to_owned(),
                source_label: "cargo-test".to_owned(),
            },
            IncidentFailureRef {
                event_id: 2,
                observed_at: "2026-09-20T20:15:00Z".to_owned(),
                kind: "build".to_owned(),
                status: "failed".to_owned(),
                source_label: "cargo-build".to_owned(),
            },
        ];

        let incidents = derive_incidents("demo", &checkpoints, &outcomes).unwrap();
        assert_eq!(incidents.len(), 2);
        assert_eq!(incidents[0].failure.event_id, 1);
        assert_eq!(incidents[1].failure.event_id, 2);
    }
}
