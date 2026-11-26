use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

pub const SCHEMA_VERSION: i64 = 3;
pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub struct ObservedStateRecord {
    pub state_type: String,
    pub subject: String,
    pub observed_at: String,
    pub state: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalEventPersistResult {
    pub event_id: i64,
    pub inserted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventRecord {
    pub id: i64,
    pub occurred_at: String,
    pub recorded_at: String,
    pub event_type: String,
    pub category: String,
    pub subject: String,
    pub source: String,
    pub observation_type: String,
    pub confidence: String,
    pub before_state: Option<Value>,
    pub after_state: Option<Value>,
    pub details: Option<Value>,
    pub source_event_id: Option<String>,
}

#[derive(Debug)]
pub enum StorageError {
    Io(std::io::Error),
    Sql(rusqlite::Error),
    Json(serde_json::Error),
    Security(&'static str),
    Invalid(&'static str),
    NotFound(i64),
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Sql(error) => write!(formatter, "{error}"),
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Security(message) | Self::Invalid(message) => formatter.write_str(message),
            Self::NotFound(id) => write!(formatter, "StateMemory event {id} does not exist"),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<std::io::Error> for StorageError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<rusqlite::Error> for StorageError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sql(value)
    }
}

impl From<serde_json::Error> for StorageError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

pub type StorageResult<T> = Result<T, StorageError>;

pub fn open_database_read_only(database_path: &Path) -> StorageResult<Connection> {
    let connection = Connection::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;
    connection.pragma_update(None, "query_only", "ON")?;
    Ok(connection)
}

pub fn open_database_read_write(database_path: &Path) -> StorageResult<Connection> {
    let connection = Connection::open(database_path)?;
    connection.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;
    Ok(connection)
}

pub struct NewEvent<'a> {
    pub occurred_at: &'a str,
    pub recorded_at: &'a str,
    pub event_type: &'a str,
    pub category: &'a str,
    pub subject: &'a str,
    pub source: &'a str,
    pub observation_type: &'a str,
    pub confidence: &'a str,
    pub before_state: Option<&'a Value>,
    pub after_state: Option<&'a Value>,
    pub details: Option<&'a Value>,
    pub event_key: Option<&'a str>,
}

pub struct NewExternalEvent<'a> {
    pub occurred_at: &'a str,
    pub recorded_at: &'a str,
    pub event_type: &'a str,
    pub category: &'a str,
    pub subject: &'a str,
    pub source: &'a str,
    pub observation_type: &'a str,
    pub confidence: &'a str,
    pub source_event_id: &'a str,
    pub before_state: Option<&'a Value>,
    pub after_state: Option<&'a Value>,
    pub details: Option<&'a Value>,
}

pub fn initialize_database(database_path: &Path) -> StorageResult<()> {
    let parent = database_path.parent().ok_or(StorageError::Invalid(
        "StateMemory database path has no parent",
    ))?;

    if is_symlink(parent)? {
        return Err(StorageError::Security(
            "StateMemory database directory must not be a symlink",
        ));
    }

    fs::create_dir_all(parent)?;
    if is_symlink(parent)? {
        return Err(StorageError::Security(
            "StateMemory database directory must not be a symlink",
        ));
    }

    ensure_owned_by_current_user(
        parent,
        "StateMemory database directory is not owned by the current user",
    )?;
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;

    if is_symlink(database_path)? {
        return Err(StorageError::Security(
            "StateMemory database path must not be a symlink",
        ));
    }

    if database_path.exists() {
        ensure_owned_by_current_user(
            database_path,
            "StateMemory database is not owned by the current user",
        )?;
        fs::set_permissions(database_path, fs::Permissions::from_mode(0o600))?;
    } else {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(database_path)?;
    }

    let connection = open_database_read_write(database_path)?;
    connection.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS schema_version (
            version INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS events (
            id INTEGER PRIMARY KEY,
            occurred_at TEXT NOT NULL,
            recorded_at TEXT NOT NULL,
            event_type TEXT NOT NULL,
            category TEXT NOT NULL,
            subject TEXT NOT NULL,
            source TEXT NOT NULL,
            observation_type TEXT NOT NULL,
            confidence TEXT NOT NULL,
            before_state TEXT,
            after_state TEXT,
            details TEXT,
            event_key TEXT NOT NULL UNIQUE,
            source_event_id TEXT
        );

        CREATE TABLE IF NOT EXISTS software_instances (
            id INTEGER PRIMARY KEY
        );

        CREATE TABLE IF NOT EXISTS projects (
            id INTEGER PRIMARY KEY
        );

        CREATE TABLE IF NOT EXISTS snapshots (
            id INTEGER PRIMARY KEY
        );

        CREATE TABLE IF NOT EXISTS observed_states (
            state_type TEXT NOT NULL,
            subject TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            state_json TEXT NOT NULL,
            state_hash TEXT NOT NULL,
            PRIMARY KEY (state_type, subject)
        );

        CREATE TABLE IF NOT EXISTS collector_coverage (
            collector_id TEXT PRIMARY KEY,
            delivery_mode TEXT NOT NULL,
            coverage_status TEXT NOT NULL,
            last_success_at TEXT,
            reason_code TEXT
        );
        ",
    )?;

    let existing_version: Option<i64> = connection
        .query_row("SELECT version FROM schema_version LIMIT 1", [], |row| {
            row.get(0)
        })
        .optional()?;

    match existing_version {
        None => {
            connection.execute(
                "INSERT INTO schema_version (version) VALUES (?)",
                params![SCHEMA_VERSION],
            )?;
        }
        Some(current_version) if current_version > SCHEMA_VERSION => {
            return Err(StorageError::Invalid(
                "database schema is newer than supported StateMemory V2 schema",
            ));
        }
        Some(current_version) => {
            if current_version < 3 {
                let has_source_event_id = {
                    let mut statement = connection.prepare("PRAGMA table_info(events)")?;
                    let columns = statement
                        .query_map([], |row| row.get::<_, String>(1))?
                        .collect::<Result<Vec<_>, _>>()?;
                    columns.iter().any(|column| column == "source_event_id")
                };
                if !has_source_event_id {
                    connection.execute("ALTER TABLE events ADD COLUMN source_event_id TEXT", [])?;
                }
            }
            if current_version < SCHEMA_VERSION {
                connection.execute(
                    "UPDATE schema_version SET version = ?",
                    params![SCHEMA_VERSION],
                )?;
            }
        }
    }

    connection.execute_batch(
        "
        CREATE UNIQUE INDEX IF NOT EXISTS events_source_event_id_unique
        ON events(source, source_event_id)
        WHERE source_event_id IS NOT NULL;
        ",
    )?;

    Ok(())
}

pub fn record_event(database_path: &Path, event: NewEvent<'_>) -> StorageResult<i64> {
    let connection = open_database_read_write(database_path)?;
    record_event_conn(&connection, event)
}

pub fn record_event_conn(connection: &Connection, event: NewEvent<'_>) -> StorageResult<i64> {
    let resolved_key = match event.event_key {
        Some(key) => key.to_owned(),
        None => make_event_key(
            event.occurred_at,
            event.event_type,
            event.subject,
            event.source,
            event.before_state,
            event.after_state,
        )?,
    };

    let row: Option<i64> = connection
        .query_row(
            "
            INSERT INTO events (
                occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state,
                after_state, details, event_key
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
                event.observation_type,
                event.confidence,
                encode_optional(event.before_state)?,
                encode_optional(event.after_state)?,
                encode_optional(event.details)?,
                resolved_key,
            ],
            |row| row.get(0),
        )
        .optional()?;

    if let Some(id) = row {
        return Ok(id);
    }

    connection
        .query_row(
            "SELECT id FROM events WHERE event_key = ?",
            params![resolved_key],
            |row| row.get(0),
        )
        .map_err(StorageError::from)
}

pub fn record_external_event(
    database_path: &Path,
    event: NewExternalEvent<'_>,
) -> StorageResult<ExternalEventPersistResult> {
    if event.source_event_id.is_empty() {
        return Err(StorageError::Invalid("source_event_id must not be empty"));
    }

    let event_key = make_external_event_key(event.source, event.source_event_id)?;
    let connection = open_database_read_write(database_path)?;
    let row: Option<i64> = connection
        .query_row(
            "
            INSERT INTO events (
                occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state,
                after_state, details, event_key, source_event_id
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT DO NOTHING
            RETURNING id
            ",
            params![
                event.occurred_at,
                event.recorded_at,
                event.event_type,
                event.category,
                event.subject,
                event.source,
                event.observation_type,
                event.confidence,
                encode_optional(event.before_state)?,
                encode_optional(event.after_state)?,
                encode_optional(event.details)?,
                event_key,
                event.source_event_id,
            ],
            |row| row.get(0),
        )
        .optional()?;

    if let Some(id) = row {
        return Ok(ExternalEventPersistResult {
            event_id: id,
            inserted: true,
        });
    }

    let id = connection.query_row(
        "SELECT id FROM events WHERE source = ? AND source_event_id = ?",
        params![event.source, event.source_event_id],
        |row| row.get(0),
    )?;
    Ok(ExternalEventPersistResult {
        event_id: id,
        inserted: false,
    })
}

pub fn event_id_for_key(database_path: &Path, event_key: &str) -> StorageResult<Option<i64>> {
    let connection = open_database_read_only(database_path)?;
    connection
        .query_row(
            "SELECT id FROM events WHERE event_key = ?",
            params![event_key],
            |row| row.get(0),
        )
        .optional()
        .map_err(StorageError::from)
}

pub fn current_revision(database_path: &Path) -> StorageResult<i64> {
    let connection = open_database_read_only(database_path)?;
    connection
        .query_row("SELECT COALESCE(MAX(id), 0) FROM events", [], |row| {
            row.get(0)
        })
        .map_err(StorageError::from)
}

pub fn get_event_by_id(database_path: &Path, event_id: i64) -> StorageResult<EventRecord> {
    let connection = open_database_read_only(database_path)?;
    connection
        .query_row(
            "
            SELECT id, occurred_at, recorded_at, event_type, category, subject,
                   source, observation_type, confidence, before_state, after_state,
                   details, source_event_id
            FROM events
            WHERE id = ?
            ",
            params![event_id],
            event_record_from_row,
        )
        .optional()?
        .ok_or(StorageError::NotFound(event_id))
}

pub fn get_event_by_source_event_id(
    database_path: &Path,
    source: &str,
    source_event_id: &str,
) -> StorageResult<Option<EventRecord>> {
    let connection = open_database_read_only(database_path)?;
    connection
        .query_row(
            "
            SELECT id, occurred_at, recorded_at, event_type, category, subject,
                   source, observation_type, confidence, before_state, after_state,
                   details, source_event_id
            FROM events
            WHERE source = ? AND source_event_id = ?
            ",
            params![source, source_event_id],
            event_record_from_row,
        )
        .optional()
        .map_err(StorageError::from)
}

pub fn get_observed_state(
    database_path: &Path,
    state_type: &str,
    subject: &str,
) -> StorageResult<Option<Value>> {
    let connection = open_database_read_only(database_path)?;
    get_observed_state_conn(&connection, state_type, subject)
}

pub fn get_observed_state_conn(
    connection: &Connection,
    state_type: &str,
    subject: &str,
) -> StorageResult<Option<Value>> {
    let state_json: Option<String> = connection
        .query_row(
            "
            SELECT state_json
            FROM observed_states
            WHERE state_type = ? AND subject = ?
            ",
            params![state_type, subject],
            |row| row.get(0),
        )
        .optional()?;

    state_json
        .map(|text| serde_json::from_str(&text))
        .transpose()
        .map_err(StorageError::from)
}

pub fn list_observed_states(
    database_path: &Path,
    state_type: &str,
) -> StorageResult<Vec<(String, Value)>> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT subject, state_json
        FROM observed_states
        WHERE state_type = ?
        ORDER BY subject ASC
        ",
    )?;
    let rows = statement.query_map(params![state_type], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;

    let mut result = Vec::new();
    for row in rows {
        let (subject, state_json) = row?;
        result.push((subject, serde_json::from_str(&state_json)?));
    }
    Ok(result)
}

pub fn put_observed_state(
    database_path: &Path,
    state_type: &str,
    subject: &str,
    observed_at: &str,
    state: &Value,
) -> StorageResult<()> {
    let connection = open_database_read_write(database_path)?;
    put_observed_state_conn(&connection, state_type, subject, observed_at, state)
}

pub fn put_observed_state_conn(
    connection: &Connection,
    state_type: &str,
    subject: &str,
    observed_at: &str,
    state: &Value,
) -> StorageResult<()> {
    if !state.is_object() {
        return Err(StorageError::Invalid("observed state cannot be null"));
    }
    let state_json = serde_json::to_string(state)?;
    let state_hash = hex_sha256(state_json.as_bytes());
    connection.execute(
        "
        INSERT INTO observed_states (
            state_type, subject, observed_at, state_json, state_hash
        ) VALUES (?, ?, ?, ?, ?)
        ON CONFLICT(state_type, subject) DO UPDATE SET
            observed_at = excluded.observed_at,
            state_json = excluded.state_json,
            state_hash = excluded.state_hash
        ",
        params![state_type, subject, observed_at, state_json, state_hash],
    )?;
    Ok(())
}

pub fn list_observed_state_records(
    database_path: &Path,
) -> StorageResult<Vec<ObservedStateRecord>> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT state_type, subject, observed_at, state_json
        FROM observed_states
        ORDER BY state_type ASC, subject ASC
        ",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;

    let mut result = Vec::new();
    for row in rows {
        let (state_type, subject, observed_at, state_json) = row?;
        result.push(ObservedStateRecord {
            state_type,
            subject,
            observed_at,
            state: serde_json::from_str(&state_json)?,
        });
    }
    Ok(result)
}

