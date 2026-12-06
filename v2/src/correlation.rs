use crate::checkpoints::{
    compare_project_to_checkpoint, first_project_checkpoint_after, get_project_checkpoint,
    latest_project_checkpoint, CheckpointError, ProjectCheckpoint, ProjectCheckpointDiff,
};
use crate::profile::Profile;
use crate::storage::{open_database_read_only, StorageError};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

const DEFAULT_TIMELINE_LIMIT: usize = 128;
const MAX_TIMELINE_LIMIT: usize = 512;
pub const MAX_PRE_FAILURE_WINDOW_MINUTES: u64 = 10_080;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticCandidate {
    pub event_id: i64,
    pub occurred_at: String,
    pub source_stream: String,
    pub event_type: String,
    pub category: String,
    pub subject: String,
    pub source: String,
    pub relevance: String,
    pub relation: String,
    pub changed_fields: Vec<String>,
    pub state_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticEventRef {
    pub source_stream: String,
    pub event_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticGroup {
    pub group_id: String,
    pub label: String,
    pub evidence_basis: Vec<String>,
    pub signals: Vec<String>,
    pub first_observed_at: Option<String>,
    pub last_observed_at: Option<String>,
    pub event_refs: Vec<DiagnosticEventRef>,
    pub subgroups: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFailureBoundary {
    pub event_id: i64,
    pub occurred_at: String,
    pub kind: String,
    pub status: String,
    pub source_label: String,
    pub source_stream: String,
    pub relation: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreFailureEvidenceWindow {
    pub minutes: u64,
    pub start_at: String,
    pub end_at: String,
    pub candidate_event_refs: Vec<DiagnosticEventRef>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecoveryBoundary {
    pub checkpoint_id: String,
    pub observed_at: String,
    pub success_source: String,
    pub relation: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryEvidenceInterval {
    pub start_at: String,
    pub end_at: String,
    pub candidate_event_refs: Vec<DiagnosticEventRef>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectDiagnosticReport {
    pub project_id: String,
    pub checkpoint_id: String,
    pub checkpoint_observed_at: String,
    pub checkpoint_success_source: String,
    pub changed: bool,
    pub diff: ProjectCheckpointDiff,
    pub candidates: Vec<DiagnosticCandidate>,
    pub groups: Vec<DiagnosticGroup>,
    pub first_failure_or_degradation: Option<ProjectFailureBoundary>,
    pub candidate_event_refs_before_failure: Vec<DiagnosticEventRef>,
    pub pre_failure_evidence_window: Option<PreFailureEvidenceWindow>,
    pub first_known_good_after_failure: Option<ProjectRecoveryBoundary>,
    pub recovery_evidence_interval: Option<RecoveryEvidenceInterval>,
    pub truncated: bool,
    pub coverage_limitations: Vec<Value>,
}

#[derive(Debug)]
pub enum CorrelationError {
    Storage(StorageError),
    Checkpoint(CheckpointError),
    Sql(rusqlite::Error),
    Invalid(&'static str),
}

impl fmt::Display for CorrelationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Checkpoint(error) => write!(formatter, "{error}"),
            Self::Sql(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for CorrelationError {}

impl From<StorageError> for CorrelationError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<CheckpointError> for CorrelationError {
    fn from(value: CheckpointError) -> Self {
        Self::Checkpoint(value)
    }
}

impl From<rusqlite::Error> for CorrelationError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sql(value)
    }
}

#[cfg(test)]
fn diagnose_project_since_known_good(
    database_path: &Path,
    project_id: &str,
    limit: usize,
) -> Result<Option<ProjectDiagnosticReport>, CorrelationError> {
    diagnose_project_since_known_good_with_window(database_path, project_id, limit, None)
}

#[cfg(test)]
fn diagnose_project_since_known_good_with_window(
    database_path: &Path,
    project_id: &str,
    limit: usize,
    pre_failure_window_minutes: Option<u64>,
) -> Result<Option<ProjectDiagnosticReport>, CorrelationError> {
    diagnose_project_since_known_good_with_window_scoped(
        database_path,
        project_id,
        limit,
        pre_failure_window_minutes,
        &[Profile::Core, Profile::Developer],
    )
}

/// Ordinary diagnostics with explicit visibility scope.
pub fn diagnose_project_since_known_good_with_window_scoped(
    database_path: &Path,
    project_id: &str,
    limit: usize,
    pre_failure_window_minutes: Option<u64>,
    profiles: &[Profile],
) -> Result<Option<ProjectDiagnosticReport>, CorrelationError> {
    if !profiles.contains(&Profile::Developer) {
        return Err(CorrelationError::Invalid(
            "developer profile required for project diagnostics",
        ));
    }
    validate_pre_failure_window(pre_failure_window_minutes)?;
    let Some(checkpoint) = latest_project_checkpoint(database_path, project_id)? else {
        return Ok(None);
    };
    diagnose_project_from_checkpoint(
        database_path,
        project_id,
        checkpoint,
        limit,
        pre_failure_window_minutes,
        profiles,
    )
    .map(Some)
}

#[cfg(test)]
fn diagnose_project_since_checkpoint_with_window(
    database_path: &Path,
    project_id: &str,
    checkpoint_id: &str,
    limit: usize,
    pre_failure_window_minutes: Option<u64>,
) -> Result<Option<ProjectDiagnosticReport>, CorrelationError> {
    diagnose_project_since_checkpoint_with_window_scoped(
        database_path,
        project_id,
        checkpoint_id,
        limit,
        pre_failure_window_minutes,
        &[Profile::Core, Profile::Developer],
    )
}

/// Ordinary diagnostics with explicit visibility scope.
pub fn diagnose_project_since_checkpoint_with_window_scoped(
    database_path: &Path,
    project_id: &str,
    checkpoint_id: &str,
    limit: usize,
    pre_failure_window_minutes: Option<u64>,
    profiles: &[Profile],
) -> Result<Option<ProjectDiagnosticReport>, CorrelationError> {
    if !profiles.contains(&Profile::Developer) {
        return Err(CorrelationError::Invalid(
            "developer profile required for project diagnostics",
        ));
    }
    validate_pre_failure_window(pre_failure_window_minutes)?;
    let Some(checkpoint) = get_project_checkpoint(database_path, checkpoint_id)? else {
        return Err(CorrelationError::Invalid("project checkpoint not found"));
    };
    if checkpoint.project_id != project_id {
        return Err(CorrelationError::Invalid(
            "project checkpoint does not belong to requested project",
        ));
    }
    diagnose_project_from_checkpoint(
        database_path,
        project_id,
        checkpoint,
        limit,
        pre_failure_window_minutes,
        profiles,
    )
    .map(Some)
}

fn validate_pre_failure_window(
    pre_failure_window_minutes: Option<u64>,
) -> Result<(), CorrelationError> {
    if pre_failure_window_minutes
        .is_some_and(|minutes| minutes == 0 || minutes > MAX_PRE_FAILURE_WINDOW_MINUTES)
    {
        return Err(CorrelationError::Invalid(
            "pre-failure window must be between 1 and 10080 minutes",
        ));
    }
    Ok(())
}

fn diagnose_project_from_checkpoint(
    database_path: &Path,
    project_id: &str,
    checkpoint: ProjectCheckpoint,
    limit: usize,
    pre_failure_window_minutes: Option<u64>,
    profiles: &[Profile],
) -> Result<ProjectDiagnosticReport, CorrelationError> {
    let diff = compare_project_to_checkpoint(database_path, &checkpoint)?;
    let effective_limit = if limit == 0 {
        DEFAULT_TIMELINE_LIMIT
    } else {
        limit.min(MAX_TIMELINE_LIMIT)
    };
    let first_failure_or_degradation =
        find_first_project_failure(database_path, project_id, &checkpoint.observed_at)?;

    let mut candidates = Vec::new();
    candidates.extend(list_relevant_v1_events(
        database_path,
        project_id,
        &checkpoint.observed_at,
        effective_limit + 1,
        profiles,
    )?);
    candidates.extend(list_relevant_v2_events(
        database_path,
        project_id,
        &checkpoint.observed_at,
        effective_limit + 1,
        profiles,
    )?);
    candidates.sort_by(compare_candidates);

    let truncated = candidates.len() > effective_limit;
    candidates.truncate(effective_limit);
    let groups = build_diagnostic_groups(&diff, &candidates);
    let candidate_event_refs_before_failure = candidates
        .iter()
        .filter(|candidate| {
            first_failure_or_degradation
                .as_ref()
                .is_some_and(|failure| {
                    compare_timestamp_text(&candidate.occurred_at, &failure.occurred_at).is_lt()
                })
        })
        .map(|candidate| DiagnosticEventRef {
            source_stream: candidate.source_stream.clone(),
            event_id: candidate.event_id,
        })
        .collect::<Vec<_>>();
    let pre_failure_evidence_window = match (
        pre_failure_window_minutes,
        first_failure_or_degradation.as_ref(),
    ) {
        (Some(minutes), Some(failure)) => Some(build_pre_failure_window(
            database_path,
            project_id,
            failure,
            minutes,
            profiles,
        )?),
        _ => None,
    };

    let recovery_checkpoint = match first_failure_or_degradation.as_ref() {
        Some(failure) => {
            first_project_checkpoint_after(database_path, project_id, &failure.occurred_at)?
        }
        None => None,
    };
    let first_known_good_after_failure =
        recovery_checkpoint
            .as_ref()
            .map(|recovery| ProjectRecoveryBoundary {
                checkpoint_id: recovery.checkpoint_id.clone(),
                observed_at: recovery.observed_at.clone(),
                success_source: recovery.success_source.clone(),
                relation: "first-observed-known-good-after-failure".to_owned(),
            });
    let recovery_evidence_interval = match (
        first_failure_or_degradation.as_ref(),
        first_known_good_after_failure.as_ref(),
    ) {
        (Some(failure), Some(recovery)) => Some(build_recovery_interval(
            database_path,
            project_id,
            failure,
            recovery,
            profiles,
        )?),
        _ => None,
    };

    Ok(ProjectDiagnosticReport {
        project_id: project_id.to_owned(),
        checkpoint_id: checkpoint.checkpoint_id,
        checkpoint_observed_at: checkpoint.observed_at,
        checkpoint_success_source: checkpoint.success_source,
        changed: diff.changed || !candidates.is_empty() || first_failure_or_degradation.is_some(),
        diff,
        candidates,
        groups,
        first_failure_or_degradation,
        candidate_event_refs_before_failure,
        pre_failure_evidence_window,
        first_known_good_after_failure,
        recovery_evidence_interval,
        truncated,
        coverage_limitations: coverage_limitations(database_path, profiles)?,
    })
}

fn diagnostic_report_internal_json(report: &ProjectDiagnosticReport) -> Value {
    json!({
        "project_id": report.project_id,
        "checkpoint": {
            "checkpoint_id": report.checkpoint_id,
            "observed_at": report.checkpoint_observed_at,
            "success_source": report.checkpoint_success_source,
        },
        "changed_since_known_good": report.changed,
        "diff": {
            "project_state_changed": (report.diff.comparison_qualification["project"] == true).then_some(report.diff.project_state_changed),
            "project_environment_changed": (report.diff.comparison_qualification["environment"] == true).then_some(report.diff.project_environment_changed),
            "comparison_qualification": report.diff.comparison_qualification,
        "git_head_before": report.diff.git_head_before,
            "git_head_now": report.diff.git_head_now,
            "git_head_changed": (report.diff.comparison_qualification["git_head"] == true).then_some(report.diff.git_head_changed),
            "runtime_added": report.diff.runtime_added,
            "runtime_removed": report.diff.runtime_removed,
            "runtime_changed": report.diff.runtime_changed,
        },
        "candidate_changes": report.candidates.iter().map(candidate_to_json).collect::<Vec<_>>(),
        "grouped_changes": report.groups.iter().map(group_to_json).collect::<Vec<_>>(),
        "first_observed_failure_or_degradation": report
            .first_failure_or_degradation
            .as_ref()
            .map(failure_boundary_to_json),
        "candidate_event_refs_before_failure": report
            .candidate_event_refs_before_failure
            .iter()
            .map(event_ref_to_json)
            .collect::<Vec<_>>(),
        "pre_failure_evidence_window": report
            .pre_failure_evidence_window
            .as_ref()
            .map(pre_failure_window_to_json),
        "first_known_good_after_failure": report
            .first_known_good_after_failure
            .as_ref()
            .map(recovery_boundary_to_json),
        "recovery_evidence_interval": report
            .recovery_evidence_interval
            .as_ref()
            .map(recovery_interval_to_json),
        "timeline_truncated": report.truncated,
        "coverage_limitations": report.coverage_limitations,
        "causation": "not-inferred",
    })
}

/// Project raw references into scope-local ordinals, retaining canonical IDs only
/// in internal structures. All related references use the same mapping.
pub fn diagnostic_report_to_json(
    report: &ProjectDiagnosticReport,
    database_path: &Path,
    profiles: &[Profile],
) -> Result<Value, CorrelationError> {
    let mut value = diagnostic_report_internal_json(report);
    let mut refs = BTreeMap::<String, BTreeSet<i64>>::new();
    visit_event_refs(&mut value, &mut |stream, id| {
        refs.entry(stream.to_owned()).or_default().insert(id);
        Ok(id)
    })?;
    let mut ordinals = BTreeMap::new();
    for (stream, ids) in refs {
        let ids = ids.into_iter().collect::<Vec<_>>();
        let mapping =
            crate::storage::scoped_event_ordinals(database_path, &stream, profiles, &ids)?;
        ordinals.insert(stream, mapping);
    }
    visit_event_refs(&mut value, &mut |stream, id| {
        ordinals
            .get(stream)
            .and_then(|mapping| mapping.get(&id))
            .copied()
            .ok_or(CorrelationError::Invalid(
                "diagnostic reference is no longer visible",
            ))
    })?;
    value["reference_scope"] = json!("visible-profile-prefix");
    Ok(value)
}

fn visit_event_refs(
    value: &mut Value,
    visitor: &mut impl FnMut(&str, i64) -> Result<i64, CorrelationError>,
) -> Result<(), CorrelationError> {
    match value {
        Value::Object(object) => {
            if let (Some(stream), Some(id)) = (
                object.get("source_stream").and_then(Value::as_str),
                object.get("event_id").and_then(Value::as_i64),
            ) {
                let ordinal = visitor(stream, id)?;
                object.insert("event_id".to_owned(), json!(ordinal));
            }
            for child in object.values_mut() {
                visit_event_refs(child, visitor)?;
            }
        }
        Value::Array(values) => {
            for child in values {
                visit_event_refs(child, visitor)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn profile_scope_json(profiles: &[Profile]) -> String {
    json!(profiles
        .iter()
        .map(|profile| profile.as_str())
        .collect::<Vec<_>>())
    .to_string()
}

fn list_relevant_v1_events(
    database_path: &Path,
    project_id: &str,
    after: &str,
    limit: usize,
    profiles: &[Profile],
) -> Result<Vec<DiagnosticCandidate>, CorrelationError> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT id, occurred_at, event_type, category, subject, source,
               before_state, after_state
        FROM events
        WHERE attribution_status = 'resolved'
          AND attribution_profile IN (SELECT value FROM json_each(?1))
          AND attribution_profile=sm_v1_profile(event_type, category, source)
          AND sm_time(occurred_at) > sm_time(?2)
          AND (
              (category = 'project' AND subject = ?3)
              OR (
                  category = 'software'
                  AND COALESCE(CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.project') END, ?3) = ?3
                  AND COALESCE(CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.project') END, ?3) = ?3
              )
          )
        ORDER BY sm_time(occurred_at) ASC, id ASC
        LIMIT ?4
        ",
    )?;
    let rows = statement.query_map(
        params![
            profile_scope_json(profiles),
            after,
            project_id,
            limit as i64
        ],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        },
    )?;

    let mut result = Vec::new();
    for row in rows {
        let (event_id, occurred_at, event_type, category, subject, source, before, after_state) =
            row?;
        let before = parse_optional_json(before)?;
        let after_state = parse_optional_json(after_state)?;
        let relevance = v1_relevance(
            project_id,
            &category,
            &subject,
            before.as_ref(),
            after_state.as_ref(),
        );
        let Some(relevance) = relevance else {
            continue;
        };

        result.push(DiagnosticCandidate {
            event_id,
            occurred_at,
            source_stream: "v1".to_owned(),
            event_type,
            category: category.clone(),
            subject: sanitize_v1_subject(
                &category,
                &subject,
                before.as_ref(),
                after_state.as_ref(),
            ),
            source,
            relevance: relevance.to_owned(),
            relation: "observed-after-known-good".to_owned(),
            changed_fields: Vec::new(),
            state_type: None,
        });
    }
    Ok(result)
}

fn list_relevant_v2_events(
    database_path: &Path,
    project_id: &str,
    after: &str,
    limit: usize,
    profiles: &[Profile],
) -> Result<Vec<DiagnosticCandidate>, CorrelationError> {
    list_v2_diagnostic_events(
        database_path,
        project_id,
        profiles,
        limit,
        V2DiagnosticWindow {
            start: after,
            end: None,
            inclusive: false,
            reverse: false,
            relation: "observed-after-known-good",
        },
    )
}

struct V2DiagnosticWindow<'a> {
    start: &'a str,
    end: Option<&'a str>,
    inclusive: bool,
    reverse: bool,
    relation: &'static str,
}

fn list_v2_diagnostic_events(
    database_path: &Path,
    project_id: &str,
    profiles: &[Profile],
    limit: usize,
    window: V2DiagnosticWindow<'_>,
) -> Result<Vec<DiagnosticCandidate>, CorrelationError> {
    let connection = open_database_read_only(database_path)?;
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='v2_events')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok(Vec::new());
    }
    let comparison = if window.inclusive { ">=" } else { ">" };
    let order = if window.reverse { "DESC" } else { "ASC" };
    let sql = format!(
        "SELECT id, occurred_at, event_type, category, subject, source,
            CASE WHEN length(details)<=65536 AND json_valid(details)
                 THEN CASE WHEN json_type(details,'$.changed_fields')='array'
                      THEN json_extract(details, '$.changed_fields') END END,
            CASE WHEN length(details)<=65536 AND json_valid(details)
                 THEN CASE WHEN json_type(details,'$.state_type')='text'
                      THEN json_extract(details, '$.state_type') END END
         FROM v2_events
         WHERE attribution_status='resolved'
           AND attribution_profile IN (SELECT value FROM json_each(?1))
           AND attribution_profile=sm_v2_profile(event_type, category, source)
           AND sm_time(occurred_at) {comparison} sm_time(?2)
           AND (?3 IS NULL OR sm_time(occurred_at)<sm_time(?3))
           AND event_type NOT IN ('project_checkpoint_recorded','project_outcome_observed')
           AND (
              (source!='statememory-v2-toolchain' AND (
                 subject=?4 OR subject='developer-project:'||?4
                 OR (source='statememory-v2-developer' AND subject NOT LIKE 'developer-project:%')
                 OR source='statememory-v2-core'))
              OR (source='statememory-v2-toolchain'
                 AND (before_state IS NULL OR json_valid(before_state))
                 AND (after_state IS NULL OR json_valid(after_state))
                 AND COALESCE(CASE WHEN json_valid(before_state) THEN json_extract(before_state,'$.project_id') END,?4)=?4
                 AND COALESCE(CASE WHEN json_valid(after_state) THEN json_extract(after_state,'$.project_id') END,?4)=?4
                 AND (
                    CASE WHEN json_valid(before_state) THEN json_extract(before_state,'$.project_id') END=?4
                    OR CASE WHEN json_valid(after_state) THEN json_extract(after_state,'$.project_id') END=?4
                    OR (
                       COALESCE(CASE WHEN json_valid(before_state) THEN json_extract(before_state,'$.scope') END,'user')!='project'
                       AND COALESCE(CASE WHEN json_valid(after_state) THEN json_extract(after_state,'$.scope') END,'user')!='project'
                    )
                 ))
           )
         ORDER BY sm_time(occurred_at) {order}, id {order} LIMIT ?5"
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(params![
        profile_scope_json(profiles),
        window.start,
        window.end,
        project_id,
        limit as i64
    ])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let subject: String = row.get(4)?;
        let source: String = row.get(5)?;
        // Association is re-read as metadata, never inferred from an opaque ID.
        let project_associated: bool = if source == "statememory-v2-toolchain" {
            connection.query_row(
                "SELECT COALESCE(CASE WHEN json_valid(before_state) THEN json_extract(before_state,'$.project_id')=?2 END,0)
                     OR COALESCE(CASE WHEN json_valid(after_state) THEN json_extract(after_state,'$.project_id')=?2 END,0)
                 FROM v2_events WHERE id=?1", params![row.get::<_,i64>(0)?, project_id], |r|r.get(0),
            )?
        } else {
            false
        };
        let relevance = if source == "statememory-v2-toolchain" {
            if project_associated {
                "project-runtime"
            } else {
                "runtime-context"
            }
        } else if subject == project_id || subject == format!("developer-project:{project_id}") {
            "project"
        } else if source == "statememory-v2-core" {
            "system-context"
        } else {
            "developer-context"
        };
        let raw_fields: Option<String> = row.get(6)?;
        let mut changed_fields = Vec::new();
        if let Some(Value::Array(fields)) =
            raw_fields.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            for field in fields.iter().take(64).filter_map(Value::as_str) {
                if diagnostic_field_allowed(field) && !changed_fields.iter().any(|f| f == field) {
                    changed_fields.push(field.to_owned());
                }
            }
        }
        changed_fields.sort();
        let state_type: Option<String> = row.get(7)?;
        let state_type = state_type.filter(|s| {
            matches!(
                s.as_str(),
                "core-os"
                    | "core-hardware"
                    | "core-graphics"
                    | "core-displays"
                    | "core-storage"
                    | "core-audio"
                    | "core-input"
                    | "core-network"
                    | "core-power"
                    | "core-thermal"
                    | "core-usb"
                    | "core-system-services"
                    | "core-packages"
                    | "developer-descriptors"
                    | "developer-toolchain-project-request"
                    | "developer-toolchain-manager-installed"
            )
        });
        out.push(DiagnosticCandidate {
            event_id: row.get(0)?,
            occurred_at: row.get(1)?,
            event_type: row.get(2)?,
            category: row.get(3)?,
            subject,
            source,
            source_stream: "v2".into(),
            relevance: relevance.into(),
            relation: window.relation.into(),
            changed_fields,
            state_type,
        });
    }
    Ok(out)
}

pub(crate) fn diagnostic_field_allowed(field: &str) -> bool {
    field.len() <= 64
        && matches!(
            field,
            "requested_version"
                | "requested_version_opaque"
                | "runtime_relationship"
                | "runtime_ref"
                | "version"
                | "tool"
                | "configured"
                | "project_selected"
                | "installed"
                | "active"
                | "scope"
                | "descriptors"
                | "requirements"
                | "kernel_release"
                | "os_release"
                | "status"
                | "driver"
                | "drivers"
                | "devices"
                | "displays"
                | "packages"
                | "services"
                | "cpu"
                | "memory"
                | "storage"
                | "network"
                | "power"
                | "thermal"
                | "graphics"
                | "probe_status"
                | "retained_fields"
        )
}

fn build_pre_failure_window(
    database_path: &Path,
    project_id: &str,
    failure: &ProjectFailureBoundary,
    minutes: u64,
    profiles: &[Profile],
) -> Result<PreFailureEvidenceWindow, CorrelationError> {
    let failure_time = crate::chronology::parse(&failure.occurred_at).ok_or(
        CorrelationError::Invalid("invalid failure boundary timestamp"),
    )?;
    let minutes_i64 = i64::try_from(minutes)
        .map_err(|_| CorrelationError::Invalid("pre-failure window is too large"))?;
    let start_time = failure_time
        .minutes_before(minutes_i64)
        .ok_or(CorrelationError::Invalid(
            "pre-failure window is out of range",
        ))?;
    let start_at = start_time.to_rfc3339();
    let end_at = failure_time.to_rfc3339();

    let mut candidates = Vec::new();
    candidates.extend(list_windowed_v1_events(
        database_path,
        project_id,
        &start_at,
        &end_at,
        MAX_TIMELINE_LIMIT + 1,
        profiles,
    )?);
    candidates.extend(list_windowed_v2_events(
        database_path,
        project_id,
        &start_at,
        &end_at,
        MAX_TIMELINE_LIMIT + 1,
        profiles,
    )?);
    candidates.sort_by(compare_candidates);

    let truncated = candidates.len() > MAX_TIMELINE_LIMIT;
    if truncated {
        let excess = candidates.len() - MAX_TIMELINE_LIMIT;
        candidates.drain(0..excess);
    }

    Ok(PreFailureEvidenceWindow {
        minutes,
        start_at,
        end_at,
        candidate_event_refs: candidates
            .into_iter()
            .map(|candidate| DiagnosticEventRef {
                source_stream: candidate.source_stream,
                event_id: candidate.event_id,
            })
            .collect(),
        truncated,
    })
}

fn list_windowed_v1_events(
    database_path: &Path,
    project_id: &str,
    start_at: &str,
    end_at: &str,
    limit: usize,
    profiles: &[Profile],
) -> Result<Vec<DiagnosticCandidate>, CorrelationError> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT id, occurred_at, event_type, category, subject, source,
               before_state, after_state
        FROM events
        WHERE attribution_status = 'resolved'
          AND attribution_profile IN (SELECT value FROM json_each(?1))
          AND attribution_profile=sm_v1_profile(event_type, category, source)
          AND sm_time(occurred_at) >= sm_time(?2)
          AND sm_time(occurred_at) < sm_time(?3)
          AND (
              (category = 'project' AND subject = ?4)
              OR (
                  category = 'software'
                  AND COALESCE(CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.project') END, ?4) = ?4
                  AND COALESCE(CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.project') END, ?4) = ?4
              )
          )
        ORDER BY sm_time(occurred_at) DESC, id DESC
        LIMIT ?5
        ",
    )?;
    let rows = statement.query_map(
        params![
            profile_scope_json(profiles),
            start_at,
            end_at,
            project_id,
            limit as i64
        ],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        },
    )?;

    let mut result = Vec::new();
    for row in rows {
        let (event_id, occurred_at, event_type, category, subject, source, before, after_state) =
            row?;
        let before = parse_optional_json(before)?;
        let after_state = parse_optional_json(after_state)?;
        let Some(relevance) = v1_relevance(
            project_id,
            &category,
            &subject,
            before.as_ref(),
            after_state.as_ref(),
        ) else {
            continue;
        };
        result.push(DiagnosticCandidate {
            event_id,
            occurred_at,
            source_stream: "v1".to_owned(),
            event_type,
            category: category.clone(),
            subject: sanitize_v1_subject(
                &category,
                &subject,
                before.as_ref(),
                after_state.as_ref(),
            ),
            source,
            relevance: relevance.to_owned(),
            relation: "observed-in-pre-failure-window".to_owned(),
            changed_fields: Vec::new(),
            state_type: None,
        });
    }
    Ok(result)
}

fn list_windowed_v2_events(
    database_path: &Path,
    project_id: &str,
    start_at: &str,
    end_at: &str,
    limit: usize,
    profiles: &[Profile],
) -> Result<Vec<DiagnosticCandidate>, CorrelationError> {
    list_v2_diagnostic_events(
        database_path,
        project_id,
        profiles,
        limit,
        V2DiagnosticWindow {
            start: start_at,
            end: Some(end_at),
            inclusive: true,
            reverse: true,
            relation: "observed-in-pre-failure-window",
        },
    )
}

fn build_recovery_interval(
    database_path: &Path,
    project_id: &str,
    failure: &ProjectFailureBoundary,
    recovery: &ProjectRecoveryBoundary,
    profiles: &[Profile],
) -> Result<RecoveryEvidenceInterval, CorrelationError> {
    let mut candidates = Vec::new();
    candidates.extend(list_recovery_v1_events(
        database_path,
        project_id,
        &failure.occurred_at,
        &recovery.observed_at,
        MAX_TIMELINE_LIMIT + 1,
        profiles,
    )?);
    candidates.extend(list_recovery_v2_events(
        database_path,
        project_id,
        &failure.occurred_at,
        &recovery.observed_at,
        MAX_TIMELINE_LIMIT + 1,
        profiles,
    )?);
    candidates.sort_by(compare_candidates);

    let truncated = candidates.len() > MAX_TIMELINE_LIMIT;
    if truncated {
        let excess = candidates.len() - MAX_TIMELINE_LIMIT;
        candidates.drain(0..excess);
    }

    Ok(RecoveryEvidenceInterval {
        start_at: failure.occurred_at.clone(),
        end_at: recovery.observed_at.clone(),
        candidate_event_refs: candidates
            .into_iter()
            .map(|candidate| DiagnosticEventRef {
                source_stream: candidate.source_stream,
                event_id: candidate.event_id,
            })
            .collect(),
        truncated,
    })
}

fn list_recovery_v1_events(
    database_path: &Path,
    project_id: &str,
    start_at: &str,
    end_at: &str,
    limit: usize,
    profiles: &[Profile],
) -> Result<Vec<DiagnosticCandidate>, CorrelationError> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT id, occurred_at, event_type, category, subject, source,
               before_state, after_state
        FROM events
        WHERE attribution_status = 'resolved'
          AND attribution_profile IN (SELECT value FROM json_each(?1))
          AND attribution_profile=sm_v1_profile(event_type, category, source)
          AND sm_time(occurred_at) > sm_time(?2)
          AND sm_time(occurred_at) < sm_time(?3)
          AND (
              (category = 'project' AND subject = ?4)
              OR (
                  category = 'software'
                  AND COALESCE(CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.project') END, ?4) = ?4
                  AND COALESCE(CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.project') END, ?4) = ?4
              )
          )
        ORDER BY sm_time(occurred_at) DESC, id DESC
        LIMIT ?5
        ",
    )?;
    let rows = statement.query_map(
        params![
            profile_scope_json(profiles),
            start_at,
            end_at,
            project_id,
            limit as i64
        ],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        },
    )?;

    let mut result = Vec::new();
    for row in rows {
        let (event_id, occurred_at, event_type, category, subject, source, before, after_state) =
            row?;
        let before = parse_optional_json(before)?;
        let after_state = parse_optional_json(after_state)?;
        let Some(relevance) = v1_relevance(
            project_id,
            &category,
            &subject,
            before.as_ref(),
            after_state.as_ref(),
        ) else {
            continue;
        };
        result.push(DiagnosticCandidate {
            event_id,
            occurred_at,
            source_stream: "v1".to_owned(),
            event_type,
            category: category.clone(),
            subject: sanitize_v1_subject(
                &category,
                &subject,
                before.as_ref(),
                after_state.as_ref(),
            ),
            source,
            relevance: relevance.to_owned(),
            relation: "observed-between-failure-and-recovery".to_owned(),
            changed_fields: Vec::new(),
            state_type: None,
        });
    }
    Ok(result)
}

fn list_recovery_v2_events(
    database_path: &Path,
    project_id: &str,
    start_at: &str,
    end_at: &str,
    limit: usize,
    profiles: &[Profile],
) -> Result<Vec<DiagnosticCandidate>, CorrelationError> {
    list_v2_diagnostic_events(
        database_path,
        project_id,
        profiles,
        limit,
        V2DiagnosticWindow {
            start: start_at,
            end: Some(end_at),
            inclusive: false,
            reverse: true,
            relation: "observed-between-failure-and-recovery",
        },
    )
}

fn find_first_project_failure(
    database_path: &Path,
    project_id: &str,
    after: &str,
) -> Result<Option<ProjectFailureBoundary>, CorrelationError> {
    let connection = open_database_read_only(database_path)?;
    let has_events: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_events')",
        [],
        |row| row.get(0),
    )?;
    if !has_events {
        return Ok(None);
    }

    let row = connection
        .query_row(
            "
            SELECT id, occurred_at, after_state
            FROM v2_events
            WHERE sm_time(occurred_at) > sm_time(?)
              AND attribution_status = 'resolved'
              AND attribution_profile = 'developer'
              AND event_type = 'project_outcome_observed'
              AND category = 'project'
              AND subject = ?
              AND source = 'statememory-v2-project-outcome'
            ORDER BY sm_time(occurred_at) ASC, id ASC
            LIMIT 1
            ",
            params![after, project_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;

    let Some((event_id, occurred_at, after_state)) = row else {
        return Ok(None);
    };
    let state: Value = serde_json::from_str(&after_state)
        .map_err(|_| CorrelationError::Invalid("invalid project outcome state"))?;
    let object = state.as_object().ok_or(CorrelationError::Invalid(
        "project outcome state must be an object",
    ))?;
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .filter(|value| matches!(*value, "build" | "tests"))
        .ok_or(CorrelationError::Invalid("invalid project outcome kind"))?;
    let status = object
        .get("status")
        .and_then(Value::as_str)
        .filter(|value| matches!(*value, "failed" | "degraded"))
        .ok_or(CorrelationError::Invalid("invalid project outcome status"))?;
    let source_label = object
        .get("source_label")
        .and_then(Value::as_str)
        .filter(|value| safe_outcome_source_label(value))
        .ok_or(CorrelationError::Invalid(
            "invalid project outcome source label",
        ))?;

    Ok(Some(ProjectFailureBoundary {
        event_id,
        occurred_at,
        kind: kind.to_owned(),
        status: status.to_owned(),
        source_label: source_label.to_owned(),
        source_stream: "v2".to_owned(),
        relation: "first-observed-failure-or-degradation-after-known-good".to_owned(),
    }))
}

fn safe_outcome_source_label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn v1_relevance(
    project_id: &str,
    category: &str,
    subject: &str,
    before: Option<&Value>,
    after: Option<&Value>,
) -> Option<&'static str> {
    if category == "project" && subject == project_id {
        return Some("project");
    }

    if category == "software" {
        if state_project(before).is_some_and(|project| project != project_id)
            || state_project(after).is_some_and(|project| project != project_id)
        {
            return None;
        }
        if state_mentions_project(before, project_id) || state_mentions_project(after, project_id) {
            return Some("project-runtime");
        }
        return Some("system-software");
    }

    None
}

fn state_project(state: Option<&Value>) -> Option<&str> {
    state
        .and_then(|value| value.get("project"))
        .and_then(Value::as_str)
}

fn state_mentions_project(state: Option<&Value>, project_id: &str) -> bool {
    state_project(state) == Some(project_id)
}

fn sanitize_v1_subject(
    category: &str,
    subject: &str,
    before: Option<&Value>,
    after: Option<&Value>,
) -> String {
    if category != "software" {
        return subject.to_owned();
    }

    let state = after.or(before);
    let name = state
        .and_then(|value| value.get("name"))
        .and_then(Value::as_str)
        .or_else(|| {
            state
                .and_then(|value| value.get("kind"))
                .and_then(Value::as_str)
        });
    let manager = state
        .and_then(|value| value.get("manager"))
        .and_then(Value::as_str);

    match (name, manager) {
        (Some(name), Some(manager)) => format!("{name} [{manager}]"),
        (Some(name), None) => name.to_owned(),
        _ => format!("software:{}", short_hash(subject)),
    }
}

pub(crate) fn coverage_limitations(
    database_path: &Path,
    profiles: &[Profile],
) -> Result<Vec<Value>, CorrelationError> {
    coverage_projection(database_path, profiles, false)
}

pub(crate) fn context_coverage(
    database_path: &Path,
    profiles: &[Profile],
) -> Result<Vec<Value>, CorrelationError> {
    coverage_projection(database_path, profiles, true)
}

fn coverage_projection(
    database_path: &Path,
    profiles: &[Profile],
    context: bool,
) -> Result<Vec<Value>, CorrelationError> {
    const IDS: &[&str] = &[
        "projects",
        "path",
        "nvm",
        "uv",
        "rustup",
        "project-python-environments",
        "project-descriptors",
        "developer-descriptors",
        "developer-toolchains",
        "core-os",
        "core-hardware",
        "core-graphics",
    ];
    let connection = open_database_read_only(database_path)?;
    let mut limitations = Vec::new();
    let mut seen = BTreeSet::<(String, String)>::new();
    if !profiles.contains(&Profile::Core) {
        limitations.push(json!({"stream":"policy","profile":"core","coverage_status":"unavailable","reason_code":"profile-disabled"}));
    }
    for (stream, table) in [
        ("v1", "collector_coverage"),
        ("v2", "v2_collector_coverage"),
    ] {
        let exists: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
            [table],
            |r| r.get(0),
        )?;
        if !exists {
            continue;
        }
        let has_attr = crate::storage::table_has_column(&connection, table, "attribution_status")?;
        let clocks = if stream == "v2" {
            let has_last_success =
                crate::storage::table_has_column(&connection, table, "last_success_at")?;
            let has_last_attempt =
                crate::storage::table_has_column(&connection, table, "last_attempt_at")?;
            let success_col = if has_last_success {
                "last_success_at"
            } else {
                "NULL"
            };
            let attempt_col = if has_last_attempt {
                "last_attempt_at"
            } else {
                "NULL"
            };
            format!("{success_col},{attempt_col},observed_at")
        } else {
            "last_success_at,NULL,NULL".to_string()
        };
        let reason = if context {
            "CASE WHEN length(CAST(reason_code AS BLOB))<=256 THEN reason_code ELSE 'reason-withheld' END"
        } else {
            "reason_code"
        };
        let status = if context {
            "CASE WHEN length(coverage_status)<=32 THEN coverage_status ELSE 'unknown' END"
        } else {
            "coverage_status"
        };
        let clocks = if context {
            clocks
                .split(',')
                .map(|field| {
                    if field == "NULL" {
                        "NULL".to_string()
                    } else {
                        format!("CASE WHEN length(CAST({field} AS BLOB))<=128 THEN {field} END")
                    }
                })
                .collect::<Vec<_>>()
                .join(",")
        } else {
            clocks
        };
        let selected = if context {
            Some(serde_json::to_string(IDS).map_err(StorageError::from)?)
        } else {
            None
        };
        let mut statement = if has_attr {
            connection.prepare(&format!(
                "SELECT collector_id,{status},{reason},attribution_profile,{clocks} FROM {table}
                 WHERE attribution_status='resolved' AND attribution_profile IN (SELECT value FROM json_each(?1))
                   AND (?2 IS NULL OR collector_id IN (SELECT value FROM json_each(?2))) ORDER BY collector_id"
            ))?
        } else {
            connection.prepare(&format!(
                "SELECT collector_id,{status},{reason},NULL,{clocks} FROM {table}
                 WHERE (?1 IS NULL OR collector_id IN (SELECT value FROM json_each(?1))) ORDER BY collector_id"
            ))?
        };
        let mut rows = if has_attr {
            statement.query(rusqlite::params![profile_scope_json(profiles), selected])?
        } else {
            statement.query(rusqlite::params![selected])?
        };
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let expected = if stream == "v2" {
                crate::attribution::classify_v2_coverage(&id)
            } else {
                crate::attribution::classify_v1_coverage(&id)
            };
            let attr = if has_attr {
                let stored: String = row.get(3)?;
                crate::attribution::Attribution::from_db_fields(Some(&stored), Some("resolved"))
            } else {
                expected
            };
            if attr != expected
                || !attr.is_visible_in_ordinary_view(profiles)
                || !crate::profile::is_collector_authorized(profiles, &id)
            {
                continue;
            }
            seen.insert((stream.into(), id.clone()));
            let status: String = row.get(1)?;
            let reason: Option<String> = row.get(2)?;
            let (status, reason) = if stream == "v2" {
                crate::environment_projection::project_coverage_fields(&id, status, reason)
            } else {
                (status, reason)
            };
            if status == "healthy" && !context {
                continue;
            }
            let reason = crate::command_failure_projection::project_coverage_reason(&id, reason);
            limitations.push(json!({"stream":stream,"collector_id":id,"coverage_status":status,
                "reason_code":reason,"last_success_at":row.get::<_,Option<String>>(4)?,
                "last_attempt_at":row.get::<_,Option<String>>(5)?,"observed_at":row.get::<_,Option<String>>(6)?,
                "freshness":"stored-coverage-clocks","last_verified_at":null,"last_changed_at":null}));
        }
    }
    let expected = [
        ("v1", "projects", Profile::Developer),
        ("v1", "path", Profile::Developer),
        ("v1", "nvm", Profile::Developer),
        ("v1", "uv", Profile::Developer),
        ("v1", "rustup", Profile::Developer),
        ("v1", "project-python-environments", Profile::Developer),
        ("v1", "project-descriptors", Profile::Developer),
        ("v2", "developer-descriptors", Profile::Developer),
        ("v2", "developer-toolchains", Profile::Developer),
        ("v2", "core-os", Profile::Core),
        ("v2", "core-hardware", Profile::Core),
        ("v2", "core-graphics", Profile::Core),
        ("v2", "core-storage", Profile::Core),
        ("v2", "core-displays", Profile::Core),
        ("v2", "core-network", Profile::Core),
        ("v2", "core-audio", Profile::Core),
        ("v2", "core-input", Profile::Core),
        ("v2", "core-power", Profile::Core),
        ("v2", "core-thermal", Profile::Core),
        ("v2", "core-usb", Profile::Core),
        ("v2", "core-filesystems", Profile::Core),
        ("v2", "core-pressure", Profile::Core),
        ("v2", "core-desktop-session", Profile::Core),
        ("v2", "core-user-services", Profile::Core),
        ("v2", "core-system-services", Profile::Core),
    ];
    for (stream, id, profile) in expected {
        if context && !IDS.contains(&id) {
            continue;
        }
        if profiles.contains(&profile) && !seen.contains(&(stream.into(), id.into())) {
            limitations.push(json!({"stream":stream,"collector_id":id,"coverage_status":"unknown",
                "reason_code":"coverage-not-recorded","freshness":"unknown","last_success_at":null,
                "last_attempt_at":null,"observed_at":null,"last_verified_at":null,"last_changed_at":null}));
        }
    }
    Ok(limitations)
}

fn build_diagnostic_groups(
    diff: &ProjectCheckpointDiff,
    candidates: &[DiagnosticCandidate],
) -> Vec<DiagnosticGroup> {
    let mut groups = BTreeMap::<String, DiagnosticGroup>::new();

    if diff.project_state_changed || diff.git_head_changed {
        let group = ensure_group(&mut groups, "project-state");
        group.evidence_basis.push("state-diff".to_owned());
        if diff.project_state_changed {
            group.signals.push("project-state-hash-changed".to_owned());
        }
        if diff.git_head_changed {
            group.signals.push("git-head-changed".to_owned());
        }
    }

    if diff.project_environment_changed {
        let group = ensure_group(&mut groups, "build-dependency-inputs");
        group.evidence_basis.push("state-diff".to_owned());
        group
            .signals
            .push("project-environment-hash-changed".to_owned());
    }

    if !diff.runtime_added.is_empty()
        || !diff.runtime_removed.is_empty()
        || !diff.runtime_changed.is_empty()
    {
        let group = ensure_group(&mut groups, "runtime-toolchain");
        group.evidence_basis.push("state-diff".to_owned());
        if !diff.runtime_added.is_empty() {
            group.signals.push("runtime-added".to_owned());
        }
        if !diff.runtime_removed.is_empty() {
            group.signals.push("runtime-removed".to_owned());
        }
        if !diff.runtime_changed.is_empty() {
            group.signals.push("runtime-state-changed".to_owned());
        }
    }

    for candidate in candidates {
        let group_id = candidate_group_id(candidate);
        let group = ensure_group(&mut groups, group_id);
        group.evidence_basis.push("timeline-event".to_owned());
        group.signals.push(candidate.event_type.clone());
        group.event_refs.push(DiagnosticEventRef {
            source_stream: candidate.source_stream.clone(),
            event_id: candidate.event_id,
        });

        match &group.first_observed_at {
            None => group.first_observed_at = Some(candidate.occurred_at.clone()),
            Some(current) if compare_timestamp_text(&candidate.occurred_at, current).is_lt() => {
                group.first_observed_at = Some(candidate.occurred_at.clone());
            }
            _ => {}
        }
        match &group.last_observed_at {
            None => group.last_observed_at = Some(candidate.occurred_at.clone()),
            Some(current) if compare_timestamp_text(&candidate.occurred_at, current).is_gt() => {
                group.last_observed_at = Some(candidate.occurred_at.clone());
            }
            _ => {}
        }
    }

    if let Some(core) = groups.get_mut("system-context") {
        let mut subdivisions = BTreeMap::<&str, Vec<Value>>::new();
        for c in candidates
            .iter()
            .filter(|c| candidate_group_id(c) == "system-context")
        {
            let kind = c.state_type.as_deref().unwrap_or(&c.subject);
            let id = if [
                "hardware", "graphics", "display", "storage", "audio", "input", "usb", "thermal",
                "power", "network",
            ]
            .iter()
            .any(|k| kind.contains(k))
            {
                "hardware-driver"
            } else if kind.contains("os") || kind.contains("package") || kind.contains("service") {
                "os-package-system"
            } else {
                "other-core-context"
            };
            subdivisions
                .entry(id)
                .or_default()
                .push(json!({"source_stream": c.source_stream, "event_id": c.event_id}));
        }
        core.subgroups = subdivisions
            .into_iter()
            .map(|(id, refs)| {
                json!({
                    "group_id":id,"event_count":refs.len(),"event_refs":refs,
                    "interpretation":"partition-of-parent-events","causation":"not-inferred"
                })
            })
            .collect();
    }
    let mut result = groups
        .into_values()
        .map(|mut group| {
            dedupe_sort(&mut group.evidence_basis);
            dedupe_sort(&mut group.signals);
            let mut seen_refs = BTreeSet::new();
            group
                .event_refs
                .retain(|event| seen_refs.insert((event.source_stream.clone(), event.event_id)));
            group
        })
        .collect::<Vec<_>>();

    result.sort_by(|left, right| {
        compare_optional_timestamps(&left.first_observed_at, &right.first_observed_at)
            .then_with(|| group_order(&left.group_id).cmp(&group_order(&right.group_id)))
            .then_with(|| left.group_id.cmp(&right.group_id))
    });
    result
}

fn ensure_group<'a>(
    groups: &'a mut BTreeMap<String, DiagnosticGroup>,
    group_id: &str,
) -> &'a mut DiagnosticGroup {
    groups
        .entry(group_id.to_owned())
        .or_insert_with(|| DiagnosticGroup {
            group_id: group_id.to_owned(),
            label: group_label(group_id).to_owned(),
            evidence_basis: Vec::new(),
            signals: Vec::new(),
            first_observed_at: None,
            last_observed_at: None,
            event_refs: Vec::new(),
            subgroups: Vec::new(),
        })
}

