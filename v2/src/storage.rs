use crate::attribution::{classify_v1_coverage, classify_v1_event, classify_v1_state, Attribution};
use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
use crate::profile::Profile;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

pub const SCHEMA_VERSION: i64 = 4;
pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub struct ObservedStateRecord {
    pub state_type: String,
    pub subject: String,
    pub observed_at: String,
    pub state: Value,
    pub attribution: Attribution,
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
    pub attribution: Attribution,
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

const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

pub(crate) fn validate_no_symlink_ancestors(path: &Path) -> StorageResult<()> {
    for ancestor in path.ancestors().skip(1) {
        if ancestor.as_os_str().is_empty() || ancestor == Path::new("/") {
            continue;
        }
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(StorageError::Security(
                        "StateMemory path must not traverse a symlink directory",
                    ));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(StorageError::Io(error)),
        }
    }
    Ok(())
}

pub(crate) fn validate_existing_sqlite_path(
    database_path: &Path,
    require_non_empty: bool,
) -> StorageResult<()> {
    validate_no_symlink_ancestors(database_path)?;
    let metadata = match fs::symlink_metadata(database_path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if require_non_empty {
                return Err(StorageError::Io(error));
            }
            return Ok(());
        }
        Err(error) => return Err(StorageError::Io(error)),
    };
    if metadata.file_type().is_symlink() {
        return Err(StorageError::Security(
            "StateMemory database path must not be a symlink",
        ));
    }
    if !metadata.file_type().is_file() {
        return Err(StorageError::Invalid(
            "StateMemory database path must be a regular file",
        ));
    }
    ensure_owned_by_current_user(
        database_path,
        "StateMemory database is not owned by the current user",
    )?;
    if metadata.len() == 0 {
        if require_non_empty {
            return Err(StorageError::Invalid(
                "StateMemory database file is empty or not a SQLite database",
            ));
        }
        return Ok(());
    }
    if metadata.len() < SQLITE_HEADER.len() as u64 {
        return Err(StorageError::Invalid(
            "StateMemory database file is not a valid SQLite database",
        ));
    }
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(database_path)?;
    let mut header = [0u8; 16];
    file.read_exact(&mut header)?;
    if &header != SQLITE_HEADER {
        return Err(StorageError::Invalid(
            "StateMemory database file does not have a valid SQLite header",
        ));
    }
    Ok(())
}

pub fn open_database_read_only(database_path: &Path) -> StorageResult<Connection> {
    validate_existing_sqlite_path(database_path, true)?;
    let connection = Connection::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;
    crate::chronology::register(&connection)?;
    crate::attribution::register_history_functions(&connection)?;
    connection.pragma_update(None, "query_only", "ON")?;
    Ok(connection)
}

pub(crate) fn open_database_vacuum_source(database_path: &Path) -> StorageResult<Connection> {
    validate_existing_sqlite_path(database_path, true)?;
    let connection = Connection::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;
    crate::chronology::register(&connection)?;
    crate::attribution::register_history_functions(&connection)?;
    Ok(connection)
}