pub fn delete_observed_state(
    database_path: &Path,
    state_type: &str,
    subject: &str,
) -> StorageResult<()> {
    let connection = open_database_read_write(database_path)?;
    connection.execute(
        "DELETE FROM observed_states WHERE state_type = ? AND subject = ?",
        params![state_type, subject],
    )?;
    Ok(())
}

pub fn put_collector_coverage(database_path: &Path, record: &CoverageRecord) -> StorageResult<()> {
    let connection = open_database_read_write(database_path)?;
    connection.execute(
        "
        INSERT INTO collector_coverage (
            collector_id, delivery_mode, coverage_status,
            last_success_at, reason_code
        ) VALUES (?, ?, ?, ?, ?)
        ON CONFLICT(collector_id) DO UPDATE SET
            delivery_mode = excluded.delivery_mode,
            coverage_status = excluded.coverage_status,
            last_success_at = excluded.last_success_at,
            reason_code = excluded.reason_code
        ",
        params![
            record.collector_id,
            record.delivery_mode.as_str(),
            record.coverage_status.as_str(),
            record.last_success_at,
            record.reason_code,
        ],
    )?;
    Ok(())
}

pub fn list_collector_coverage(database_path: &Path) -> StorageResult<Vec<CoverageRecord>> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT collector_id, delivery_mode, coverage_status,
               last_success_at, reason_code
        FROM collector_coverage
        ORDER BY collector_id ASC
        ",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<String>>(4)?,
        ))
    })?;

    let mut result = Vec::new();
    for row in rows {
        let (collector_id, delivery_mode, coverage_status, last_success_at, reason_code) = row?;
        let delivery_mode = DeliveryMode::parse(&delivery_mode)
            .map_err(|_| StorageError::Invalid("invalid stored delivery_mode"))?;
        let coverage_status = CoverageStatus::parse(&coverage_status)
            .map_err(|_| StorageError::Invalid("invalid stored coverage_status"))?;
        result.push(
            CoverageRecord::new(
                collector_id,
                delivery_mode,
                coverage_status,
                last_success_at,
                reason_code,
            )
            .map_err(|_| StorageError::Invalid("invalid stored coverage record"))?,
        );
    }
    Ok(result)
}