fn candidate_group_id(candidate: &DiagnosticCandidate) -> &'static str {
    if candidate.event_type.starts_with("project_environment_") {
        return "build-dependency-inputs";
    }
    match candidate.relevance.as_str() {
        "project" => {
            if candidate.source == "statememory-v2-developer" {
                "build-dependency-inputs"
            } else {
                "project-state"
            }
        }
        "project-runtime" | "runtime-context" => "runtime-toolchain",
        "developer-context" => "build-dependency-inputs",
        "system-software" => "system-software-context",
        "system-context" => "system-context",
        _ => "other-context",
    }
}

fn group_label(group_id: &str) -> &'static str {
    match group_id {
        "project-state" => "Project and Git state",
        "build-dependency-inputs" => "Build and dependency inputs",
        "runtime-toolchain" => "Runtime and toolchain state",
        "system-software-context" => "System software context",
        "system-context" => "Core system context",
        _ => "Other observed context",
    }
}

fn group_order(group_id: &str) -> u8 {
    match group_id {
        "project-state" => 0,
        "build-dependency-inputs" => 1,
        "runtime-toolchain" => 2,
        "system-software-context" => 3,
        "system-context" => 4,
        _ => 5,
    }
}

fn compare_timestamp_text(left: &str, right: &str) -> Ordering {
    parse_time(left).cmp(&parse_time(right))
}