pub fn open_database_read_write(database_path: &Path) -> StorageResult<Connection> {
    validate_existing_sqlite_path(database_path, false)?;
    let connection = Connection::open(database_path)?;
    connection.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;
    crate::chronology::register(&connection)?;
    crate::attribution::register_history_functions(&connection)?;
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

    validate_no_symlink_ancestors(database_path)?;
    if is_symlink(parent)? {
        return Err(StorageError::Security(
            "StateMemory database directory must not be a symlink",
        ));
    }

    fs::create_dir_all(parent)?;
    validate_no_symlink_ancestors(database_path)?;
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

    validate_existing_sqlite_path(database_path, false)?;
    let existed = fs::symlink_metadata(database_path).is_ok();
    if existed {
        fs::set_permissions(database_path, fs::Permissions::from_mode(0o600))?;
    } else {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(database_path)?;
    }

    let mut connection = open_database_read_write(database_path)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing_v1_tables: i64 = transaction.query_row(
        "
        SELECT COUNT(*)
        FROM sqlite_master
        WHERE type = 'table'
          AND name IN (
              'schema_version',
              'events',
              'software_instances',
              'projects',
              'snapshots',
              'observed_states',
              'collector_coverage'
          )
        ",
        [],
        |row| row.get(0),
    )?;
    if existing_v1_tables > 0 {
        let has_schema_table: i64 = transaction.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_version'",
            [],
            |row| row.get(0),
        )?;
        if has_schema_table == 0 {
            return Err(StorageError::Invalid(
                "database has partial StateMemory schema without schema_version",
            ));
        }
        let version_count: i64 =
            transaction.query_row("SELECT COUNT(*) FROM schema_version", [], |row| row.get(0))?;
        if version_count != 1 {
            return Err(StorageError::Invalid(
                "database schema_version table must contain exactly one row",
            ));
        }
    }

    transaction.execute_batch(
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
            source_event_id TEXT,
            attribution_profile TEXT NOT NULL DEFAULT 'unknown',
            attribution_status TEXT NOT NULL DEFAULT 'unresolved'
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
            attribution_profile TEXT NOT NULL DEFAULT 'unknown',
            attribution_status TEXT NOT NULL DEFAULT 'unresolved',
            PRIMARY KEY (state_type, subject)
        );

        CREATE TABLE IF NOT EXISTS collector_coverage (
            collector_id TEXT PRIMARY KEY,
            delivery_mode TEXT NOT NULL,
            coverage_status TEXT NOT NULL,
            last_success_at TEXT,
            reason_code TEXT,
            attribution_profile TEXT NOT NULL DEFAULT 'unknown',
            attribution_status TEXT NOT NULL DEFAULT 'unresolved'
        );
        ",
    )?;

    let schema_meta: (i64, Option<i64>, Option<i64>) = transaction.query_row(
        "SELECT COUNT(*), MIN(version), MAX(version) FROM schema_version",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;

    match schema_meta {
        (0, _, _) => {
            transaction.execute(
                "INSERT INTO schema_version (version) VALUES (?)",
                params![SCHEMA_VERSION],
            )?;
        }
        (count, _, _) if count != 1 => {
            return Err(StorageError::Invalid(
                "database schema_version table must contain exactly one row",
            ));
        }
        (1, Some(min_version), Some(max_version)) if min_version <= 0 || max_version <= 0 => {
            return Err(StorageError::Invalid(
                "database schema version must be a positive integer",
            ));
        }
        (1, _, Some(current_version)) if current_version > SCHEMA_VERSION => {
            return Err(StorageError::Invalid(
                "database schema is newer than supported StateMemory V2 schema",
            ));
        }
        (1, _, Some(current_version)) => {
            if current_version < 3 && !table_has_column(&transaction, "events", "source_event_id")?
            {
                transaction.execute("ALTER TABLE events ADD COLUMN source_event_id TEXT", [])?;
            }
            if current_version < 4 {
                migrate_v1_to_schema4(&transaction)?;
            }
            if current_version < SCHEMA_VERSION {
                transaction.execute(
                    "UPDATE schema_version SET version = ?",
                    params![SCHEMA_VERSION],
                )?;
            }
        }
        _ => {
            return Err(StorageError::Invalid(
                "database schema_version is malformed",
            ));
        }
    }

    transaction.execute_batch(
        "
        CREATE UNIQUE INDEX IF NOT EXISTS events_source_event_id_unique
        ON events(source, source_event_id)
        WHERE source_event_id IS NOT NULL;
        ",
    )?;
    transaction.commit()?;

    Ok(())
}

pub fn table_has_column(connection: &Connection, table: &str, column: &str) -> StorageResult<bool> {
    let pragma = format!("PRAGMA table_info({table})");
    let mut statement = connection.prepare(&pragma)?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(columns.iter().any(|name| name == column))
}

fn ensure_v1_attribution_columns(connection: &Connection, table: &str) -> StorageResult<()> {
    if !table_has_column(connection, table, "attribution_profile")? {
        connection.execute(
            &format!("ALTER TABLE {table} ADD COLUMN attribution_profile TEXT NOT NULL DEFAULT 'unknown'"),
            [],
        )?;
    }
    if !table_has_column(connection, table, "attribution_status")? {
        connection.execute(
            &format!("ALTER TABLE {table} ADD COLUMN attribution_status TEXT NOT NULL DEFAULT 'unresolved'"),
            [],
        )?;
    }
    Ok(())
}