pub fn make_event_key(
    occurred_at: &str,
    event_type: &str,
    subject: &str,
    source: &str,
    before_state: Option<&Value>,
    after_state: Option<&Value>,
) -> StorageResult<String> {
    let mut payload = BTreeMap::new();
    payload.insert("occurred_at", Value::String(occurred_at.to_owned()));
    payload.insert("event_type", Value::String(event_type.to_owned()));
    payload.insert("subject", Value::String(subject.to_owned()));
    payload.insert("source", Value::String(source.to_owned()));
    payload.insert("before_state", before_state.cloned().unwrap_or(Value::Null));
    payload.insert("after_state", after_state.cloned().unwrap_or(Value::Null));
    Ok(hex_sha256(&serde_json::to_vec(&payload)?))
}

pub fn make_external_event_key(source: &str, source_event_id: &str) -> StorageResult<String> {
    let mut payload = BTreeMap::new();
    payload.insert("source", Value::String(source.to_owned()));
    payload.insert("source_event_id", Value::String(source_event_id.to_owned()));
    Ok(hex_sha256(&serde_json::to_vec(&payload)?))
}

fn event_record_from_row(row: &Row<'_>) -> rusqlite::Result<EventRecord> {
    let before_state: Option<String> = row.get(9)?;
    let after_state: Option<String> = row.get(10)?;
    let details: Option<String> = row.get(11)?;

    Ok(EventRecord {
        id: row.get(0)?,
        occurred_at: row.get(1)?,
        recorded_at: row.get(2)?,
        event_type: row.get(3)?,
        category: row.get(4)?,
        subject: row.get(5)?,
        source: row.get(6)?,
        observation_type: row.get(7)?,
        confidence: row.get(8)?,
        before_state: decode_optional_sql(before_state)?,
        after_state: decode_optional_sql(after_state)?,
        details: decode_optional_sql(details)?,
        source_event_id: row.get(12)?,
    })
}

