use crate::storage::{
    make_event_key, open_database_read_only, open_database_read_write, StorageError,
};
use crate::v2_protocol::{
    validate_v2_label_text, validate_v2_structural_object, validate_v2_subject_text,
    validate_v2_timestamp_text,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const V2_EXTENSION_SCHEMA_VERSION: i64 = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct V2StateRecord {
    pub state_type: String,
    pub subject: String,
    pub observed_at: String,
    pub state: Value,
    pub first_observed_at: Option<String>,
    pub last_changed_at: Option<String>,
    pub last_verified_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V2CoverageRecord {
    pub collector_id: String,
    pub coverage_status: String,
    pub observed_at: String,
    pub reason_code: Option<String>,
    pub last_success_at: Option<String>,
    pub last_attempt_at: Option<String>,
}

pub struct NewV2Event<'a> {
    pub occurred_at: &'a str,
    pub recorded_at: &'a str,
    pub event_type: &'a str,
    pub category: &'a str,
    pub subject: &'a str,
    pub source: &'a str,
    pub confidence: &'a str,
    pub before_state: Option<&'a Value>,
    pub after_state: Option<&'a Value>,
    pub details: Option<&'a Value>,
}

pub fn initialize_v2_extension(database_path: &Path) -> Result<(), StorageError> {
    let connection = open_database_read_write(database_path)?;
    connection.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS v2_schema_version (
            version INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS v2_events (
            id INTEGER PRIMARY KEY,
            occurred_at TEXT NOT NULL,
            recorded_at TEXT NOT NULL,
            event_type TEXT NOT NULL,
            category TEXT NOT NULL,
            subject TEXT NOT NULL,
            source TEXT NOT NULL,
            confidence TEXT NOT NULL,
            before_state TEXT,
            after_state TEXT,
            details TEXT,
            event_key TEXT NOT NULL UNIQUE
        );

        CREATE TABLE IF NOT EXISTS v2_states (
            state_type TEXT NOT NULL,
            subject TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            state_json TEXT NOT NULL,
            state_hash TEXT NOT NULL,
            first_observed_at TEXT,
            last_changed_at TEXT,
            last_verified_at TEXT,
            PRIMARY KEY (state_type, subject)
        );

        CREATE TABLE IF NOT EXISTS v2_collector_coverage (
            collector_id TEXT PRIMARY KEY,
            coverage_status TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            reason_code TEXT,
            last_success_at TEXT,
            last_attempt_at TEXT
        );

        CREATE TABLE IF NOT EXISTS v2_checkpoints (
            id INTEGER PRIMARY KEY,
            checkpoint_id TEXT NOT NULL UNIQUE,
            checkpoint_type TEXT NOT NULL,
            subject TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            status TEXT NOT NULL,
            success_source TEXT NOT NULL,
            v1_revision INTEGER NOT NULL,
            v2_revision INTEGER NOT NULL,
            evidence_json TEXT NOT NULL,
            evidence_hash TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_v2_checkpoints_subject_time
        ON v2_checkpoints(checkpoint_type, subject, observed_at DESC, id DESC);
        ",
    )?;

    let version: Option<i64> = connection
        .query_row("SELECT version FROM v2_schema_version LIMIT 1", [], |row| {
            row.get(0)
        })
        .optional()?;

    match version {
        None => {
            connection.execute(
                "INSERT INTO v2_schema_version (version) VALUES (?)",
                params![V2_EXTENSION_SCHEMA_VERSION],
            )?;
        }
        Some(current) if current > V2_EXTENSION_SCHEMA_VERSION => {
            return Err(StorageError::Invalid(
                "V2 extension schema is newer than supported",
            ));
        }
        Some(current) if current < V2_EXTENSION_SCHEMA_VERSION => {
            if current < 3 {
                let _ = connection.execute(
                    "ALTER TABLE v2_collector_coverage ADD COLUMN last_success_at TEXT",
                    [],
                );
                let _ = connection.execute(
                    "ALTER TABLE v2_collector_coverage ADD COLUMN last_attempt_at TEXT",
                    [],
                );
                let _ = connection.execute(
                    "UPDATE v2_collector_coverage SET
                        last_attempt_at = observed_at,
                        last_success_at = CASE WHEN coverage_status = 'healthy' THEN observed_at ELSE NULL END
                     WHERE last_attempt_at IS NULL",
                    [],
                );
                let _ = connection.execute(
                    "ALTER TABLE v2_states ADD COLUMN first_observed_at TEXT",
                    [],
                );
                let _ =
                    connection.execute("ALTER TABLE v2_states ADD COLUMN last_changed_at TEXT", []);
                let _ = connection
                    .execute("ALTER TABLE v2_states ADD COLUMN last_verified_at TEXT", []);
                let _ = connection.execute(
                    "UPDATE v2_states SET
                        first_observed_at = observed_at,
                        last_changed_at = observed_at,
                        last_verified_at = observed_at
                     WHERE first_observed_at IS NULL",
                    [],
                );
            }
            connection.execute(
                "UPDATE v2_schema_version SET version = ?",
                params![V2_EXTENSION_SCHEMA_VERSION],
            )?;
        }
        Some(_) => {}
    }

    Ok(())
}

pub fn v2_current_revision(database_path: &Path) -> Result<i64, StorageError> {
    let connection = open_database_read_only(database_path)?;
    connection
        .query_row("SELECT COALESCE(MAX(id), 0) FROM v2_events", [], |row| {
            row.get(0)
        })
        .map_err(StorageError::from)
}

pub fn get_v2_state(
    database_path: &Path,
    state_type: &str,
    subject: &str,
) -> Result<Option<Value>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    get_v2_state_conn(&connection, state_type, subject)
}

pub fn get_v2_state_conn(
    connection: &Connection,
    state_type: &str,
    subject: &str,
) -> Result<Option<Value>, StorageError> {
    let text: Option<String> = connection
        .query_row(
            "
            SELECT state_json
            FROM v2_states
            WHERE state_type = ? AND subject = ?
            ",
            params![state_type, subject],
            |row| row.get(0),
        )
        .optional()?;

    text.map(|value| serde_json::from_str(&value))
        .transpose()
        .map_err(StorageError::from)
}

pub fn put_v2_state(
    database_path: &Path,
    state_type: &str,
    subject: &str,
    observed_at: &str,
    state: &Value,
) -> Result<(), StorageError> {
    let connection = open_database_read_write(database_path)?;
    put_v2_state_conn(&connection, state_type, subject, observed_at, state)
}

pub fn put_v2_state_conn(
    connection: &Connection,
    state_type: &str,
    subject: &str,
    observed_at: &str,
    state: &Value,
) -> Result<(), StorageError> {
    validate_v2_label_text(state_type)
        .map_err(|_| StorageError::Invalid("invalid V2 state type"))?;
    validate_v2_subject_text(subject)
        .map_err(|_| StorageError::Invalid("invalid V2 state subject"))?;
    validate_v2_timestamp_text(observed_at)
        .map_err(|_| StorageError::Invalid("invalid V2 observed_at"))?;
    validate_v2_structural_object(state)
        .map_err(|_| StorageError::Invalid("V2 state violates privacy protocol"))?;

    let state_json = serde_json::to_string(state)?;
    let state_hash = sha256_hex(state_json.as_bytes());
    connection.execute(
        "
        INSERT INTO v2_states (
            state_type, subject, observed_at, state_json, state_hash,
            first_observed_at, last_changed_at, last_verified_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(state_type, subject) DO UPDATE SET
            observed_at = excluded.observed_at,
            state_json = excluded.state_json,
            state_hash = excluded.state_hash,
            last_changed_at = excluded.last_changed_at,
            last_verified_at = excluded.last_verified_at
        ",
        params![
            state_type,
            subject,
            observed_at,
            state_json,
            state_hash,
            observed_at,
            observed_at,
            observed_at,
        ],
    )?;
    Ok(())
}

pub fn touch_v2_state_verified_conn(
    connection: &Connection,
    state_type: &str,
    subject: &str,
    verified_at: &str,
) -> Result<(), StorageError> {
    connection.execute(
        "UPDATE v2_states SET last_verified_at = ? WHERE state_type = ? AND subject = ?",
        params![verified_at, state_type, subject],
    )?;
    Ok(())
}

pub fn delete_v2_state(
    database_path: &Path,
    state_type: &str,
    subject: &str,
) -> Result<(), StorageError> {
    let connection = open_database_read_write(database_path)?;
    delete_v2_state_conn(&connection, state_type, subject)
}

pub fn delete_v2_state_conn(
    connection: &Connection,
    state_type: &str,
    subject: &str,
) -> Result<(), StorageError> {
    connection.execute(
        "DELETE FROM v2_states WHERE state_type = ? AND subject = ?",
        params![state_type, subject],
    )?;
    Ok(())
}

pub fn list_v2_states(
    database_path: &Path,
    state_type: &str,
) -> Result<Vec<V2StateRecord>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT state_type, subject, observed_at, state_json,
               first_observed_at, last_changed_at, last_verified_at
        FROM v2_states
        WHERE state_type = ?
        ORDER BY subject ASC
        ",
    )?;
    let rows = statement.query_map(params![state_type], |row| {
        let observed_at: String = row.get(2)?;
        let first_observed_at: Option<String> = row.get(4).unwrap_or(None);
        let last_changed_at: Option<String> = row.get(5).unwrap_or(None);
        let last_verified_at: Option<String> = row.get(6).unwrap_or(None);
        let state_json: String = row.get(3)?;
        let state: Value = serde_json::from_str(&state_json).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
        })?;
        Ok(V2StateRecord {
            state_type: row.get(0)?,
            subject: row.get(1)?,
            observed_at: observed_at.clone(),
            state,
            first_observed_at: first_observed_at.or_else(|| Some(observed_at.clone())),
            last_changed_at: last_changed_at.or_else(|| Some(observed_at.clone())),
            last_verified_at: last_verified_at.or(Some(observed_at)),
        })
    })?;

    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