fn migrate_v1_to_schema4(connection: &Connection) -> StorageResult<()> {
    ensure_v1_attribution_columns(connection, "events")?;
    ensure_v1_attribution_columns(connection, "observed_states")?;
    ensure_v1_attribution_columns(connection, "collector_coverage")?;

    let mut stmt = connection.prepare("SELECT id, event_type, category, source FROM events")?;
    let event_rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, event_type, category, source) in event_rows {
        let attr = classify_v1_event(&event_type, &category, &source);
        connection.execute(
            "UPDATE events SET attribution_profile = ?, attribution_status = ? WHERE id = ?",
            params![attr.profile_str(), attr.status_str(), id],
        )?;
    }

    let mut stmt = connection.prepare("SELECT state_type, subject FROM observed_states")?;
    let state_rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (state_type, subject) in state_rows {
        let attr = classify_v1_state(&state_type);
        connection.execute(
            "UPDATE observed_states SET attribution_profile = ?, attribution_status = ? WHERE state_type = ? AND subject = ?",
            params![attr.profile_str(), attr.status_str(), state_type, subject],
        )?;
    }

    let mut stmt = connection.prepare("SELECT collector_id FROM collector_coverage")?;
    let cov_rows = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for collector_id in cov_rows {
        let attr = classify_v1_coverage(&collector_id);
        connection.execute(
            "UPDATE collector_coverage SET attribution_profile = ?, attribution_status = ? WHERE collector_id = ?",
            params![attr.profile_str(), attr.status_str(), collector_id],
        )?;
    }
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
    let attr = classify_v1_event(event.event_type, event.category, event.source);

    let row: Option<i64> = connection
        .query_row(
            "
            INSERT INTO events (
                occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state,
                after_state, details, event_key,
                attribution_profile, attribution_status
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
                attr.profile_str(),
                attr.status_str(),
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
    let attr = classify_v1_event(event.event_type, event.category, event.source);
    let connection = open_database_read_write(database_path)?;
    let row: Option<i64> = connection
        .query_row(
            "
            INSERT INTO events (
                occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state,
                after_state, details, event_key, source_event_id,
                attribution_profile, attribution_status
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
                attr.profile_str(),
                attr.status_str(),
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

pub fn visible_v1_revision(
    database_path: &Path,
    enabled_profiles: &[Profile],
) -> StorageResult<i64> {
    visible_v1_revision_through(database_path, enabled_profiles, i64::MAX)
}

/// Count visible history through an internal event ID without exposing that ID.
pub(crate) fn visible_v1_revision_through(
    database_path: &Path,
    enabled_profiles: &[Profile],
    through: i64,
) -> StorageResult<i64> {
    if enabled_profiles.is_empty() {
        return Ok(0);
    }
    let connection = open_database_read_only(database_path)?;
    let has_attr = table_has_column(&connection, "events", "attribution_status")?;
    let mut statement = if has_attr {
        connection.prepare(
            "
            SELECT id, event_type, category, source, attribution_profile, attribution_status
            FROM events
            WHERE id <= ?1
            ",
        )?
    } else {
        connection.prepare(
            "
            SELECT id, event_type, category, source
            FROM events
            WHERE id <= ?1
            ",
        )?
    };
    let rows = statement.query_map([through], |row| {
        let id: i64 = row.get(0)?;
        let attr = if has_attr {
            let p: Option<String> = row.get(4)?;
            let s: Option<String> = row.get(5)?;
            Attribution::from_db_fields(p.as_deref(), s.as_deref())
        } else {
            let et: String = row.get(1)?;
            let cat: String = row.get(2)?;
            let src: String = row.get(3)?;
            classify_v1_event(&et, &cat, &src)
        };
        Ok((id, attr))
    })?;
    let mut visible_count = 0;
    for row in rows {
        let (_, attr) = row?;
        if attr.is_visible_in_ordinary_view(enabled_profiles) {
            visible_count += 1;
        }
    }
    Ok(visible_count)
}

/// Resolve internal row IDs into dense, scope-local references. Window numbering must
/// happen after the profile filter and before selecting requested IDs. A single
/// query per stream avoids N full history scans for one diagnostic report.
pub(crate) fn scoped_event_ordinals(
    database_path: &Path,
    stream: &str,
    profiles: &[Profile],
    ids: &[i64],
) -> StorageResult<BTreeMap<i64, i64>> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let table = match stream {
        "v1" => "events",
        "v2" => "v2_events",
        _ => return Err(StorageError::Invalid("unsupported diagnostic event stream")),
    };
    let scope = serde_json::to_string(&profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>())?;
    let requested = serde_json::to_string(ids)?;
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(&format!(
        "WITH visible AS (
           SELECT id, ROW_NUMBER() OVER (ORDER BY id) AS ordinal FROM {table}
           WHERE attribution_status = 'resolved'
             AND attribution_profile IN (SELECT value FROM json_each(?1))
             AND id <= ?3
         ) SELECT id, ordinal FROM visible WHERE id IN (SELECT value FROM json_each(?2))"
    ))?;
    let through = ids.iter().copied().max().unwrap_or(0);
    let rows = statement.query_map(params![scope, requested, through], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
    })?;
    let result = rows.collect::<Result<BTreeMap<_, _>, _>>()?;
    if ids.iter().any(|id| !result.contains_key(id)) {
        return Err(StorageError::Invalid(
            "diagnostic reference is no longer visible",
        ));
    }
    Ok(result)
}

pub fn get_event_by_id(database_path: &Path, event_id: i64) -> StorageResult<EventRecord> {
    let connection = open_database_read_only(database_path)?;
    let has_attr = table_has_column(&connection, "events", "attribution_status")?;
    let sql = if has_attr {
        "
        SELECT id, occurred_at, recorded_at, event_type, category, subject,
               source, observation_type, confidence, before_state, after_state,
               details, source_event_id, attribution_profile, attribution_status
        FROM events
        WHERE id = ?
        "
    } else {
        "
        SELECT id, occurred_at, recorded_at, event_type, category, subject,
               source, observation_type, confidence, before_state, after_state,
               details, source_event_id
        FROM events
        WHERE id = ?
        "
    };
    connection
        .query_row(sql, params![event_id], |row| {
            event_record_from_row(row, has_attr)
        })
        .optional()?
        .ok_or(StorageError::NotFound(event_id))
}

pub fn get_event_by_source_event_id(
    database_path: &Path,
    source: &str,
    source_event_id: &str,
) -> StorageResult<Option<EventRecord>> {
    let connection = open_database_read_only(database_path)?;
    let has_attr = table_has_column(&connection, "events", "attribution_status")?;
    let sql = if has_attr {
        "
        SELECT id, occurred_at, recorded_at, event_type, category, subject,
               source, observation_type, confidence, before_state, after_state,
               details, source_event_id, attribution_profile, attribution_status
        FROM events
        WHERE source = ? AND source_event_id = ?
        "
    } else {
        "
        SELECT id, occurred_at, recorded_at, event_type, category, subject,
               source, observation_type, confidence, before_state, after_state,
               details, source_event_id
        FROM events
        WHERE source = ? AND source_event_id = ?
        "
    };
    connection
        .query_row(sql, params![source, source_event_id], |row| {
            event_record_from_row(row, has_attr)
        })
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

/// Developer-only state for checkpoint and outcome consumers. Filter before decoding.
/// Older databases without attribution columns return an error rather than disclose unclassified data.
pub(crate) fn get_developer_observed_state(
    database_path: &Path,
    state_type: &str,
    subject: &str,
) -> StorageResult<Option<Value>> {
    let connection = open_database_read_only(database_path)?;
    let state_json: Option<String> = connection
        .query_row(
            "SELECT state_json FROM observed_states WHERE state_type = ? AND subject = ?
         AND attribution_status = 'resolved' AND attribution_profile = 'developer'",
            params![state_type, subject],
            |row| row.get(0),
        )
        .optional()?;
    state_json
        .map(|text| serde_json::from_str(&text))
        .transpose()
        .map_err(StorageError::from)
}

pub(crate) fn list_developer_observed_states(
    database_path: &Path,
    state_type: &str,
) -> StorageResult<Vec<(String, Value)>> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "SELECT subject, state_json FROM observed_states WHERE state_type = ?
         AND attribution_status = 'resolved' AND attribution_profile = 'developer'
         ORDER BY subject ASC",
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
    let attr = classify_v1_state(state_type);
    connection.execute(
        "
        INSERT INTO observed_states (
            state_type, subject, observed_at, state_json, state_hash,
            attribution_profile, attribution_status
        ) VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(state_type, subject) DO UPDATE SET
            observed_at = excluded.observed_at,
            state_json = excluded.state_json,
            state_hash = excluded.state_hash,
            attribution_profile = excluded.attribution_profile,
            attribution_status = excluded.attribution_status
        ",
        params![
            state_type,
            subject,
            observed_at,
            state_json,
            state_hash,
            attr.profile_str(),
            attr.status_str(),
        ],
    )?;
    Ok(())
}

/// Runtime last-good lookup is restricted before JSON decoding. Unrelated or
/// hidden historical evidence must not participate in authorized runtime merges.
pub fn list_runtime_observed_state_records(
    database_path: &Path,
) -> StorageResult<Vec<ObservedStateRecord>> {
    let connection = open_database_read_only(database_path)?;
    if !table_has_column(&connection, "observed_states", "attribution_status")? {
        return Ok(Vec::new());
    }
    let mut statement = connection.prepare(
        "SELECT state_type, subject, observed_at, state_json
         FROM observed_states
         WHERE state_type = 'runtime'
           AND attribution_profile = 'developer'
           AND attribution_status = 'resolved'
         ORDER BY subject ASC",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    rows.map(|row| {
        let (state_type, subject, observed_at, state_json) = row?;
        Ok(ObservedStateRecord {
            attribution: classify_v1_state(&state_type),
            state_type,
            subject,
            observed_at,
            state: serde_json::from_str(&state_json)?,
        })
    })
    .collect()
}

