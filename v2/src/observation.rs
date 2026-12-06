use crate::storage::{
    get_observed_state_conn, open_database_read_write, put_observed_state_conn, record_event_conn,
    NewEvent, StorageError,
};
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservationResult {
    pub changed: bool,
    pub event_id: Option<i64>,
}

#[allow(clippy::too_many_arguments)]
pub fn record_observation(
    database_path: &Path,
    state_type: &str,
    subject: &str,
    state: &Value,
    observed_at: &str,
    category: &str,
    first_event_type: &str,
    changed_event_type: &str,
    source: &str,
    ignored_fields: &[&str],
) -> Result<ObservationResult, StorageError> {
    let mut connection = open_database_read_write(database_path)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let result = record_observation_tx(
        &tx,
        state_type,
        subject,
        state,
        observed_at,
        category,
        first_event_type,
        changed_event_type,
        source,
        ignored_fields,
    )?;
    tx.commit()?;
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
pub fn record_observation_tx(
    conn: &Connection,
    state_type: &str,
    subject: &str,
    state: &Value,
    observed_at: &str,
    category: &str,
    first_event_type: &str,
    changed_event_type: &str,
    source: &str,
    ignored_fields: &[&str],
) -> Result<ObservationResult, StorageError> {
    let previous = get_observed_state_conn(conn, state_type, subject)?;
    if previous.as_ref() == Some(state) {
        return Ok(ObservationResult {
            changed: false,
            event_id: None,
        });
    }

    if let Some(previous_state) = &previous {
        if comparable(previous_state, ignored_fields) == comparable(state, ignored_fields) {
            put_observed_state_conn(conn, state_type, subject, observed_at, state)?;
            return Ok(ObservationResult {
                changed: false,
                event_id: None,
            });
        }
    }

    let event_type = if previous.is_none() {
        first_event_type
    } else {
        changed_event_type
    };
    let changed_fields = changed_fields(previous.as_ref(), state, ignored_fields);
    let details = json!({"changed_fields": changed_fields});

    let event_id = record_event_conn(
        conn,
        NewEvent {
            occurred_at: observed_at,
            recorded_at: observed_at,
            event_type,
            category,
            subject,
            source,
            observation_type: "observed",
            confidence: "direct",
            before_state: previous.as_ref(),
            after_state: Some(state),
            details: Some(&details),
            event_key: None,
        },
    )?;
    put_observed_state_conn(conn, state_type, subject, observed_at, state)?;

    Ok(ObservationResult {
        changed: true,
        event_id: Some(event_id),
    })
}

fn comparable(state: &Value, ignored_fields: &[&str]) -> Value {
    let Some(object) = state.as_object() else {
        return state.clone();
    };
    let filtered = object
        .iter()
        .filter(|(key, _)| !ignored_fields.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map<_, _>>();
    Value::Object(filtered)
}

fn changed_fields(before: Option<&Value>, after: &Value, ignored_fields: &[&str]) -> Vec<String> {
    let before = before.and_then(Value::as_object);
    let after = after.as_object();
    let mut keys = BTreeSet::new();

    if let Some(before) = before {
        keys.extend(before.keys().cloned());
    }
    if let Some(after) = after {
        keys.extend(after.keys().cloned());
    }

    keys.into_iter()
        .filter(|key| !ignored_fields.contains(&key.as_str()))
        .filter(|key| {
            before.and_then(|object| object.get(key)) != after.and_then(|object| object.get(key))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{current_revision, initialize_database};
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn records_first_and_meaningful_changes_only() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let first = json!({"version": "1", "volatile": "a"});
        let result = record_observation(
            &database,
            "runtime",
            "rust",
            &first,
            "2026-08-19T19:00:00Z",
            "runtime",
            "runtime_discovered",
            "runtime_changed",
            "statememory-scan",
            &["volatile"],
        )
        .unwrap();
        assert!(result.changed);
        let first_revision = current_revision(&database).unwrap();

        let volatile_only = json!({"version": "1", "volatile": "b"});
        let result = record_observation(
            &database,
            "runtime",
            "rust",
            &volatile_only,
            "2026-08-19T19:01:00Z",
            "runtime",
            "runtime_discovered",
            "runtime_changed",
            "statememory-scan",
            &["volatile"],
        )
        .unwrap();
        assert!(!result.changed);
        assert_eq!(current_revision(&database).unwrap(), first_revision);

        let changed = json!({"version": "2", "volatile": "c"});
        let result = record_observation(
            &database,
            "runtime",
            "rust",
            &changed,
            "2026-08-19T19:02:00Z",
            "runtime",
            "runtime_discovered",
            "runtime_changed",
            "statememory-scan",
            &["volatile"],
        )
        .unwrap();
        assert!(result.changed);
        assert!(current_revision(&database).unwrap() > first_revision);
    }
}
