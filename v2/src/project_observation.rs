//! Project-only reconciliation. Existing JSON/SQLite contracts; no schema change.
use crate::collectors::project::{git_observation_complete, merge_last_known_good_git};
use crate::observation::ObservationResult;
use crate::storage::{put_observed_state_conn, record_event_conn, NewEvent, StorageError};
use rusqlite::{OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

fn comparable(mut project: Value) -> Value {
    if let Some(git) = project.get_mut("git").and_then(Value::as_object_mut) {
        for key in [
            "probe_status",
            "probe_error",
            "probe_results",
            "last_known_good_preserved",
        ] {
            git.remove(key);
        }
    }
    project
}

pub(crate) fn record_project_observation(
    database: &Path,
    subject: &str,
    state: &Value,
    at: &str,
    source: &str,
) -> Result<ObservationResult, StorageError> {
    let mut connection = crate::storage::open_database_read_write(database)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Filter by authoritative attribution before decoding or importing a predecessor.
    let previous: Option<(String, String)> = tx.query_row(
        "SELECT observed_at, state_json FROM observed_states WHERE state_type='project' AND subject=? AND attribution_profile='developer' AND attribution_status='resolved'",
        [subject], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
    let previous = previous
        .map(|(time, text)| serde_json::from_str::<Value>(&text).map(|state| (time, state)))
        .transpose()?;
    let mut current = state.clone();
    if let Some((_, previous)) = &previous {
        merge_last_known_good_git(&mut current, previous);
    }
    let changed = previous
        .as_ref()
        .map(|(_, previous)| comparable(previous.clone()))
        != Some(comparable(current.clone()));
    let event_id = if changed {
        let before = previous.as_ref().map(|(_, state)| state);
        let comparison = comparable(current.clone());
        let previous_comparison = before.map(|state| comparable(state.clone()));
        let fields = comparison
            .as_object()
            .map(|object| {
                object
                    .keys()
                    .filter(|key| {
                        previous_comparison
                            .as_ref()
                            .and_then(|value| value.get(*key))
                            != comparison.get(*key)
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Some(record_event_conn(
            &tx,
            NewEvent {
                occurred_at: at,
                recorded_at: at,
                event_type: if before.is_some() {
                    "project_state_changed"
                } else {
                    "project_discovered"
                },
                category: "project",
                subject,
                source,
                observation_type: "observed",
                confidence: "direct",
                before_state: before,
                after_state: Some(&current),
                details: Some(&json!({"changed_fields":fields})),
                event_key: None,
            },
        )?)
    } else {
        None
    };
    // One existing envelope clock cannot describe individual fields. Keep its
    // conservative previous time whenever any Git source is unverified; genuine
    // successful changes still get events at the attempt time above.
    let verification_time = if git_observation_complete(&current) {
        at
    } else {
        previous
            .as_ref()
            .map(|(time, _)| time.as_str())
            .unwrap_or(at)
    };
    put_observed_state_conn(&tx, "project", subject, verification_time, &current)?;
    tx.commit()?;
    Ok(ObservationResult { changed, event_id })
}

pub(crate) fn reconcile_project_removals(
    database: &Path,
    subjects: &HashSet<String>,
    complete: bool,
    at: &str,
    source: &str,
) -> Result<Vec<ObservationResult>, StorageError> {
    if !complete {
        return Ok(Vec::new());
    }
    let mut connection = crate::storage::open_database_read_write(database)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let records = {
        let mut statement = tx.prepare("SELECT subject,state_json FROM observed_states WHERE state_type='project' AND attribution_profile='developer' AND attribution_status='resolved' ORDER BY subject")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let mut outcomes = Vec::new();
    for (subject, text) in records {
        if subjects.contains(&subject) {
            continue;
        }
        let state: Value = serde_json::from_str(&text)?;
        let event_id = record_event_conn(
            &tx,
            NewEvent {
                occurred_at: at,
                recorded_at: at,
                event_type: "project_removed",
                category: "project",
                subject: &subject,
                source,
                observation_type: "observed",
                confidence: "direct",
                before_state: Some(&state),
                after_state: None,
                details: Some(&json!({"removed":true})),
                event_key: None,
            },
        )?;
        tx.execute(
            "DELETE FROM observed_states WHERE state_type='project' AND subject=?",
            [&subject],
        )?;
        outcomes.push(ObservationResult {
            changed: true,
            event_id: Some(event_id),
        });
    }
    tx.commit()?;
    Ok(outcomes)
}
