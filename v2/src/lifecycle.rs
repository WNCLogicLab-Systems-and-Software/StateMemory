use crate::observation::ObservationResult;
use crate::storage::{
    delete_observed_state_conn, list_observed_states, open_database_read_write, record_event_conn,
    NewEvent, StorageError,
};
use rusqlite::TransactionBehavior;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;

#[allow(clippy::too_many_arguments)]
pub fn record_removal(
    database_path: &Path,
    state_type: &str,
    subject: &str,
    previous_state: &Value,
    observed_at: &str,
    category: &str,
    removed_event_type: &str,
    source: &str,
) -> Result<ObservationResult, StorageError> {
    let details = json!({"removed": true});
    let mut connection = open_database_read_write(database_path)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let event_id = record_event_conn(
        &tx,
        NewEvent {
            occurred_at: observed_at,
            recorded_at: observed_at,
            event_type: removed_event_type,
            category,
            subject,
            source,
            observation_type: "observed",
            confidence: "direct",
            before_state: Some(previous_state),
            after_state: None,
            details: Some(&details),
            event_key: None,
        },
    )?;

    delete_observed_state_conn(&tx, state_type, subject)?;
    tx.commit()?;
    Ok(ObservationResult {
        changed: true,
        event_id: Some(event_id),
    })
}

#[allow(clippy::too_many_arguments)]
pub fn reconcile_removals<F>(
    database_path: &Path,
    state_type: &str,
    current_subjects: &HashSet<String>,
    complete: bool,
    observed_at: &str,
    category: &str,
    removed_event_type: &str,
    source: &str,
    state_filter: Option<F>,
) -> Result<Vec<ObservationResult>, StorageError>
where
    F: Fn(&str, &Value) -> bool,
{
    if !complete {
        return Ok(Vec::new());
    }

    let mut results = Vec::new();
    for (subject, state) in list_observed_states(database_path, state_type)? {
        if let Some(filter) = &state_filter {
            if !filter(&subject, &state) {
                continue;
            }
        }
        if current_subjects.contains(&subject) {
            continue;
        }
        results.push(record_removal(
            database_path,
            state_type,
            &subject,
            &state,
            observed_at,
            category,
            removed_event_type,
            source,
        )?);
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{get_observed_state, initialize_database, put_observed_state};
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn incomplete_coverage_never_manufactures_removal() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        put_observed_state(
            &database,
            "runtime",
            "rust",
            "2026-08-19T19:00:00Z",
            &json!({"name": "rust"}),
        )
        .unwrap();

        let results = reconcile_removals(
            &database,
            "runtime",
            &HashSet::new(),
            false,
            "2026-08-19T19:10:00Z",
            "runtime",
            "runtime_removed",
            "statememory-scan",
            None::<fn(&str, &Value) -> bool>,
        )
        .unwrap();

        assert!(results.is_empty());
        assert!(get_observed_state(&database, "runtime", "rust")
            .unwrap()
            .is_some());
    }

    #[test]
    fn complete_coverage_records_removal_and_drops_only_current_state() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        put_observed_state(
            &database,
            "runtime",
            "rust",
            "2026-08-19T19:00:00Z",
            &json!({"name": "rust"}),
        )
        .unwrap();

        let results = reconcile_removals(
            &database,
            "runtime",
            &HashSet::new(),
            true,
            "2026-08-19T19:10:00Z",
            "runtime",
            "runtime_removed",
            "statememory-scan",
            None::<fn(&str, &Value) -> bool>,
        )
        .unwrap();

        assert_eq!(results.len(), 1);
        assert!(get_observed_state(&database, "runtime", "rust")
            .unwrap()
            .is_none());
    }
}
