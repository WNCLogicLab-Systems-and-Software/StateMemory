use crate::storage::{open_database_read_write, StorageError};
use crate::v2_storage::{
    delete_v2_state_conn, get_v2_state_conn, put_v2_state_conn, record_v2_event_conn,
    refresh_v2_state_conn, touch_v2_state_verified_conn, NewV2Event,
};
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct V2ObservationResult {
    pub changed: bool,
    pub event_id: Option<i64>,
}

#[allow(clippy::too_many_arguments)]
pub fn record_v2_observation(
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
) -> Result<V2ObservationResult, StorageError> {
    let mut connection = open_database_read_write(database_path)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let result = record_v2_observation_tx(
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
pub fn record_v2_observation_tx(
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
) -> Result<V2ObservationResult, StorageError> {
    let previous = get_v2_state_conn(conn, state_type, subject)?;
    if previous.as_ref() == Some(state) {
        touch_v2_state_verified_conn(conn, state_type, subject, observed_at)?;
        return Ok(V2ObservationResult {
            changed: false,
            event_id: None,
        });
    }

    if let Some(previous_state) = &previous {
        if comparable(previous_state, ignored_fields) == comparable(state, ignored_fields) {
            refresh_v2_state_conn(conn, state_type, subject, observed_at, state)?;
            return Ok(V2ObservationResult {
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
    let details = json!({
        "changed_fields": changed_fields(previous.as_ref(), state, ignored_fields),
        "state_type": state_type,
    });

    let event_id = record_v2_event_conn(
        conn,
        NewV2Event {
            occurred_at: observed_at,
            recorded_at: observed_at,
            event_type,
            category,
            subject,
            source,
            confidence: "direct",
            before_state: previous.as_ref(),
            after_state: Some(state),
            details: Some(&details),
        },
    )?;
    put_v2_state_conn(conn, state_type, subject, observed_at, state)?;

    Ok(V2ObservationResult {
        changed: true,
        event_id: Some(event_id),
    })
}

pub struct RemoveV2Observation<'a> {
    pub state_type: &'a str,
    pub subject: &'a str,
    pub previous_state: &'a Value,
    pub observed_at: &'a str,
    pub category: &'a str,
    pub event_type: &'a str,
    pub source: &'a str,
}

pub fn remove_v2_observation(
    database_path: &Path,
    removal: RemoveV2Observation<'_>,
) -> Result<i64, StorageError> {
    let mut connection = open_database_read_write(database_path)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let event_id = remove_v2_observation_tx(&tx, removal)?;
    tx.commit()?;
    Ok(event_id)
}

pub fn remove_v2_observation_tx(
    conn: &Connection,
    removal: RemoveV2Observation<'_>,
) -> Result<i64, StorageError> {
    let details = json!({
        "state_type": removal.state_type,
    });
    let event_id = record_v2_event_conn(
        conn,
        NewV2Event {
            occurred_at: removal.observed_at,
            recorded_at: removal.observed_at,
            event_type: removal.event_type,
            category: removal.category,
            subject: removal.subject,
            source: removal.source,
            confidence: "direct",
            before_state: Some(removal.previous_state),
            after_state: None,
            details: Some(&details),
        },
    )?;
    delete_v2_state_conn(conn, removal.state_type, removal.subject)?;
    Ok(event_id)
}

fn comparable(state: &Value, ignored_fields: &[&str]) -> Value {
    let Some(object) = state.as_object() else {
        return state.clone();
    };
    Value::Object(
        object
            .iter()
            .filter(|(key, _)| !ignored_fields.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<Map<_, _>>(),
    )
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
    use crate::v2_storage::{get_v2_state, initialize_v2_extension, v2_current_revision};
    use tempfile::tempdir;

    #[test]
    fn v2_observation_does_not_advance_v1_revision() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        let state = json!({"kernel_release": "7.0.0-31-generic"});
        let result = record_v2_observation(
            &database,
            "core-os",
            "system:os",
            &state,
            "2026-09-20T19:40:00Z",
            "system",
            "core_state_discovered",
            "core_state_changed",
            "statememory-v2-core",
            &[],
        )
        .unwrap();

        assert!(result.changed);
        assert_eq!(current_revision(&database).unwrap(), 0);
        assert_eq!(v2_current_revision(&database).unwrap(), 1);
    }

    #[test]
    fn ignored_dynamic_field_updates_state_without_new_event() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        let first = json!({
            "type": "x86_pkg_temp",
            "temperature_millicelsius": 45000
        });
        record_v2_observation(
            &database,
            "core-thermal",
            "thermal:thermal_zone0",
            &first,
            "2026-09-20T19:40:00Z",
            "system",
            "core_state_discovered",
            "core_state_changed",
            "statememory-v2-core",
            &["temperature_millicelsius"],
        )
        .unwrap();
        let revision = v2_current_revision(&database).unwrap();

        let second = json!({
            "type": "x86_pkg_temp",
            "temperature_millicelsius": 47000
        });
        let result = record_v2_observation(
            &database,
            "core-thermal",
            "thermal:thermal_zone0",
            &second,
            "2026-09-20T19:41:00Z",
            "system",
            "core_state_discovered",
            "core_state_changed",
            "statememory-v2-core",
            &["temperature_millicelsius"],
        )
        .unwrap();

        assert!(!result.changed);
        assert_eq!(v2_current_revision(&database).unwrap(), revision);
        assert_eq!(
            get_v2_state(&database, "core-thermal", "thermal:thermal_zone0")
                .unwrap()
                .unwrap()["temperature_millicelsius"],
            47000
        );
        let records = crate::v2_storage::list_v2_states(&database, "core-thermal").unwrap();
        let record = &records[0];
        assert_eq!(record.observed_at, "2026-09-20T19:41:00Z");
        assert_eq!(
            record.first_observed_at.as_deref(),
            Some("2026-09-20T19:40:00Z")
        );
        assert_eq!(
            record.last_changed_at.as_deref(),
            Some("2026-09-20T19:40:00Z")
        );
        assert_eq!(
            record.last_verified_at.as_deref(),
            Some("2026-09-20T19:41:00Z")
        );

        // An identical observation advances verification, not the change clock.
        let unchanged = record_v2_observation(
            &database,
            "core-thermal",
            "thermal:thermal_zone0",
            &second,
            "2026-09-20T19:42:00Z",
            "system",
            "core_state_discovered",
            "core_state_changed",
            "statememory-v2-core",
            &["temperature_millicelsius"],
        )
        .unwrap();
        assert!(!unchanged.changed);
        assert_eq!(v2_current_revision(&database).unwrap(), revision);
        let records = crate::v2_storage::list_v2_states(&database, "core-thermal").unwrap();
        assert_eq!(
            records[0].last_changed_at.as_deref(),
            Some("2026-09-20T19:40:00Z")
        );
        assert_eq!(
            records[0].last_verified_at.as_deref(),
            Some("2026-09-20T19:42:00Z")
        );

        // A semantic field change still updates the change clock and history.
        let changed = record_v2_observation(
            &database,
            "core-thermal",
            "thermal:thermal_zone0",
            &json!({"type": "acpitz", "temperature_millicelsius": 47000}),
            "2026-09-20T19:43:00Z",
            "system",
            "core_state_discovered",
            "core_state_changed",
            "statememory-v2-core",
            &["temperature_millicelsius"],
        )
        .unwrap();
        assert!(changed.changed);
        assert_eq!(v2_current_revision(&database).unwrap(), revision + 1);
        let records = crate::v2_storage::list_v2_states(&database, "core-thermal").unwrap();
        let record = &records[0];
        assert_eq!(
            record.first_observed_at.as_deref(),
            Some("2026-09-20T19:40:00Z")
        );
        assert_eq!(
            record.last_changed_at.as_deref(),
            Some("2026-09-20T19:43:00Z")
        );
        assert_eq!(
            record.last_verified_at.as_deref(),
            Some("2026-09-20T19:43:00Z")
        );
    }

    #[test]
    fn transactional_observation_rolls_back_atomically() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        let state = json!({"kernel_release": "7.0.0-31-generic"});
        let mut conn = Connection::open(&database).unwrap();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();

        let result = record_v2_observation_tx(
            &tx,
            "core-os",
            "system:os",
            &state,
            "2026-09-20T19:40:00Z",
            "system",
            "core_state_discovered",
            "core_state_changed",
            "statememory-v2-core",
            &[],
        )
        .unwrap();
        assert!(result.changed);
        // Deliberately drop transaction without commit (simulating interruption / fault)
        drop(tx);
        drop(conn);

        // State and events must remain completely absent
        assert!(get_v2_state(&database, "core-os", "system:os")
            .unwrap()
            .is_none());
        assert_eq!(v2_current_revision(&database).unwrap(), 0);
    }

    #[test]
    fn concurrent_writers_preserve_atomicity() {
        use std::sync::Arc;
        use std::thread;

        let root = tempdir().unwrap();
        let database = Arc::new(root.path().join("statememory.db"));
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        let mut handles = Vec::new();
        for i in 0..8 {
            let db = Arc::clone(&database);
            handles.push(thread::spawn(move || {
                let state = json!({"thread_id": i, "status": "active"});
                // Each thread observes its own subject
                let subject = format!("system:thread_{i}");
                let res = record_v2_observation(
                    &db,
                    "core-threads",
                    &subject,
                    &state,
                    "2026-09-20T20:00:00Z",
                    "system",
                    "thread_discovered",
                    "thread_changed",
                    "statememory-test",
                    &[],
                );
                assert!(res.is_ok());
            }));
        }

        for h in handles {
            h.join().unwrap();
        }

        for i in 0..8 {
            let subject = format!("system:thread_{i}");
            let st = get_v2_state(&database, "core-threads", &subject).unwrap();
            assert!(st.is_some());
            assert_eq!(st.unwrap()["thread_id"], i);
        }
        assert_eq!(v2_current_revision(&database).unwrap(), 8);
    }

    #[test]
    fn state_timestamps_track_first_observed_last_changed_and_last_verified() {
        use crate::v2_storage::list_v2_states;

        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        // 1. First discovery at T1
        let state1 = json!({"status": "running", "workers": 4});
        let res1 = record_v2_observation(
            &database,
            "core-engine",
            "service:main",
            &state1,
            "2026-11-26T01:00:00Z",
            "system",
            "engine_discovered",
            "engine_changed",
            "test",
            &[],
        )
        .unwrap();
        assert!(res1.changed);

        let records = list_v2_states(&database, "core-engine").unwrap();
        assert_eq!(records.len(), 1);
        let rec = &records[0];
        assert_eq!(
            rec.first_observed_at.as_deref(),
            Some("2026-11-26T01:00:00Z")
        );
        assert_eq!(rec.last_changed_at.as_deref(), Some("2026-11-26T01:00:00Z"));
        assert_eq!(
            rec.last_verified_at.as_deref(),
            Some("2026-11-26T01:00:00Z")
        );

        // 2. Verification with identical state at T2: no change, but updates last_verified_at!
        let res2 = record_v2_observation(
            &database,
            "core-engine",
            "service:main",
            &state1,
            "2026-11-26T02:00:00Z",
            "system",
            "engine_discovered",
            "engine_changed",
            "test",
            &[],
        )
        .unwrap();
        assert!(!res2.changed);

        let records = list_v2_states(&database, "core-engine").unwrap();
        let rec = &records[0];
        assert_eq!(
            rec.first_observed_at.as_deref(),
            Some("2026-11-26T01:00:00Z")
        );
        assert_eq!(rec.last_changed_at.as_deref(), Some("2026-11-26T01:00:00Z"));
        assert_eq!(
            rec.last_verified_at.as_deref(),
            Some("2026-11-26T02:00:00Z")
        );

        // 3. Meaningful change at T3: updates last_changed_at and last_verified_at, preserves first_observed_at
        let state2 = json!({"status": "running", "workers": 8});
        let res3 = record_v2_observation(
            &database,
            "core-engine",
            "service:main",
            &state2,
            "2026-11-26T03:00:00Z",
            "system",
            "engine_discovered",
            "engine_changed",
            "test",
            &[],
        )
        .unwrap();
        assert!(res3.changed);

        let records = list_v2_states(&database, "core-engine").unwrap();
        let rec = &records[0];
        assert_eq!(
            rec.first_observed_at.as_deref(),
            Some("2026-11-26T01:00:00Z")
        );
        assert_eq!(rec.last_changed_at.as_deref(), Some("2026-11-26T03:00:00Z"));
        assert_eq!(
            rec.last_verified_at.as_deref(),
            Some("2026-11-26T03:00:00Z")
        );
    }
}