fn decode_optional_sql(value: Option<String>) -> rusqlite::Result<Option<Value>> {
    match value {
        None => Ok(None),
        Some(text) => serde_json::from_str(&text).map(Some).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                text.len(),
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        }),
    }
}

fn encode_optional(value: Option<&Value>) -> StorageResult<Option<String>> {
    value
        .map(serde_json::to_string)
        .transpose()
        .map_err(StorageError::from)
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_symlink(path: &Path) -> StorageResult<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.file_type().is_symlink()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(StorageError::Io(error)),
    }
}

fn ensure_owned_by_current_user(path: &Path, message: &'static str) -> StorageResult<()> {
    let metadata = fs::metadata(path)?;
    let current_uid = unsafe { libc::geteuid() };
    if metadata.uid() != current_uid {
        return Err(StorageError::Security(message));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::{CoverageStatus, DeliveryMode};
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::tempdir;

    #[test]
    fn initializes_v1_schema3_with_private_permissions() {
        let root = tempdir().unwrap();
        let state_dir = root.path().join("state");
        let database = state_dir.join("statememory.db");

        initialize_database(&database).unwrap();

        assert_eq!(
            fs::metadata(&state_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&database).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let connection = Connection::open(database).unwrap();
        let version: i64 = connection
            .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 3);
    }

    #[test]
    fn read_only_open_does_not_create_missing_database() {
        let root = tempdir().unwrap();
        let database = root.path().join("missing/statememory.db");

        let result = open_database_read_only(&database);
        assert!(result.is_err());
        assert!(!database.exists());
    }

    #[test]
    fn read_only_open_rejects_mutation() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let connection = open_database_read_only(&database).unwrap();
        let result = connection.execute("INSERT INTO schema_version (version) VALUES (999)", []);
        assert!(result.is_err());

        let writable = Connection::open(&database).unwrap();
        let count: i64 = writable
            .query_row(
                "SELECT COUNT(*) FROM schema_version WHERE version = 999",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn event_identity_is_idempotent_and_revision_is_durable() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let after = json!({"name": "WorkbenchOS"});
        let make = || NewEvent {
            occurred_at: "2026-08-19T19:00:00Z",
            recorded_at: "2026-08-19T19:00:00Z",
            event_type: "project_state_changed",
            category: "project",
            subject: "WorkbenchOS",
            source: "statememory-scan",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&after),
            details: None,
            event_key: None,
        };

        let first = record_event(&database, make()).unwrap();
        let second = record_event(&database, make()).unwrap();
        assert_eq!(first, second);
        assert_eq!(current_revision(&database).unwrap(), first);
    }

    #[test]
    fn observed_state_and_coverage_round_trip() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        put_observed_state(
            &database,
            "runtime",
            "rust",
            "2026-08-19T19:00:00Z",
            &json!({"name": "rust", "active_on_path": true}),
        )
        .unwrap();
        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "path",
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-08-19T19:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();

        assert_eq!(list_observed_state_records(&database).unwrap().len(), 1);
        assert_eq!(list_collector_coverage(&database).unwrap().len(), 1);
    }

    #[test]
    fn external_event_is_exactly_once_by_source_identity() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        let details = json!({"mode": "manual"});

        let make = || NewExternalEvent {
            occurred_at: "2026-08-19T19:00:00Z",
            recorded_at: "2026-08-19T19:00:01Z",
            event_type: "profile.autonomy_changed",
            category: "operating-profile",
            subject: "default",
            source: "bear",
            observation_type: "reported",
            confidence: "direct",
            source_event_id: "bear-1",
            before_state: None,
            after_state: None,
            details: Some(&details),
        };

        let first = record_external_event(&database, make()).unwrap();
        let second = record_external_event(&database, make()).unwrap();
        assert!(first.inserted);
        assert!(!second.inserted);
        assert_eq!(first.event_id, second.event_id);
    }
}