pub fn list_all_v2_states(database_path: &Path) -> Result<Vec<V2StateRecord>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT state_type, subject, observed_at, state_json,
               first_observed_at, last_changed_at, last_verified_at
        FROM v2_states
        ORDER BY state_type ASC, subject ASC
        ",
    )?;
    let rows = statement.query_map([], |row| {
        let observed_at: String = row.get(2)?;
        let first_observed_at: Option<String> = row.get(4).unwrap_or(None);
        let last_changed_at: Option<String> = row.get(5).unwrap_or(None);
        let last_verified_at: Option<String> = row.get(6).unwrap_or(None);
        let state_json: String = row.get(3)?;
        let state: Value = serde_json::from_str(&state_json).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
        })?;
        Ok(V2StateRecord {
            state_type: row.get(0)?,
            subject: row.get(1)?,
            observed_at: observed_at.clone(),
            state,
            first_observed_at: first_observed_at.or_else(|| Some(observed_at.clone())),
            last_changed_at: last_changed_at.or_else(|| Some(observed_at.clone())),
            last_verified_at: last_verified_at.or(Some(observed_at)),
        })
    })?;

    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

pub fn list_v2_coverage(database_path: &Path) -> Result<Vec<V2CoverageRecord>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT collector_id, coverage_status, observed_at, reason_code,
               last_success_at, last_attempt_at
        FROM v2_collector_coverage
        ORDER BY collector_id ASC
        ",
    )?;
    let rows = statement.query_map([], |row| {
        let observed_at: String = row.get(2)?;
        let last_attempt_at: Option<String> = row.get(5).unwrap_or(None);
        Ok(V2CoverageRecord {
            collector_id: row.get(0)?,
            coverage_status: row.get(1)?,
            observed_at: observed_at.clone(),
            reason_code: row.get(3)?,
            last_success_at: row.get(4)?,
            last_attempt_at: last_attempt_at.or(Some(observed_at)),
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

pub fn record_v2_event(database_path: &Path, event: NewV2Event<'_>) -> Result<i64, StorageError> {
    let connection = open_database_read_write(database_path)?;
    record_v2_event_conn(&connection, event)
}

pub fn record_v2_event_conn(
    connection: &Connection,
    event: NewV2Event<'_>,
) -> Result<i64, StorageError> {
    validate_v2_timestamp_text(event.occurred_at)
        .map_err(|_| StorageError::Invalid("invalid V2 event occurred_at"))?;
    validate_v2_timestamp_text(event.recorded_at)
        .map_err(|_| StorageError::Invalid("invalid V2 event recorded_at"))?;
    for value in [
        event.event_type,
        event.category,
        event.source,
        event.confidence,
    ] {
        validate_v2_label_text(value)
            .map_err(|_| StorageError::Invalid("invalid V2 event label"))?;
    }
    validate_v2_subject_text(event.subject)
        .map_err(|_| StorageError::Invalid("invalid V2 event subject"))?;
    for state in [event.before_state, event.after_state]
        .into_iter()
        .flatten()
    {
        validate_v2_structural_object(state)
            .map_err(|_| StorageError::Invalid("V2 event state violates privacy protocol"))?;
    }
    if let Some(details) = event.details {
        validate_v2_structural_object(details)
            .map_err(|_| StorageError::Invalid("V2 event details violate privacy protocol"))?;
    }

    let event_key = make_event_key(
        event.occurred_at,
        event.event_type,
        event.subject,
        event.source,
        event.before_state,
        event.after_state,
    )?;
    let row: Option<i64> = connection
        .query_row(
            "
            INSERT INTO v2_events (
                occurred_at, recorded_at, event_type, category, subject,
                source, confidence, before_state, after_state, details, event_key
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(event_key) DO NOTHING
            RETURNING id
            ",
            params![
                event.occurred_at,
                event.recorded_at,
                event.event_type,
                event.category,
                event.subject,
                event.source,
                event.confidence,
                encode_optional(event.before_state)?,
                encode_optional(event.after_state)?,
                encode_optional(event.details)?,
                event_key,
            ],
            |row| row.get(0),
        )
        .optional()?;

    if let Some(id) = row {
        return Ok(id);
    }

    connection
        .query_row(
            "SELECT id FROM v2_events WHERE event_key = ?",
            params![event_key],
            |row| row.get(0),
        )
        .map_err(StorageError::from)
}

pub fn put_v2_coverage(
    database_path: &Path,
    collector_id: &str,
    coverage_status: &str,
    observed_at: &str,
    reason_code: Option<&str>,
) -> Result<(), StorageError> {
    validate_v2_label_text(collector_id)
        .map_err(|_| StorageError::Invalid("invalid V2 collector id"))?;
    validate_v2_timestamp_text(observed_at)
        .map_err(|_| StorageError::Invalid("invalid V2 coverage observed_at"))?;
    if let Some(reason) = reason_code {
        if reason.is_empty() || reason.len() > 128 || reason.chars().any(char::is_control) {
            return Err(StorageError::Invalid("invalid V2 coverage reason"));
        }
    }
    if !matches!(coverage_status, "healthy" | "degraded" | "unavailable") {
        return Err(StorageError::Invalid("invalid V2 coverage status"));
    }

    let connection = open_database_read_write(database_path)?;
    put_v2_coverage_conn(
        &connection,
        collector_id,
        coverage_status,
        observed_at,
        reason_code,
    )
}

pub fn put_v2_coverage_conn(
    connection: &Connection,
    collector_id: &str,
    coverage_status: &str,
    observed_at: &str,
    reason_code: Option<&str>,
) -> Result<(), StorageError> {
    validate_v2_label_text(collector_id)
        .map_err(|_| StorageError::Invalid("invalid V2 collector id"))?;
    validate_v2_timestamp_text(observed_at)
        .map_err(|_| StorageError::Invalid("invalid V2 coverage observed_at"))?;
    if let Some(reason) = reason_code {
        if reason.is_empty() || reason.len() > 128 || reason.chars().any(char::is_control) {
            return Err(StorageError::Invalid("invalid V2 coverage reason"));
        }
    }
    if !matches!(coverage_status, "healthy" | "degraded" | "unavailable") {
        return Err(StorageError::Invalid("invalid V2 coverage status"));
    }

    connection.execute(
        "
        INSERT INTO v2_collector_coverage (
            collector_id, coverage_status, observed_at, reason_code, last_success_at, last_attempt_at
        ) VALUES (?, ?, ?, ?, CASE WHEN ? = 'healthy' THEN ? ELSE NULL END, ?)
        ON CONFLICT(collector_id) DO UPDATE SET
            coverage_status = excluded.coverage_status,
            observed_at = excluded.observed_at,
            reason_code = excluded.reason_code,
            last_attempt_at = excluded.last_attempt_at,
            last_success_at = CASE
                WHEN excluded.coverage_status = 'healthy' THEN excluded.observed_at
                ELSE v2_collector_coverage.last_success_at
            END
        ",
        params![
            collector_id,
            coverage_status,
            observed_at,
            reason_code,
            coverage_status,
            observed_at,
            observed_at,
        ],
    )?;
    Ok(())
}

fn encode_optional(value: Option<&Value>) -> Result<Option<String>, StorageError> {
    value
        .map(serde_json::to_string)
        .transpose()
        .map_err(StorageError::from)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{
        current_revision, initialize_database, list_observed_states, SCHEMA_VERSION,
    };
    use rusqlite::Connection;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn extension_schema1_upgrades_to_schema2_without_losing_core_state() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_v2_state(
            &database,
            "core-os",
            "system:os",
            "2026-09-20T20:00:00Z",
            &json!({"kernel_release": "7.0.0-31-generic"}),
        )
        .unwrap();

        let connection = Connection::open(&database).unwrap();
        connection
            .execute("UPDATE v2_schema_version SET version = 1", [])
            .unwrap();
        drop(connection);

        initialize_v2_extension(&database).unwrap();

        let connection = Connection::open(&database).unwrap();
        let version: i64 = connection
            .query_row("SELECT version FROM v2_schema_version", [], |row| {
                row.get(0)
            })
            .unwrap();
        let checkpoint_table: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_checkpoints')",
                [],
                |row| row.get(0),
            )
            .unwrap();

        assert_eq!(version, V2_EXTENSION_SCHEMA_VERSION);
        assert!(checkpoint_table);
        assert!(get_v2_state(&database, "core-os", "system:os")
            .unwrap()
            .is_some());
    }

    #[test]
    fn storage_rejects_secret_prone_state_before_persistence() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        assert!(put_v2_state(
            &database,
            "core-hardware",
            "system:hardware",
            "2026-09-20T19:30:00Z",
            &json!({"serial_number": "must-not-store"}),
        )
        .is_err());
        assert!(get_v2_state(&database, "core-hardware", "system:hardware")
            .unwrap()
            .is_none());
    }

    #[test]
    fn extension_tables_do_not_change_v1_schema_version() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        let connection = Connection::open(&database).unwrap();
        let v1_version: i64 = connection
            .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
            .unwrap();
        let v2_version: i64 = connection
            .query_row("SELECT version FROM v2_schema_version", [], |row| {
                row.get(0)
            })
            .unwrap();

        assert_eq!(v1_version, SCHEMA_VERSION);
        assert_eq!(v2_version, V2_EXTENSION_SCHEMA_VERSION);
    }

    #[test]
    fn v2_events_have_independent_revision_counter() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        let state = json!({"kernel_release": "7.0.0-31-generic"});
        let id = record_v2_event(
            &database,
            NewV2Event {
                occurred_at: "2026-09-20T19:30:00Z",
                recorded_at: "2026-09-20T19:30:00Z",
                event_type: "core_state_discovered",
                category: "system",
                subject: "system:os",
                source: "statememory-v2-core",
                confidence: "direct",
                before_state: None,
                after_state: Some(&state),
                details: None,
            },
        )
        .unwrap();

        assert_eq!(id, 1);
        assert_eq!(v2_current_revision(&database).unwrap(), 1);
        assert_eq!(current_revision(&database).unwrap(), 0);
    }

    #[test]
    fn v2_states_do_not_appear_in_v1_observed_state_namespace() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_v2_state(
            &database,
            "core",
            "system:hardware",
            "2026-09-20T19:30:00Z",
            &json!({"cpu_model": "Example CPU"}),
        )
        .unwrap();

        assert_eq!(list_v2_states(&database, "core").unwrap().len(), 1);
        assert!(list_observed_states(&database, "core").unwrap().is_empty());
        assert_eq!(current_revision(&database).unwrap(), 0);
    }

    #[test]
    fn coverage_preserves_last_success_at_on_degraded_scans() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        // 1. Initial healthy scan
        put_v2_coverage(
            &database,
            "core-os",
            "healthy",
            "2026-11-26T01:00:00Z",
            None,
        )
        .unwrap();

        let records = list_v2_coverage(&database).unwrap();
        let os = records
            .iter()
            .find(|r| r.collector_id == "core-os")
            .unwrap();
        assert_eq!(os.coverage_status, "healthy");
        assert_eq!(os.last_success_at.as_deref(), Some("2026-11-26T01:00:00Z"));
        assert_eq!(os.last_attempt_at.as_deref(), Some("2026-11-26T01:00:00Z"));
        assert_eq!(os.reason_code, None);

        // 2. Subsequent degraded scan: records attempt and reason, but PRESERVES last_success_at
        put_v2_coverage(
            &database,
            "core-os",
            "degraded",
            "2026-11-26T02:00:00Z",
            Some("timeout"),
        )
        .unwrap();

        let records = list_v2_coverage(&database).unwrap();
        let os = records
            .iter()
            .find(|r| r.collector_id == "core-os")
            .unwrap();
        assert_eq!(os.coverage_status, "degraded");
        assert_eq!(os.last_success_at.as_deref(), Some("2026-11-26T01:00:00Z"));
        assert_eq!(os.last_attempt_at.as_deref(), Some("2026-11-26T02:00:00Z"));
        assert_eq!(os.reason_code.as_deref(), Some("timeout"));

        // 3. Recovery to healthy updates last_success_at
        put_v2_coverage(
            &database,
            "core-os",
            "healthy",
            "2026-11-26T03:00:00Z",
            None,
        )
        .unwrap();

        let records = list_v2_coverage(&database).unwrap();
        let os = records
            .iter()
            .find(|r| r.collector_id == "core-os")
            .unwrap();
        assert_eq!(os.coverage_status, "healthy");
        assert_eq!(os.last_success_at.as_deref(), Some("2026-11-26T03:00:00Z"));
        assert_eq!(os.last_attempt_at.as_deref(), Some("2026-11-26T03:00:00Z"));
        assert_eq!(os.reason_code, None);
    }
}