pub fn list_observed_state_records(
    database_path: &Path,
) -> StorageResult<Vec<ObservedStateRecord>> {
    list_observed_state_records_with_profiles(database_path, None)
}

/// Scope ordinary consumers before reading or decoding hidden payloads. None
/// preserves the explicit unscoped/legacy reader contract, including its errors.
pub(crate) fn list_observed_state_records_with_profiles(
    database_path: &Path,
    profiles: Option<&[crate::profile::Profile]>,
) -> StorageResult<Vec<ObservedStateRecord>> {
    let connection = open_database_read_only(database_path)?;
    let has_attr = table_has_column(&connection, "observed_states", "attribution_status")?;
    let sql = if has_attr {
        "SELECT state_type, subject, observed_at, state_json, attribution_profile, attribution_status
         FROM observed_states
         WHERE (?1 IS NULL OR (attribution_status='resolved' AND attribution_profile IN (SELECT value FROM json_each(?1))))
         ORDER BY state_type ASC, subject ASC"
    } else {
        "SELECT state_type, subject, observed_at, state_json FROM observed_states ORDER BY state_type ASC, subject ASC"
    };
    let scope = profiles
        .map(|p| serde_json::to_string(&p.iter().map(|p| p.as_str()).collect::<Vec<_>>()))
        .transpose()?;
    let mut statement = connection.prepare(sql)?;
    let mut rows = if has_attr {
        statement.query(params![scope])?
    } else {
        statement.query([])?
    };
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let state_type: String = row.get(0)?;
        let attribution = if has_attr {
            let p: Option<String> = row.get(4)?;
            let status: Option<String> = row.get(5)?;
            Attribution::from_db_fields(p.as_deref(), status.as_deref())
        } else {
            classify_v1_state(&state_type)
        };
        if profiles.is_some_and(|p| !attribution.is_visible_in_ordinary_view(p)) {
            continue;
        }
        if profiles.is_some() && classify_v1_state(&state_type) != attribution {
            continue;
        }
        let state_json: String = row.get(3)?;
        result.push(ObservedStateRecord {
            state_type,
            subject: row.get(1)?,
            observed_at: row.get(2)?,
            state: serde_json::from_str(&state_json)?,
            attribution,
        });
    }
    Ok(result)
}