fn compare_optional_timestamps(left: &Option<String>, right: &Option<String>) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => compare_timestamp_text(left, right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn dedupe_sort(values: &mut Vec<String>) {
    let unique = values.drain(..).collect::<BTreeSet<_>>();
    values.extend(unique);
}

fn event_ref_to_json(event: &DiagnosticEventRef) -> Value {
    json!({
        "source_stream": event.source_stream,
        "event_id": event.event_id,
    })
}

fn pre_failure_window_to_json(window: &PreFailureEvidenceWindow) -> Value {
    json!({
        "minutes": window.minutes,
        "start_at": window.start_at,
        "end_at": window.end_at,
        "candidate_event_refs": window
            .candidate_event_refs
            .iter()
            .map(event_ref_to_json)
            .collect::<Vec<_>>(),
        "truncated": window.truncated,
        "interpretation": "bounded-pre-failure-temporal-window",
        "causation": "not-inferred",
    })
}

fn recovery_boundary_to_json(recovery: &ProjectRecoveryBoundary) -> Value {
    json!({
        "checkpoint_id": recovery.checkpoint_id,
        "observed_at": recovery.observed_at,
        "success_source": recovery.success_source,
        "relation": recovery.relation,
        "interpretation": "observed-known-good-recovery-boundary",
        "causation": "not-inferred",
    })
}

fn recovery_interval_to_json(interval: &RecoveryEvidenceInterval) -> Value {
    json!({
        "start_at": interval.start_at,
        "end_at": interval.end_at,
        "candidate_event_refs": interval
            .candidate_event_refs
            .iter()
            .map(event_ref_to_json)
            .collect::<Vec<_>>(),
        "truncated": interval.truncated,
        "interpretation": "bounded-failure-to-recovery-interval",
        "causation": "not-inferred",
    })
}

fn failure_boundary_to_json(failure: &ProjectFailureBoundary) -> Value {
    json!({
        "event_id": failure.event_id,
        "occurred_at": failure.occurred_at,
        "kind": failure.kind,
        "status": failure.status,
        "source_label": failure.source_label,
        "source_stream": failure.source_stream,
        "relation": failure.relation,
        "interpretation": "observed-outcome-boundary",
        "causation": "not-inferred",
    })
}

fn group_to_json(group: &DiagnosticGroup) -> Value {
    json!({
        "group_id": group.group_id,
        "label": group.label,
        "evidence_basis": group.evidence_basis,
        "signals": group.signals,
        "first_observed_at": group.first_observed_at,
        "last_observed_at": group.last_observed_at,
        "event_refs": group.event_refs.iter().map(event_ref_to_json).collect::<Vec<_>>(),
        "event_count": group.event_refs.len(),
        "subgroups": group.subgroups,
        "interpretation": "candidate-change-group",
        "causation": "not-inferred",
    })
}

fn candidate_to_json(candidate: &DiagnosticCandidate) -> Value {
    json!({
        "event_id": candidate.event_id,
        "occurred_at": candidate.occurred_at,
        "source_stream": candidate.source_stream,
        "event_type": candidate.event_type,
        "category": candidate.category,
        "subject": candidate.subject,
        "source": candidate.source,
        "relevance": candidate.relevance,
        "relation": candidate.relation,
        "changed_fields": candidate.changed_fields,
        "state_type": candidate.state_type,
    })
}

fn compare_candidates(left: &DiagnosticCandidate, right: &DiagnosticCandidate) -> Ordering {
    let left_time = parse_time(&left.occurred_at);
    let right_time = parse_time(&right.occurred_at);
    left_time
        .cmp(&right_time)
        .then_with(|| left.source_stream.cmp(&right.source_stream))
        .then_with(|| left.event_id.cmp(&right.event_id))
}

fn parse_time(value: &str) -> Option<crate::chronology::Timestamp> {
    crate::chronology::parse(value)
}

fn parse_optional_json(value: Option<String>) -> Result<Option<Value>, CorrelationError> {
    value
        .map(|text| serde_json::from_str(&text))
        .transpose()
        .map_err(|_| CorrelationError::Invalid("invalid JSON in stored V1 event"))
}

fn short_hash(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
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
    use crate::storage::{initialize_database, put_observed_state, record_event, NewEvent};
    use crate::v2_storage::{initialize_v2_extension, record_v2_event, NewV2Event};
    use rusqlite::Connection;
    use serde_json::json;
    use tempfile::tempdir;

    fn seed_known_good(database: &Path) {
        initialize_database(database).unwrap();
        put_observed_state(
            database,
            "project",
            "demo",
            "2026-09-20T20:00:00Z",
            &json!({
                "name": "demo",
                "path": "/tmp/demo",
                "types": ["rust"],
                "git": {
                    "head": "0123456789abcdef0123456789abcdef01234567",
                    "dirty": false
                }
            }),
        )
        .unwrap();
        put_observed_state(
            database,
            "runtime",
            "python [/tmp/private/venv/bin/python] @ /tmp/private/venv",
            "2026-09-20T20:00:00Z",
            &json!({
                "name": "python",
                "manager": "venv",
                "project": "demo",
                "active_on_path": true,
                "real_path": "/tmp/private/venv/bin/python"
            }),
        )
        .unwrap();
        record_project_checkpoint(
            database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();
    }

    #[test]
    fn diagnostic_timeline_orders_v1_and_v2_candidates_after_checkpoint() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_known_good(&database);

        record_event(
            &database,
            NewEvent {
                occurred_at: "2026-09-20T20:06:00Z",
                recorded_at: "2026-09-20T20:06:00Z",
                event_type: "runtime_state_changed",
                category: "software",
                subject: "python [/tmp/private/venv/bin/python] @ /tmp/private/venv",
                source: "statememory-scan",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({
                    "name": "python",
                    "manager": "venv",
                    "project": "demo",
                    "real_path": "/tmp/private/venv/bin/python"
                })),
                details: None,
                event_key: None,
            },
        )
        .unwrap();

        initialize_v2_extension(&database).unwrap();
        let developer_state = json!({
            "project_id": "demo",
            "descriptors": []
        });
        record_v2_event(
            &database,
            NewV2Event {
                occurred_at: "2026-09-20T20:07:00Z",
                recorded_at: "2026-09-20T20:07:00Z",
                event_type: "developer_state_changed",
                category: "project",
                subject: "developer-project:demo",
                source: "statememory-v2-developer",
                confidence: "direct",
                before_state: None,
                after_state: Some(&developer_state),
                details: None,
            },
        )
        .unwrap();

        let report = diagnose_project_since_known_good(&database, "demo", 20)
            .unwrap()
            .unwrap();
        assert_eq!(report.candidates.len(), 2);
        assert_eq!(report.candidates[0].occurred_at, "2026-09-20T20:06:00Z");
        assert_eq!(report.candidates[1].occurred_at, "2026-09-20T20:07:00Z");
        let serialized =
            diagnostic_report_to_json(&report, &database, &[Profile::Core, Profile::Developer])
                .unwrap()
                .to_string();
        assert!(!serialized.contains("/tmp/private"));
        assert!(serialized.contains("python [venv]"));
        assert!(serialized.contains("\"causation\":\"not-inferred\""));
        assert!(serialized.contains("runtime-toolchain"));
        assert!(serialized.contains("build-dependency-inputs"));
    }

    #[test]
    fn diagnostic_timeline_excludes_checkpoint_bookkeeping_event() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_known_good(&database);

        let report = diagnose_project_since_known_good(&database, "demo", 20)
            .unwrap()
            .unwrap();
        assert!(report.candidates.is_empty());
        assert!(report.first_failure_or_degradation.is_none());
        assert!(report.candidate_event_refs_before_failure.is_empty());
        assert!(!report.changed);
    }

    #[test]
    fn diagnostic_identifies_first_failure_boundary_and_prior_candidates() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_known_good(&database);

        record_event(
            &database,
            NewEvent {
                occurred_at: "2026-09-20T20:06:00Z",
                recorded_at: "2026-09-20T20:06:00Z",
                event_type: "software_upgraded",
                category: "software",
                subject: "rustc",
                source: "test",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"name": "rustc", "project": "demo"})),
                details: None,
                event_key: None,
            },
        )
        .unwrap();
        let prior_event_id = crate::storage::current_revision(&database).unwrap();

        let first = record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:07:00Z",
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
                observed_at: "2026-09-20T20:08:00Z",
                kind: ProjectOutcomeKind::Build,
                status: ProjectOutcomeStatus::Degraded,
                source_label: "cargo-build",
            },
        )
        .unwrap();

        let report = diagnose_project_since_known_good(&database, "demo", 20)
            .unwrap()
            .unwrap();
        let failure = report.first_failure_or_degradation.as_ref().unwrap();
        assert_eq!(failure.event_id, first.event_id);
        assert_eq!(failure.occurred_at, "2026-09-20T20:07:00Z");
        assert_eq!(failure.kind, "tests");
        assert_eq!(failure.status, "failed");
        assert_eq!(failure.source_label, "cargo-test");
        assert_eq!(report.candidates.len(), 1);
        assert_eq!(
            report.candidate_event_refs_before_failure,
            vec![DiagnosticEventRef {
                source_stream: "v1".to_owned(),
                event_id: prior_event_id,
            }]
        );

        let serialized =
            diagnostic_report_to_json(&report, &database, &[Profile::Core, Profile::Developer])
                .unwrap()
                .to_string();
        assert!(serialized.contains("observed-outcome-boundary"));
        assert!(serialized.contains("first-observed-failure-or-degradation-after-known-good"));
        assert!(!serialized.contains("cargo-build"));
        assert!(serialized.contains("\"causation\":\"not-inferred\""));
    }

    #[test]
    fn historical_anchor_exposes_recovery_while_latest_baseline_moves_forward() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_known_good(&database);

        let original = latest_project_checkpoint(&database, "demo")
            .unwrap()
            .unwrap();

        record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:07:00Z",
                kind: ProjectOutcomeKind::Tests,
                status: ProjectOutcomeStatus::Failed,
                source_label: "cargo-test",
            },
        )
        .unwrap();

        record_event(
            &database,
            NewEvent {
                occurred_at: "2026-09-20T20:08:00Z",
                recorded_at: "2026-09-20T20:08:00Z",
                event_type: "software_upgraded",
                category: "software",
                subject: "rustc",
                source: "test",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({
                    "name": "rustc",
                    "project": "demo"
                })),
                details: None,
                event_key: None,
            },
        )
        .unwrap();
        let recovery_candidate_id = crate::storage::current_revision(&database).unwrap();

        let recovery = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:09:00Z",
                success_source: CheckpointSuccessSource::BuildAndTestsPassed,
            },
        )
        .unwrap();

        let incident = diagnose_project_since_checkpoint_with_window(
            &database,
            "demo",
            &original.checkpoint_id,
            20,
            None,
        )
        .unwrap()
        .unwrap();

        let failure = incident.first_failure_or_degradation.as_ref().unwrap();
        assert_eq!(failure.occurred_at, "2026-09-20T20:07:00Z");

        let recovery_boundary = incident.first_known_good_after_failure.as_ref().unwrap();
        assert_eq!(recovery_boundary.checkpoint_id, recovery.checkpoint_id);
        assert_eq!(recovery_boundary.observed_at, "2026-09-20T20:09:00Z");
        assert_eq!(
            recovery_boundary.relation,
            "first-observed-known-good-after-failure"
        );

        let interval = incident.recovery_evidence_interval.as_ref().unwrap();
        assert_eq!(interval.start_at, "2026-09-20T20:07:00Z");
        assert_eq!(interval.end_at, "2026-09-20T20:09:00Z");
        assert_eq!(
            interval.candidate_event_refs,
            vec![DiagnosticEventRef {
                source_stream: "v1".to_owned(),
                event_id: recovery_candidate_id,
            }]
        );

        let latest = diagnose_project_since_known_good(&database, "demo", 20)
            .unwrap()
            .unwrap();
        assert_eq!(latest.checkpoint_id, recovery.checkpoint_id);
        assert!(latest.first_failure_or_degradation.is_none());
        assert!(latest.first_known_good_after_failure.is_none());
        assert!(latest.recovery_evidence_interval.is_none());

        let serialized =
            diagnostic_report_to_json(&incident, &database, &[Profile::Core, Profile::Developer])
                .unwrap()
                .to_string();
        assert!(serialized.contains("observed-known-good-recovery-boundary"));
        assert!(serialized.contains("bounded-failure-to-recovery-interval"));
        assert!(serialized.contains("\"causation\":\"not-inferred\""));
    }

    #[test]
    fn pre_failure_window_is_independent_of_full_timeline_limit() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_known_good(&database);

        for (occurred_at, subject) in [
            ("2026-09-20T20:06:00Z", "old-change"),
            ("2026-09-20T20:09:30Z", "near-change"),
        ] {
            record_event(
                &database,
                NewEvent {
                    occurred_at,
                    recorded_at: occurred_at,
                    event_type: "software_upgraded",
                    category: "software",
                    subject,
                    source: "test",
                    observation_type: "observed",
                    confidence: "direct",
                    before_state: None,
                    after_state: Some(&json!({"name": subject, "project": "demo"})),
                    details: None,
                    event_key: None,
                },
            )
            .unwrap();
        }
        let connection = Connection::open(&database).unwrap();
        let near_event_id: i64 = connection
            .query_row(
                "SELECT id FROM events WHERE subject = 'near-change'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        drop(connection);

        record_project_outcome(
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

        let report = diagnose_project_since_known_good_with_window(&database, "demo", 1, Some(1))
            .unwrap()
            .unwrap();
        assert!(report.truncated);
        let window = report.pre_failure_evidence_window.unwrap();
        assert_eq!(window.minutes, 1);
        assert_eq!(
            window.candidate_event_refs,
            vec![DiagnosticEventRef {
                source_stream: "v1".to_owned(),
                event_id: near_event_id,
            }]
        );
        assert!(!window.truncated);
    }

    #[test]
    fn pre_failure_window_rejects_zero_and_excessive_ranges() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_known_good(&database);

        assert!(
            diagnose_project_since_known_good_with_window(&database, "demo", 20, Some(0),).is_err()
        );
        assert!(diagnose_project_since_known_good_with_window(
            &database,
            "demo",
            20,
            Some(MAX_PRE_FAILURE_WINDOW_MINUTES + 1),
        )
        .is_err());
    }

    #[test]
    fn grouped_diagnostics_are_evidence_categories_not_rankings() {
        let diff = ProjectCheckpointDiff {
            checkpoint_id: "pcp-test".to_owned(),
            project_id: "demo".to_owned(),
            checkpoint_observed_at: "2026-09-20T20:05:00Z".to_owned(),
            comparison_qualification: json!({"project":true,"environment":true,"git_head":false}),
            project_state_changed: true,
            project_environment_changed: true,
            git_head_before: None,
            git_head_now: None,
            git_head_changed: false,
            runtime_added: Vec::new(),
            runtime_removed: Vec::new(),
            runtime_changed: Vec::new(),
            changed: true,
        };
        let candidates = vec![DiagnosticCandidate {
            event_id: 9,
            occurred_at: "2026-09-20T20:06:00Z".to_owned(),
            source_stream: "v2".to_owned(),
            event_type: "developer_state_changed".to_owned(),
            category: "project".to_owned(),
            subject: "developer-project:demo".to_owned(),
            source: "statememory-v2-developer".to_owned(),
            relevance: "developer-context".to_owned(),
            relation: "observed-after-known-good".to_owned(),
            changed_fields: Vec::new(),
            state_type: None,
        }];

        let groups = build_diagnostic_groups(&diff, &candidates);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].group_id, "build-dependency-inputs");
        assert_eq!(groups[0].event_refs[0].event_id, 9);
        assert_eq!(groups[0].event_refs[0].source_stream, "v2");
        let serialized =
            serde_json::to_string(&groups.iter().map(group_to_json).collect::<Vec<_>>()).unwrap();
        assert!(serialized.contains("candidate-change-group"));
        assert!(serialized.contains("not-inferred"));
        assert!(!serialized.contains("score"));
        assert!(!serialized.contains("probability"));
        assert!(!serialized.contains("likely"));
    }

    #[test]
    fn diagnostic_timeline_is_bounded_and_reports_truncation() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_known_good(&database);

        for index in 0..5 {
            let occurred_at = format!("2026-09-20T20:{:02}:00Z", 6 + index);
            let subject = format!("pkg-{index}");
            let state = json!({"name": subject});
            record_event(
                &database,
                NewEvent {
                    occurred_at: &occurred_at,
                    recorded_at: &occurred_at,
                    event_type: "software_upgraded",
                    category: "software",
                    subject: &subject,
                    source: "apt",
                    observation_type: "observed",
                    confidence: "direct",
                    before_state: None,
                    after_state: Some(&state),
                    details: None,
                    event_key: None,
                },
            )
            .unwrap();
        }

        let report = diagnose_project_since_known_good(&database, "demo", 2)
            .unwrap()
            .unwrap();
        assert_eq!(report.candidates.len(), 2);
        assert!(report.truncated);
    }
}