/// Requested collection bounds for the Computer Map/Inventory projection only.
/// Metadata scans may visit more rows; JSON payloads are fetched only for selected keys.
pub(crate) struct BoundedObservedStates {
    pub states: Vec<ObservedStateRecord>,
    pub truncated_state_types: BTreeSet<String>,
    pub selected_projects: Option<BTreeSet<String>>,
}

pub(crate) fn list_observed_states_bounded(
    database_path: &Path,
    profiles: &[Profile],
    limit: Option<usize>,
) -> StorageResult<BoundedObservedStates> {
    list_observed_states_projection(database_path, profiles, limit, None, false)
}

pub(crate) fn project_context_states(
    database_path: &Path,
    profiles: &[Profile],
    project: &str,
) -> StorageResult<BoundedObservedStates> {
    list_observed_states_projection(database_path, profiles, Some(2), Some(project), false)
}

fn list_observed_states_projection(
    database_path: &Path,
    profiles: &[Profile],
    limit: Option<usize>,
    project_scope: Option<&str>,
    visual: bool,
) -> StorageResult<BoundedObservedStates> {
    let mut connection = open_database_read_only(database_path)?;
    let transaction = connection.transaction()?;
    let has_attr = table_has_column(&transaction, "observed_states", "attribution_status")?;
    let result = {
        let sql = if has_attr {
            "SELECT state_type,subject,attribution_profile,attribution_status FROM observed_states
             WHERE state_type IN ('project','project_environment','runtime')
               AND attribution_status='resolved' AND attribution_profile IN (SELECT value FROM json_each(?1))
             ORDER BY state_type,subject"
        } else {
            "SELECT state_type,subject FROM observed_states
             WHERE state_type IN ('project','project_environment','runtime') ORDER BY state_type,subject"
        };
        let scope =
            serde_json::to_string(&profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>())?;
        let mut metadata = transaction.prepare(sql)?;
        let mut rows = if has_attr {
            metadata.query([scope])?
        } else {
            metadata.query([])?
        };
        let sql = if project_scope.is_some() || visual {
            "SELECT observed_at,CASE WHEN length(CAST(state_json AS BLOB))<=131072 THEN state_json END FROM observed_states WHERE state_type=?1 AND subject=?2"
        } else {
            "SELECT observed_at,state_json FROM observed_states WHERE state_type=?1 AND subject=?2"
        };
        let mut payload = transaction.prepare(sql)?;
        let mut context_bytes = 0usize;
        let mut states = Vec::new();
        let mut counts = BTreeMap::<String, usize>::new();
        let mut truncated = BTreeSet::new();
        let mut projects = BTreeSet::new();
        while let Some(row) = rows.next()? {
            let state_type: String = row.get(0)?;
            let classified = classify_v1_state(&state_type);
            let attribution = if has_attr {
                let profile: Option<String> = row.get(2)?;
                let status: Option<String> = row.get(3)?;
                Attribution::from_db_fields(profile.as_deref(), status.as_deref())
            } else {
                classified
            };
            if attribution != classified || !attribution.is_visible_in_ordinary_view(profiles) {
                continue;
            }
            let subject: String = row.get(1)?;
            if let Some(project) = project_scope {
                if projection_project_id(&transaction, "observed_states", &state_type, &subject)?
                    .as_deref()
                    != Some(project)
                {
                    continue;
                }
            }
            // A full collection needs only another authorized header to establish truncation.
            if limit.is_some_and(|n| counts.get(&state_type).copied().unwrap_or(0) >= n) {
                truncated.insert(state_type);
                continue;
            }
            // Project sorts before project_environment/runtime. An absent project collection
            // retains the established behavior: no invented project-selection restriction.
            if limit.is_some() && !projects.is_empty() && state_type != "project" {
                if let Some(project) =
                    projection_project_id(&transaction, "observed_states", &state_type, &subject)?
                {
                    if !projects.contains(&project) {
                        truncated.insert(state_type);
                        continue;
                    }
                }
            }
            let (observed_at, raw): (String, String) = payload
                .query_row(params![&state_type, &subject], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            if project_scope.is_some() || visual {
                context_bytes = context_bytes.saturating_add(raw.len());
                if context_bytes > 1024 * 1024 {
                    return Err(StorageError::Invalid("context state byte limit exceeded"));
                }
            }
            let state = serde_json::from_str(&raw)?;
            if state_type == "project" && limit.is_some() {
                projects.insert(subject.clone());
            }
            *counts.entry(state_type.clone()).or_default() += 1;
            states.push(ObservedStateRecord {
                state_type,
                subject,
                observed_at,
                state,
                attribution,
            });
        }
        BoundedObservedStates {
            states,
            truncated_state_types: truncated,
            selected_projects: if projects.is_empty() {
                None
            } else {
                Some(projects)
            },
        }
    };
    transaction.commit()?;
    Ok(result)
}

/// Existing project association precedence, evaluated as scalar metadata only.
/// SQLite may inspect JSON text internally; this is not a constant-time database-work claim.
pub(crate) fn projection_project_id(
    connection: &Connection,
    table: &str,
    state_type: &str,
    subject: &str,
) -> StorageResult<Option<String>> {
    if let Some(project) = subject.strip_prefix("developer-project:") {
        return Ok(Some(project.to_owned()));
    }
    if table == "observed_states" && matches!(state_type, "project" | "project_environment") {
        return Ok(Some(subject.to_owned()));
    }
    if !matches!(table, "observed_states" | "v2_states") {
        return Err(StorageError::Invalid("invalid projection state table"));
    }
    // No state_json column crosses this query boundary. Malformed association JSON
    // does not silently discard a selected payload: absent association is unscoped,
    // and selected payload decoding retains its established error behavior.
    Ok(connection.query_row(&format!("SELECT CASE WHEN json_valid(state_json) THEN
        CASE WHEN json_type(state_json,'$.project_id')='text' THEN json_extract(state_json,'$.project_id')
             WHEN json_type(state_json,'$.project')='text' THEN json_extract(state_json,'$.project') END END
        FROM {table} WHERE state_type=?1 AND subject=?2"),params![state_type,subject],|r|r.get(0))?)
}

pub fn delete_observed_state(
    database_path: &Path,
    state_type: &str,
    subject: &str,
) -> StorageResult<()> {
    let connection = open_database_read_write(database_path)?;
    delete_observed_state_conn(&connection, state_type, subject)
}

pub(crate) fn delete_observed_state_conn(
    connection: &Connection,
    state_type: &str,
    subject: &str,
) -> StorageResult<()> {
    connection.execute(
        "DELETE FROM observed_states WHERE state_type = ? AND subject = ?",
        params![state_type, subject],
    )?;
    Ok(())
}

pub fn put_collector_coverage(database_path: &Path, record: &CoverageRecord) -> StorageResult<()> {
    let attr = classify_v1_coverage(&record.collector_id);
    let connection = open_database_read_write(database_path)?;
    connection.execute(
        "
        INSERT INTO collector_coverage (
            collector_id, delivery_mode, coverage_status,
            last_success_at, reason_code,
            attribution_profile, attribution_status
        ) VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(collector_id) DO UPDATE SET
            delivery_mode = excluded.delivery_mode,
            coverage_status = excluded.coverage_status,
            last_success_at = excluded.last_success_at,
            reason_code = excluded.reason_code,
            attribution_profile = excluded.attribution_profile,
            attribution_status = excluded.attribution_status
        ",
        params![
            record.collector_id,
            record.delivery_mode.as_str(),
            record.coverage_status.as_str(),
            record.last_success_at,
            record.reason_code,
            attr.profile_str(),
            attr.status_str(),
        ],
    )?;
    Ok(())
}

pub fn list_collector_coverage(database_path: &Path) -> StorageResult<Vec<CoverageRecord>> {
    Ok(list_collector_coverage_with_attribution(database_path)?
        .into_iter()
        .map(|(record, _)| record)
        .collect())
}

pub(crate) fn get_collector_coverage(
    database_path: &Path,
    collector_id: &str,
) -> StorageResult<Option<CoverageRecord>> {
    let connection = open_database_read_only(database_path)?;
    let has_attr = table_has_column(&connection, "collector_coverage", "attribution_status")?;
    let expected = classify_v1_coverage(collector_id);
    if has_attr && expected.status_str() != crate::attribution::STATUS_RESOLVED {
        return Ok(None);
    }
    let row: Option<(String, String, Option<String>, Option<String>)> = if has_attr {
        connection
            .query_row(
                "SELECT delivery_mode, coverage_status, last_success_at, reason_code
                 FROM collector_coverage
                 WHERE collector_id = ?
                   AND attribution_status = 'resolved'
                   AND attribution_profile = ?",
                params![collector_id, expected.profile_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?
    } else {
        connection
            .query_row(
                "SELECT delivery_mode, coverage_status, last_success_at, reason_code
                 FROM collector_coverage
                 WHERE collector_id = ?",
                params![collector_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?
    };
    let Some((delivery_mode, coverage_status, last_success_at, reason_code)) = row else {
        return Ok(None);
    };
    let delivery_mode = DeliveryMode::parse(&delivery_mode)
        .map_err(|_| StorageError::Invalid("invalid stored delivery_mode"))?;
    let coverage_status = CoverageStatus::parse(&coverage_status)
        .map_err(|_| StorageError::Invalid("invalid stored coverage_status"))?;
    let record = CoverageRecord::new(
        collector_id,
        delivery_mode,
        coverage_status,
        last_success_at,
        reason_code,
    )
    .map_err(|_| StorageError::Invalid("invalid stored coverage record"))?;
    Ok(Some(record))
}

pub fn list_collector_coverage_with_attribution(
    database_path: &Path,
) -> StorageResult<Vec<(CoverageRecord, Attribution)>> {
    list_collector_coverage_with_profiles(database_path, None)
}

/// Filter authorization metadata before decoding coverage enums or reasons.
pub(crate) fn list_collector_coverage_with_profiles(
    database_path: &Path,
    profiles: Option<&[crate::profile::Profile]>,
) -> StorageResult<Vec<(CoverageRecord, Attribution)>> {
    let connection = open_database_read_only(database_path)?;
    let has_attr = table_has_column(&connection, "collector_coverage", "attribution_status")?;
    let sql = if has_attr {
        "SELECT collector_id, delivery_mode, coverage_status, last_success_at, reason_code, attribution_profile, attribution_status
         FROM collector_coverage
         WHERE (?1 IS NULL OR (attribution_status='resolved' AND attribution_profile IN (SELECT value FROM json_each(?1))))
         ORDER BY collector_id ASC"
    } else {
        "SELECT collector_id, delivery_mode, coverage_status, last_success_at, reason_code FROM collector_coverage ORDER BY collector_id ASC"
    };
    let scope = profiles
        .map(|p| serde_json::to_string(&p.iter().map(|p| p.as_str()).collect::<Vec<_>>()))
        .transpose()?;
    let mut statement = connection.prepare(sql)?;
    let mut rows = if has_attr {
        statement.query(params![scope])?
    } else {
        statement.query([])?
    };
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let collector_id: String = row.get(0)?;
        let attribution = if has_attr {
            let p: Option<String> = row.get(5)?;
            let status: Option<String> = row.get(6)?;
            Attribution::from_db_fields(p.as_deref(), status.as_deref())
        } else {
            classify_v1_coverage(&collector_id)
        };
        if profiles.is_some_and(|p| !attribution.is_visible_in_ordinary_view(p)) {
            continue;
        }
        if profiles.is_some() && classify_v1_coverage(&collector_id) != attribution {
            continue;
        }
        let delivery_mode: String = row.get(1)?;
        let coverage_status: String = row.get(2)?;
        let delivery_mode = DeliveryMode::parse(&delivery_mode)
            .map_err(|_| StorageError::Invalid("invalid stored delivery_mode"))?;
        let coverage_status = CoverageStatus::parse(&coverage_status)
            .map_err(|_| StorageError::Invalid("invalid stored coverage_status"))?;
        let record = CoverageRecord::new(
            collector_id,
            delivery_mode,
            coverage_status,
            row.get(3)?,
            row.get(4)?,
        )
        .map_err(|_| StorageError::Invalid("invalid stored coverage record"))?;
        result.push((record, attribution));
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

fn event_record_from_row(row: &Row<'_>, has_attr: bool) -> rusqlite::Result<EventRecord> {
    let before_state: Option<String> = row.get(9)?;
    let after_state: Option<String> = row.get(10)?;
    let details: Option<String> = row.get(11)?;
    let event_type: String = row.get(3)?;
    let category: String = row.get(4)?;
    let source: String = row.get(6)?;
    let attribution = if has_attr {
        let p: Option<String> = row.get(13)?;
        let s: Option<String> = row.get(14)?;
        Attribution::from_db_fields(p.as_deref(), s.as_deref())
    } else {
        classify_v1_event(&event_type, &category, &source)
    };

    Ok(EventRecord {
        id: row.get(0)?,
        occurred_at: row.get(1)?,
        recorded_at: row.get(2)?,
        event_type,
        category,
        subject: row.get(5)?,
        source,
        observation_type: row.get(7)?,
        confidence: row.get(8)?,
        before_state: decode_optional_sql(before_state)?,
        after_state: decode_optional_sql(after_state)?,
        details: decode_optional_sql(details)?,
        source_event_id: row.get(12)?,
        attribution,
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

pub(crate) fn is_symlink(path: &Path) -> StorageResult<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.file_type().is_symlink()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(StorageError::Io(error)),
    }
}

pub(crate) fn ensure_owned_by_current_user(
    path: &Path,
    message: &'static str,
) -> StorageResult<()> {
    let metadata = fs::symlink_metadata(path)?;
    let current_uid = unsafe { libc::geteuid() };
    if metadata.uid() != current_uid {
        return Err(StorageError::Security(message));
    }
    Ok(())
}

/// Fixed project headers for existing visual pages; no state payload acquisition.
pub(crate) fn visual_project_subjects(db: &Path) -> StorageResult<Vec<String>> {
    let c = open_database_read_only(db)?;
    let mut q=c.prepare("SELECT CASE WHEN length(CAST(subject AS BLOB))<=256 THEN subject END FROM observed_states WHERE state_type='project' AND attribution_status='resolved' AND attribution_profile='developer' ORDER BY subject LIMIT 32")?;
    let rows = q.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

pub(crate) fn visual_observed_states(
    db: &Path,
    profiles: &[Profile],
) -> StorageResult<BoundedObservedStates> {
    list_observed_states_projection(db, profiles, Some(32), None, true)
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
        assert_eq!(version, SCHEMA_VERSION);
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

        let after = json!({"name": "example-project"});
        let make = || NewEvent {
            occurred_at: "2026-08-19T19:00:00Z",
            recorded_at: "2026-08-19T19:00:00Z",
            event_type: "project_state_changed",
            category: "project",
            subject: "example-project",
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
