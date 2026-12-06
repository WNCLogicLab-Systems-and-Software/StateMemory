use crate::attribution::{
    classify_v2_checkpoint, classify_v2_coverage, classify_v2_event, classify_v2_state, Attribution,
};
use crate::profile::Profile;
use crate::storage::{
    make_event_key, open_database_read_only, open_database_read_write, table_has_column,
    StorageError,
};
use crate::v2_protocol::{
    validate_v2_label_text, validate_v2_structural_object, validate_v2_subject_text,
    validate_v2_timestamp_text,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const V2_EXTENSION_SCHEMA_VERSION: i64 = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct V2StateRecord {
    pub state_type: String,
    pub subject: String,
    pub observed_at: String,
    pub state: Value,
    pub first_observed_at: Option<String>,
    pub last_changed_at: Option<String>,
    pub last_verified_at: Option<String>,
    pub attribution: Attribution,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V2CoverageRecord {
    pub collector_id: String,
    pub coverage_status: String,
    pub observed_at: String,
    pub reason_code: Option<String>,
    pub last_success_at: Option<String>,
    pub last_attempt_at: Option<String>,
    pub attribution: Attribution,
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
    let mut connection = open_database_read_write(database_path)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing_v2_tables: i64 = transaction.query_row(
        "
        SELECT COUNT(*)
        FROM sqlite_master
        WHERE type = 'table'
          AND name IN (
              'v2_schema_version',
              'v2_events',
              'v2_states',
              'v2_collector_coverage',
              'v2_checkpoints'
          )
        ",
        [],
        |row| row.get(0),
    )?;
    if existing_v2_tables > 0 {
        let has_schema_table: i64 = transaction.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'v2_schema_version'",
            [],
            |row| row.get(0),
        )?;
        if has_schema_table == 0 {
            return Err(StorageError::Invalid(
                "database has partial V2 extension schema without v2_schema_version",
            ));
        }
        let version_count: i64 =
            transaction.query_row("SELECT COUNT(*) FROM v2_schema_version", [], |row| {
                row.get(0)
            })?;
        if version_count != 1 {
            return Err(StorageError::Invalid(
                "v2_schema_version table must contain exactly one row",
            ));
        }
    }

    transaction.execute_batch(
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
            event_key TEXT NOT NULL UNIQUE,
            attribution_profile TEXT NOT NULL DEFAULT 'unknown',
            attribution_status TEXT NOT NULL DEFAULT 'unresolved'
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
            attribution_profile TEXT NOT NULL DEFAULT 'unknown',
            attribution_status TEXT NOT NULL DEFAULT 'unresolved',
            PRIMARY KEY (state_type, subject)
        );

        CREATE TABLE IF NOT EXISTS v2_collector_coverage (
            collector_id TEXT PRIMARY KEY,
            coverage_status TEXT NOT NULL,
            observed_at TEXT NOT NULL,
            reason_code TEXT,
            last_success_at TEXT,
            last_attempt_at TEXT,
            attribution_profile TEXT NOT NULL DEFAULT 'unknown',
            attribution_status TEXT NOT NULL DEFAULT 'unresolved'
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
            evidence_hash TEXT NOT NULL,
            attribution_profile TEXT NOT NULL DEFAULT 'unknown',
            attribution_status TEXT NOT NULL DEFAULT 'unresolved'
        );

        CREATE INDEX IF NOT EXISTS idx_v2_checkpoints_subject_time
        ON v2_checkpoints(checkpoint_type, subject, observed_at DESC, id DESC);
        ",
    )?;

    let schema_meta: (i64, Option<i64>, Option<i64>) = transaction.query_row(
        "SELECT COUNT(*), MIN(version), MAX(version) FROM v2_schema_version",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;

    match schema_meta {
        (0, _, _) => {
            transaction.execute(
                "INSERT INTO v2_schema_version (version) VALUES (?)",
                params![V2_EXTENSION_SCHEMA_VERSION],
            )?;
        }
        (count, _, _) if count != 1 => {
            return Err(StorageError::Invalid(
                "v2_schema_version table must contain exactly one row",
            ));
        }
        (1, Some(min_v), Some(max_v)) if min_v <= 0 || max_v <= 0 => {
            return Err(StorageError::Invalid(
                "V2 extension schema version must be a positive integer",
            ));
        }
        (1, _, Some(current)) if current > V2_EXTENSION_SCHEMA_VERSION => {
            return Err(StorageError::Invalid(
                "V2 extension schema is newer than supported",
            ));
        }
        (1, _, Some(current)) if current < V2_EXTENSION_SCHEMA_VERSION => {
            if current < 3 {
                if !table_has_column(&transaction, "v2_collector_coverage", "last_success_at")? {
                    transaction.execute(
                        "ALTER TABLE v2_collector_coverage ADD COLUMN last_success_at TEXT",
                        [],
                    )?;
                }
                if !table_has_column(&transaction, "v2_collector_coverage", "last_attempt_at")? {
                    transaction.execute(
                        "ALTER TABLE v2_collector_coverage ADD COLUMN last_attempt_at TEXT",
                        [],
                    )?;
                }
                transaction.execute(
                    "UPDATE v2_collector_coverage SET
                        last_attempt_at = observed_at,
                        last_success_at = CASE WHEN coverage_status = 'healthy' THEN observed_at ELSE NULL END
                     WHERE last_attempt_at IS NULL",
                    [],
                )?;
                if !table_has_column(&transaction, "v2_states", "first_observed_at")? {
                    transaction.execute(
                        "ALTER TABLE v2_states ADD COLUMN first_observed_at TEXT",
                        [],
                    )?;
                }
                if !table_has_column(&transaction, "v2_states", "last_changed_at")? {
                    transaction
                        .execute("ALTER TABLE v2_states ADD COLUMN last_changed_at TEXT", [])?;
                }
                if !table_has_column(&transaction, "v2_states", "last_verified_at")? {
                    transaction
                        .execute("ALTER TABLE v2_states ADD COLUMN last_verified_at TEXT", [])?;
                }
                transaction.execute(
                    "UPDATE v2_states SET
                        first_observed_at = observed_at,
                        last_changed_at = observed_at,
                        last_verified_at = observed_at
                     WHERE first_observed_at IS NULL",
                    [],
                )?;
            }
            if current < 4 {
                migrate_v2_to_schema4(&transaction)?;
            }
            transaction.execute(
                "UPDATE v2_schema_version SET version = ?",
                params![V2_EXTENSION_SCHEMA_VERSION],
            )?;
        }
        (1, _, Some(_)) => {}
        _ => {
            return Err(StorageError::Invalid(
                "V2 extension schema version is malformed",
            ));
        }
    }

    transaction.commit()?;
    Ok(())
}

fn ensure_v2_attribution_columns(connection: &Connection, table: &str) -> Result<(), StorageError> {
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

fn migrate_v2_to_schema4(connection: &Connection) -> Result<(), StorageError> {
    ensure_v2_attribution_columns(connection, "v2_events")?;
    ensure_v2_attribution_columns(connection, "v2_states")?;
    ensure_v2_attribution_columns(connection, "v2_collector_coverage")?;
    ensure_v2_attribution_columns(connection, "v2_checkpoints")?;

    let mut stmt = connection.prepare("SELECT id, event_type, category, source FROM v2_events")?;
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
        let attr = classify_v2_event(&event_type, &category, &source);
        connection.execute(
            "UPDATE v2_events SET attribution_profile = ?, attribution_status = ? WHERE id = ?",
            params![attr.profile_str(), attr.status_str(), id],
        )?;
    }

    let mut stmt = connection.prepare("SELECT state_type, subject FROM v2_states")?;
    let state_rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (state_type, subject) in state_rows {
        let attr = classify_v2_state(&state_type);
        connection.execute(
            "UPDATE v2_states SET attribution_profile = ?, attribution_status = ? WHERE state_type = ? AND subject = ?",
            params![attr.profile_str(), attr.status_str(), state_type, subject],
        )?;
    }

    let mut stmt = connection.prepare("SELECT collector_id FROM v2_collector_coverage")?;
    let cov_rows = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for collector_id in cov_rows {
        let attr = classify_v2_coverage(&collector_id);
        connection.execute(
            "UPDATE v2_collector_coverage SET attribution_profile = ?, attribution_status = ? WHERE collector_id = ?",
            params![attr.profile_str(), attr.status_str(), collector_id],
        )?;
    }

    let mut stmt = connection.prepare("SELECT id, checkpoint_type FROM v2_checkpoints")?;
    let cp_rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, cp_type) in cp_rows {
        let attr = classify_v2_checkpoint(&cp_type);
        connection.execute(
            "UPDATE v2_checkpoints SET attribution_profile = ?, attribution_status = ? WHERE id = ?",
            params![attr.profile_str(), attr.status_str(), id],
        )?;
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

pub fn visible_v2_revision(
    database_path: &Path,
    enabled_profiles: &[Profile],
) -> Result<i64, StorageError> {
    visible_v2_revision_through(database_path, enabled_profiles, i64::MAX)
}

pub(crate) fn visible_v2_revision_through(
    database_path: &Path,
    enabled_profiles: &[Profile],
    through: i64,
) -> Result<i64, StorageError> {
    if enabled_profiles.is_empty() {
        return Ok(0);
    }
    let connection = open_database_read_only(database_path)?;
    let has_table: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_events')",
        [],
        |row| row.get(0),
    )?;
    if !has_table {
        return Ok(0);
    }
    let has_attr = table_has_column(&connection, "v2_events", "attribution_status")?;
    let mut statement = if has_attr {
        connection.prepare(
            "
            SELECT id, event_type, category, source, attribution_profile, attribution_status
            FROM v2_events
            WHERE id <= ?1
            ORDER BY id DESC
            ",
        )?
    } else {
        connection.prepare(
            "
            SELECT id, event_type, category, source
            FROM v2_events
            WHERE id <= ?1
            ORDER BY id DESC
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
            classify_v2_event(&et, &cat, &src)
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
    write_v2_state_conn(connection, state_type, subject, observed_at, state, true)
}

/// Refresh a payload after the observation layer has determined that only
/// ignored dynamic fields changed. Do not advance the semantic change clock.
pub(crate) fn refresh_v2_state_conn(
    connection: &Connection,
    state_type: &str,
    subject: &str,
    observed_at: &str,
    state: &Value,
) -> Result<(), StorageError> {
    write_v2_state_conn(connection, state_type, subject, observed_at, state, false)
}

fn write_v2_state_conn(
    connection: &Connection,
    state_type: &str,
    subject: &str,
    observed_at: &str,
    state: &Value,
    semantic_change: bool,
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
    let attr = classify_v2_state(state_type);
    connection.execute(
        "
        INSERT INTO v2_states (
            state_type, subject, observed_at, state_json, state_hash,
            first_observed_at, last_changed_at, last_verified_at,
            attribution_profile, attribution_status
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(state_type, subject) DO UPDATE SET
            observed_at = excluded.observed_at,
            state_json = excluded.state_json,
            state_hash = excluded.state_hash,
            last_changed_at = CASE WHEN ? THEN excluded.last_changed_at
                                   ELSE v2_states.last_changed_at END,
            last_verified_at = excluded.last_verified_at,
            attribution_profile = excluded.attribution_profile,
            attribution_status = excluded.attribution_status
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
            attr.profile_str(),
            attr.status_str(),
            semantic_change,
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
    let has_attr = table_has_column(&connection, "v2_states", "attribution_status")?;
    let sql = if has_attr {
        "
        SELECT state_type, subject, observed_at, state_json,
               first_observed_at, last_changed_at, last_verified_at,
               attribution_profile, attribution_status
        FROM v2_states
        WHERE state_type = ?
        ORDER BY subject ASC
        "
    } else {
        "
        SELECT state_type, subject, observed_at, state_json,
               first_observed_at, last_changed_at, last_verified_at
        FROM v2_states
        WHERE state_type = ?
        ORDER BY subject ASC
        "
    };
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(params![state_type], |row| {
        decode_v2_state_row(row, has_attr)
    })?;

    let mut result = Vec::new();
    for row in rows {
        result.push(row?);
    }
    Ok(result)
}

pub fn list_all_v2_states(database_path: &Path) -> Result<Vec<V2StateRecord>, StorageError> {
    list_all_v2_states_projection(database_path, false, None, None)
}

/// Ordinary projection; never use for collector comparisons or historical inspection.
pub fn list_ordinary_v2_states(database_path: &Path) -> Result<Vec<V2StateRecord>, StorageError> {
    list_all_v2_states_projection(database_path, true, None, None)
}

pub(crate) fn list_ordinary_v2_states_for_domains(
    database_path: &Path,
    allow_state_type: &dyn Fn(&str) -> bool,
) -> Result<Vec<V2StateRecord>, StorageError> {
    list_all_v2_states_projection(database_path, true, None, Some(allow_state_type))
}

fn list_all_v2_states_projection(
    database_path: &Path,
    ordinary: bool,
    profiles: Option<&[Profile]>,
    allow_state_type: Option<&dyn Fn(&str) -> bool>,
) -> Result<Vec<V2StateRecord>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let has_attr = table_has_column(&connection, "v2_states", "attribution_status")?;
    let first_col = if table_has_column(&connection, "v2_states", "first_observed_at")? {
        "first_observed_at"
    } else {
        "NULL"
    };
    let changed_col = if table_has_column(&connection, "v2_states", "last_changed_at")? {
        "last_changed_at"
    } else {
        "NULL"
    };
    let verified_col = if table_has_column(&connection, "v2_states", "last_verified_at")? {
        "last_verified_at"
    } else {
        "NULL"
    };
    let sql = if has_attr {
        format!(
            "
            SELECT state_type, subject, observed_at, state_json,
                   {first_col}, {changed_col}, {verified_col},
                   attribution_profile, attribution_status
            FROM v2_states
            ORDER BY state_type ASC, subject ASC
            "
        )
    } else {
        format!(
            "
            SELECT state_type, subject, observed_at, state_json,
                   {first_col}, {changed_col}, {verified_col}
            FROM v2_states
            ORDER BY state_type ASC, subject ASC
            "
        )
    };
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([], |row| {
        let state_type: String = row.get(0)?;
        if let Some(predicate) = allow_state_type {
            if !predicate(&state_type) {
                return Ok(None);
            }
        }
        if let Some(profiles) = profiles {
            let classified = classify_v2_state(&state_type);
            let attr = if has_attr {
                let p: Option<String> = row.get(7)?;
                let s: Option<String> = row.get(8)?;
                Attribution::from_db_fields(p.as_deref(), s.as_deref())
            } else {
                classified
            };
            if !attr.is_visible_in_ordinary_view(profiles)
                || attr != classified
                || !crate::profile::is_state_authorized(profiles, &state_type)
            {
                return Ok(None);
            }
        }
        decode_v2_state_row_projection(row, has_attr, ordinary).map(Some)
    })?;

    let mut result = Vec::new();
    for row in rows {
        if let Some(row) = row? {
            result.push(row);
        }
    }
    Ok(result)
}

fn decode_v2_state_row(row: &rusqlite::Row<'_>, has_attr: bool) -> rusqlite::Result<V2StateRecord> {
    decode_v2_state_row_projection(row, has_attr, false)
}

fn decode_v2_state_row_projection(
    row: &rusqlite::Row<'_>,
    has_attr: bool,
    ordinary: bool,
) -> rusqlite::Result<V2StateRecord> {
    let state_type: String = row.get(0)?;
    let observed_at: String = row.get(2)?;
    let first_observed_at: Option<String> = row.get(4).unwrap_or(None);
    let last_changed_at: Option<String> = row.get(5).unwrap_or(None);
    let last_verified_at: Option<String> = row.get(6).unwrap_or(None);
    let state = if ordinary && state_type == crate::environment_projection::SESSION_STATE_TYPE {
        crate::environment_projection::unavailable_session_state()
    } else {
        let state_json: String = row.get(3)?;
        serde_json::from_str(&state_json).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
        })?
    };
    // Ordinary consumers share one projection; canonical/history readers keep
    // the exact stored JSON for comparison and provenance validation.
    let state = if ordinary {
        crate::environment_projection::project_state(&state_type, state)
    } else {
        state
    };
    let attribution = if has_attr {
        let p: Option<String> = row.get(7)?;
        let s: Option<String> = row.get(8)?;
        Attribution::from_db_fields(p.as_deref(), s.as_deref())
    } else {
        classify_v2_state(&state_type)
    };
    let hardware_qualified = crate::hardware_observation::is_hardware(&state_type)
        && state.get("hardware_observation").is_some()
        || state_type == "developer-toolchain-project-request"
            && state.get("runtime_relationship").is_some();
    Ok(V2StateRecord {
        state_type,
        subject: row.get(1)?,
        observed_at: observed_at.clone(),
        state,
        first_observed_at: first_observed_at.or_else(|| Some(observed_at.clone())),
        last_changed_at: last_changed_at.or_else(|| Some(observed_at.clone())),
        last_verified_at: if hardware_qualified {
            last_verified_at
        } else {
            last_verified_at.or(Some(observed_at))
        },
        attribution,
    })
}

/// Coverage for ordinary outputs; stored coverage remains available to historical readers.
pub fn list_ordinary_v2_coverage(
    database_path: &Path,
) -> Result<Vec<V2CoverageRecord>, StorageError> {
    Ok(list_v2_coverage(database_path)?
        .into_iter()
        .map(crate::environment_projection::project_coverage)
        .collect())
}

fn list_ordinary_v2_coverage_with_profiles(
    database_path: &Path,
    profiles: &[Profile],
) -> Result<Vec<V2CoverageRecord>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let has_attr = table_has_column(&connection, "v2_collector_coverage", "attribution_status")?;
    let has_last_success =
        table_has_column(&connection, "v2_collector_coverage", "last_success_at")?;
    let has_last_attempt =
        table_has_column(&connection, "v2_collector_coverage", "last_attempt_at")?;
    let meta_sql = if has_attr {
        "SELECT collector_id, attribution_profile, attribution_status
         FROM v2_collector_coverage
         ORDER BY collector_id ASC"
    } else {
        "SELECT collector_id
         FROM v2_collector_coverage
         ORDER BY collector_id ASC"
    };
    let mut meta_stmt = connection.prepare(meta_sql)?;
    let mut meta_rows = meta_stmt.query([])?;
    let last_success_col = if has_last_success {
        "last_success_at"
    } else {
        "NULL"
    };
    let last_attempt_col = if has_last_attempt {
        "last_attempt_at"
    } else {
        "NULL"
    };
    let payload_sql = format!(
        "SELECT coverage_status, observed_at, reason_code, {last_success_col}, {last_attempt_col}
         FROM v2_collector_coverage
         WHERE collector_id = ?1"
    );
    let mut payload_stmt = connection.prepare(&payload_sql)?;
    let mut result = Vec::new();
    while let Some(row) = meta_rows.next()? {
        let collector_id: String = row.get(0)?;
        let classified = classify_v2_coverage(&collector_id);
        let attribution = if has_attr {
            let p: Option<String> = row.get(1)?;
            let s: Option<String> = row.get(2)?;
            Attribution::from_db_fields(p.as_deref(), s.as_deref())
        } else {
            classified
        };
        if !attribution.is_visible_in_ordinary_view(profiles)
            || attribution != classified
            || !crate::profile::is_collector_authorized(profiles, &collector_id)
        {
            continue;
        }
        let record = payload_stmt.query_row(params![&collector_id], |payload| {
            let observed_at: String = payload.get(1)?;
            let last_attempt_at: Option<String> = payload.get(4)?;
            Ok(crate::environment_projection::project_coverage(
                V2CoverageRecord {
                    collector_id: collector_id.clone(),
                    coverage_status: payload.get(0)?,
                    observed_at: observed_at.clone(),
                    reason_code: payload.get(2)?,
                    last_success_at: payload.get(3)?,
                    last_attempt_at: last_attempt_at.or(Some(observed_at)),
                    attribution,
                },
            ))
        })?;
        result.push(record);
    }
    Ok(result)
}

pub fn list_v2_coverage(database_path: &Path) -> Result<Vec<V2CoverageRecord>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let has_attr = table_has_column(&connection, "v2_collector_coverage", "attribution_status")?;
    let sql = if has_attr {
        "
        SELECT collector_id, coverage_status, observed_at, reason_code,
               last_success_at, last_attempt_at,
               attribution_profile, attribution_status
        FROM v2_collector_coverage
        ORDER BY collector_id ASC
        "
    } else {
        "
        SELECT collector_id, coverage_status, observed_at, reason_code,
               last_success_at, last_attempt_at
        FROM v2_collector_coverage
        ORDER BY collector_id ASC
        "
    };
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |row| {
        let collector_id: String = row.get(0)?;
        let observed_at: String = row.get(2)?;
        let last_attempt_at: Option<String> = row.get(5).unwrap_or(None);
        let attribution = if has_attr {
            let p: Option<String> = row.get(6)?;
            let s: Option<String> = row.get(7)?;
            Attribution::from_db_fields(p.as_deref(), s.as_deref())
        } else {
            classify_v2_coverage(&collector_id)
        };
        Ok(V2CoverageRecord {
            collector_id,
            coverage_status: row.get(1)?,
            observed_at: observed_at.clone(),
            reason_code: row.get(3)?,
            last_success_at: row.get(4)?,
            last_attempt_at: last_attempt_at.or(Some(observed_at)),
            attribution,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

/// Scoped ordinary V2 records for the future evidence interface. Session environment
/// values are projected unavailable; canonical storage readers remain raw. Nullable clocks
/// are the stored values, not compatibility fallbacks or proof of provenance.
#[derive(Debug, Clone, PartialEq)]
pub struct V2EvidenceRecords {
    pub states: Vec<V2StateRecord>,
    pub coverage: Vec<V2CoverageRecord>,
}

pub(crate) fn scoped_v2_coverage(
    database_path: &Path,
    profiles: &[Profile],
) -> Result<Vec<V2CoverageRecord>, StorageError> {
    let mut connection = open_database_read_only(database_path)?;
    let transaction = connection.transaction()?;
    let schema: (i64, Option<i64>) = transaction.query_row(
        "SELECT COUNT(*), MAX(version) FROM v2_schema_version",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if schema.0 == 1 && matches!(schema.1, Some(1..=3)) {
        drop(transaction);
        drop(connection);
        return list_ordinary_v2_coverage_with_profiles(database_path, profiles);
    }
    if schema != (1, Some(V2_EXTENSION_SCHEMA_VERSION)) {
        return Err(StorageError::Invalid("unsupported raw V2 evidence schema"));
    }
    let scope = serde_json::to_string(&profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>())?;
    let mut bytes = 0;
    let coverage = read_scoped_v2_coverage_tx(&transaction, profiles, &scope, &mut bytes)?;
    transaction.commit()?;
    Ok(coverage)
}

/// Existing projection compatibility: current schemas use the bounded scoped
/// transaction; legacy read-only schemas keep their clocks and filter metadata
/// before decoding JSON, without migration or hidden-payload interference.
pub(crate) fn scoped_projection_records(
    database_path: &Path,
    profiles: &[Profile],
) -> Result<V2EvidenceRecords, StorageError> {
    scoped_projection_records_filtered(database_path, profiles, None)
}

pub(crate) fn scoped_projection_records_filtered(
    database_path: &Path,
    profiles: &[Profile],
    allow_state_type: Option<&dyn Fn(&str) -> bool>,
) -> Result<V2EvidenceRecords, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let schema: (i64, Option<i64>) = connection.query_row(
        "SELECT COUNT(*), MAX(version) FROM v2_schema_version",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if schema.0 == 1 && matches!(schema.1, Some(1..=3)) {
        let states =
            list_all_v2_states_projection(database_path, true, Some(profiles), allow_state_type)?;
        let coverage = list_ordinary_v2_coverage_with_profiles(database_path, profiles)?;
        Ok(V2EvidenceRecords { states, coverage })
    } else {
        read_scoped_v2_evidence_filtered(database_path, profiles, allow_state_type)
    }
}

/// Narrow projection extension: authorize/filter headers, select per collection,
/// then acquire selected payloads. Lookahead and excluded projects never decode JSON.
pub(crate) fn scoped_projection_records_bounded(
    database_path: &Path,
    profiles: &[Profile],
    allow_state_type: Option<&dyn Fn(&str) -> bool>,
    limit: Option<usize>,
    selected_projects: Option<&std::collections::BTreeSet<String>>,
) -> Result<(V2EvidenceRecords, std::collections::BTreeSet<String>), StorageError> {
    scoped_projection_records_selected(
        database_path,
        profiles,
        allow_state_type,
        limit,
        selected_projects,
        false,
    )
}

pub(crate) fn project_context_records(
    database_path: &Path,
    profiles: &[Profile],
    project: &str,
) -> Result<(V2EvidenceRecords, std::collections::BTreeSet<String>), StorageError> {
    let selected = std::collections::BTreeSet::from([project.to_owned()]);
    let allowed = |kind: &str| {
        matches!(
            kind,
            "developer-descriptors"
                | "developer-toolchain-project-request"
                | "core-os"
                | "core-hardware"
                | "core-graphics"
        )
    };
    scoped_projection_records_selected(
        database_path,
        profiles,
        Some(&allowed),
        Some(2),
        Some(&selected),
        true,
    )
}

fn scoped_projection_records_selected(
    database_path: &Path,
    profiles: &[Profile],
    allow_state_type: Option<&dyn Fn(&str) -> bool>,
    limit: Option<usize>,
    selected_projects: Option<&std::collections::BTreeSet<String>>,
    context: bool,
) -> Result<(V2EvidenceRecords, std::collections::BTreeSet<String>), StorageError> {
    let mut connection = open_database_read_only(database_path)?;
    let transaction = connection.transaction()?;
    let schema: (i64, Option<i64>) = transaction.query_row(
        "SELECT COUNT(*),MAX(version) FROM v2_schema_version",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let legacy = schema.0 == 1 && matches!(schema.1, Some(1..=3));
    if context && legacy {
        return Err(StorageError::Invalid("context requires current V2 schema"));
    }
    if !legacy && schema != (1, Some(V2_EXTENSION_SCHEMA_VERSION)) {
        return Err(StorageError::Invalid("unsupported raw V2 evidence schema"));
    }
    let has_attr = table_has_column(&transaction, "v2_states", "attribution_status")?;
    let scope = serde_json::to_string(&profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>())?;
    let mut bytes = 0;
    let mut truncated = std::collections::BTreeSet::new();
    let states = {
        let sql = if has_attr {
            "SELECT state_type,subject,attribution_profile,attribution_status FROM v2_states
             WHERE attribution_status='resolved' AND attribution_profile IN (SELECT value FROM json_each(?1)) ORDER BY state_type,subject"
        } else {
            "SELECT state_type,subject FROM v2_states ORDER BY state_type,subject"
        };
        let mut metadata = transaction.prepare(sql)?;
        let mut rows = if has_attr {
            metadata.query([&scope])?
        } else {
            metadata.query([])?
        };
        let attr_fields = if has_attr {
            "attribution_profile,attribution_status"
        } else {
            "NULL,NULL"
        };
        let mut payload=transaction.prepare(&format!("SELECT state_type,subject,observed_at,state_json,
            first_observed_at,last_changed_at,last_verified_at,{attr_fields} FROM v2_states WHERE state_type=?1 AND subject=?2"))?;
        let mut result = Vec::new();
        let mut counts = std::collections::BTreeMap::<String, usize>::new();
        while let Some(row) = rows.next()? {
            let state_type: String = row.get(0)?;
            let classified = classify_v2_state(&state_type);
            let attribution = if has_attr {
                let profile: Option<String> = row.get(2)?;
                let status: Option<String> = row.get(3)?;
                Attribution::from_db_fields(profile.as_deref(), status.as_deref())
            } else {
                classified
            };
            if attribution != classified
                || !attribution.is_visible_in_ordinary_view(profiles)
                || !crate::profile::is_state_authorized(profiles, &state_type)
                || allow_state_type.is_some_and(|p| !p(&state_type))
            {
                continue;
            }
            let subject: String = row.get(1)?;
            if context && attribution.profile == Some(Profile::Developer) {
                let association = crate::storage::projection_project_id(
                    &transaction,
                    "v2_states",
                    &state_type,
                    &subject,
                )?;
                if !association
                    .as_ref()
                    .is_some_and(|p| selected_projects.is_some_and(|projects| projects.contains(p)))
                {
                    continue;
                }
            }
            if limit.is_some_and(|n| counts.get(&state_type).copied().unwrap_or(0) >= n) {
                truncated.insert(state_type);
                continue;
            }
            if let Some(projects) =
                selected_projects.filter(|_| attribution.profile == Some(Profile::Developer))
            {
                if let Some(project) = crate::storage::projection_project_id(
                    &transaction,
                    "v2_states",
                    &state_type,
                    &subject,
                )? {
                    if !projects.contains(&project) {
                        truncated.insert(state_type);
                        continue;
                    }
                }
            }
            if !legacy && result.len() >= crate::v2_protocol::MAX_V2_RECORDS_PER_COLLECTOR {
                return Err(StorageError::Invalid(
                    "raw V2 evidence state limit exceeded",
                ));
            }
            let mut selected = payload.query(params![&state_type, &subject])?;
            let row = selected.next()?.ok_or(StorageError::Invalid(
                "selected projection state unavailable",
            ))?;
            let record = if legacy {
                decode_v2_state_row_projection(row, has_attr, true)?
            } else {
                if context
                    && row
                        .get_ref(3)?
                        .as_str()
                        .map_err(|_| StorageError::Invalid("invalid context payload type"))?
                        .len()
                        > 131072
                {
                    return Err(StorageError::Invalid("context state byte limit exceeded"));
                }
                count_raw_evidence_bytes(row, 9, &mut bytes)?;
                if context && bytes > 1024 * 1024 {
                    return Err(StorageError::Invalid(
                        "context aggregate byte limit exceeded",
                    ));
                }
                let state = if state_type == crate::environment_projection::SESSION_STATE_TYPE {
                    crate::environment_projection::unavailable_session_state()
                } else {
                    serde_json::from_str(&row.get::<_, String>(3)?)?
                };
                V2StateRecord {
                    state_type: state_type.clone(),
                    subject,
                    observed_at: row.get(2)?,
                    state,
                    first_observed_at: row.get(4)?,
                    last_changed_at: row.get(5)?,
                    last_verified_at: row.get(6)?,
                    attribution,
                }
            };
            *counts.entry(state_type).or_default() += 1;
            result.push(record);
        }
        result
    };
    let coverage = if context {
        Vec::new()
    } else if legacy {
        list_ordinary_v2_coverage_with_profiles(database_path, profiles)?
    } else {
        read_scoped_v2_coverage_tx(&transaction, profiles, &scope, &mut bytes)?
    };
    transaction.commit()?;
    Ok((V2EvidenceRecords { states, coverage }, truncated))
}

/// Read an already-authorized ordinary scope in one read-only transaction.
/// The caller must establish and revalidate current policy before exposure.
/// This is not a CLI, historical-access mode, or a migration entry point.
/// Older schemas remain available through existing compatibility readers.
pub fn read_scoped_v2_evidence(
    database_path: &Path,
    profiles: &[Profile],
) -> Result<V2EvidenceRecords, StorageError> {
    read_scoped_v2_evidence_filtered(database_path, profiles, None)
}

fn read_scoped_v2_evidence_filtered(
    database_path: &Path,
    profiles: &[Profile],
    allow_state_type: Option<&dyn Fn(&str) -> bool>,
) -> Result<V2EvidenceRecords, StorageError> {
    let mut connection = open_database_read_only(database_path)?;
    let transaction = connection.transaction()?;
    let schema: (i64, Option<i64>) = transaction.query_row(
        "SELECT COUNT(*), MAX(version) FROM v2_schema_version",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if schema != (1, Some(V2_EXTENSION_SCHEMA_VERSION)) {
        return Err(StorageError::Invalid("unsupported raw V2 evidence schema"));
    }
    let scope = serde_json::to_string(&profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>())?;
    let mut bytes = 0;
    let states = {
        let mut statement = transaction.prepare(
            "SELECT state_type, subject, observed_at, state_json,
                    first_observed_at, last_changed_at, last_verified_at,
                    attribution_profile, attribution_status
             FROM v2_states
             WHERE attribution_status = 'resolved'
               AND attribution_profile IN (SELECT value FROM json_each(?))
             ORDER BY state_type, subject",
        )?;
        let mut rows = statement.query(params![&scope])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            let state_type: String = row.get(0)?;
            if let Some(predicate) = allow_state_type {
                if !predicate(&state_type) {
                    continue;
                }
            }
            let profile: String = row.get(7)?;
            let attribution = Attribution::from_db_fields(Some(&profile), Some("resolved"));
            // Do not parse a payload whose stored attribution disagrees with
            // its registered domain, even when the stored profile is enabled.
            if !attribution.is_visible_in_ordinary_view(profiles)
                || classify_v2_state(&state_type) != attribution
                || !crate::profile::is_state_authorized(profiles, &state_type)
            {
                continue;
            }
            if result.len() >= crate::v2_protocol::MAX_V2_RECORDS_PER_COLLECTOR {
                return Err(StorageError::Invalid(
                    "raw V2 evidence state limit exceeded",
                ));
            }
            count_raw_evidence_bytes(row, 9, &mut bytes)?;
            let state = if state_type == crate::environment_projection::SESSION_STATE_TYPE {
                crate::environment_projection::unavailable_session_state()
            } else {
                let state_json: String = row.get(3)?;
                serde_json::from_str(&state_json)?
            };
            result.push(V2StateRecord {
                state_type,
                subject: row.get(1)?,
                observed_at: row.get(2)?,
                state,
                first_observed_at: row.get(4)?,
                last_changed_at: row.get(5)?,
                last_verified_at: row.get(6)?,
                attribution,
            });
        }
        result
    };
    let coverage = read_scoped_v2_coverage_tx(&transaction, profiles, &scope, &mut bytes)?;
    transaction.commit()?;
    Ok(V2EvidenceRecords { states, coverage })
}

fn read_scoped_v2_coverage_tx(
    transaction: &rusqlite::Transaction<'_>,
    profiles: &[Profile],
    scope: &str,
    bytes: &mut usize,
) -> Result<Vec<V2CoverageRecord>, StorageError> {
    let mut statement = transaction.prepare(
        "SELECT collector_id, coverage_status, observed_at, reason_code,
                last_success_at, last_attempt_at, attribution_profile, attribution_status
         FROM v2_collector_coverage
         WHERE attribution_status = 'resolved'
           AND attribution_profile IN (SELECT value FROM json_each(?))
         ORDER BY collector_id",
    )?;
    let mut rows = statement.query(params![scope])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let collector_id: String = row.get(0)?;
        let profile: String = row.get(6)?;
        let attribution = Attribution::from_db_fields(Some(&profile), Some("resolved"));
        if !attribution.is_visible_in_ordinary_view(profiles)
            || classify_v2_coverage(&collector_id) != attribution
            || !crate::profile::is_collector_authorized(profiles, &collector_id)
        {
            continue;
        }
        if result.len() >= crate::v2_protocol::MAX_V2_COLLECTORS {
            return Err(StorageError::Invalid(
                "raw V2 evidence coverage limit exceeded",
            ));
        }
        count_raw_evidence_bytes(row, 8, bytes)?;
        result.push(crate::environment_projection::project_coverage(
            V2CoverageRecord {
                collector_id,
                coverage_status: row.get(1)?,
                observed_at: row.get(2)?,
                reason_code: row.get(3)?,
                last_success_at: row.get(4)?,
                last_attempt_at: row.get(5)?,
                attribution,
            },
        ));
    }
    Ok(result)
}

// Bound visible input text before allocating or decoding its payload. The
// eventual wire serializer must separately bound its complete output size.
fn count_raw_evidence_bytes(
    row: &rusqlite::Row<'_>,
    columns: usize,
    total: &mut usize,
) -> Result<(), StorageError> {
    for column in 0..columns {
        match row.get_ref(column)? {
            rusqlite::types::ValueRef::Null => {}
            rusqlite::types::ValueRef::Text(text) => {
                *total = total.saturating_add(text.len());
                if *total > crate::v2_protocol::MAX_V2_SNAPSHOT_BYTES {
                    return Err(StorageError::Invalid("raw V2 evidence byte limit exceeded"));
                }
            }
            _ => return Err(StorageError::Invalid("invalid raw V2 evidence field type")),
        }
    }
    Ok(())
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
    let attr = classify_v2_event(event.event_type, event.category, event.source);
    let row: Option<i64> = connection
        .query_row(
            "
            INSERT INTO v2_events (
                occurred_at, recorded_at, event_type, category, subject,
                source, confidence, before_state, after_state, details, event_key,
                attribution_profile, attribution_status
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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

    let attr = classify_v2_coverage(collector_id);
    connection.execute(
        "
        INSERT INTO v2_collector_coverage (
            collector_id, coverage_status, observed_at, reason_code, last_success_at, last_attempt_at,
            attribution_profile, attribution_status
        ) VALUES (?, ?, ?, ?, CASE WHEN ? = 'healthy' THEN ? ELSE NULL END, ?, ?, ?)
        ON CONFLICT(collector_id) DO UPDATE SET
            coverage_status = excluded.coverage_status,
            observed_at = excluded.observed_at,
            reason_code = excluded.reason_code,
            last_attempt_at = excluded.last_attempt_at,
            last_success_at = CASE
                WHEN excluded.coverage_status = 'healthy' THEN excluded.observed_at
                ELSE v2_collector_coverage.last_success_at
            END,
            attribution_profile = excluded.attribution_profile,
            attribution_status = excluded.attribution_status
        ",
        params![
            collector_id,
            coverage_status,
            observed_at,
            reason_code,
            coverage_status,
            observed_at,
            observed_at,
            attr.profile_str(),
            attr.status_str(),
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
    fn raw_evidence_preserves_null_clocks_and_excludes_hidden_payloads() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();
        let stamp = "2026-09-20T20:00:00Z";
        put_v2_state(
            &database,
            "core-os",
            "system:os",
            stamp,
            &json!({"kernel_release": "synthetic"}),
        )
        .unwrap();
        put_v2_coverage(&database, "core-os", "healthy", stamp, None).unwrap();
        let connection = Connection::open(&database).unwrap();
        connection
            .execute_batch(
                "UPDATE v2_states SET first_observed_at = NULL, last_changed_at = NULL;
                 UPDATE v2_collector_coverage SET last_attempt_at = NULL;",
            )
            .unwrap();
        let before = read_scoped_v2_evidence(&database, &[Profile::Core]).unwrap();
        assert_eq!(before.states.len(), 1);
        assert_eq!(before.states[0].first_observed_at, None);
        assert_eq!(before.states[0].last_changed_at, None);
        assert_eq!(before.states[0].last_verified_at.as_deref(), Some(stamp));
        assert_eq!(before.coverage.len(), 1);
        assert_eq!(before.coverage[0].last_attempt_at, None);
        assert_eq!(before.coverage[0].last_success_at.as_deref(), Some(stamp));
        // Compatibility readers retain their existing fallback semantics.
        assert_eq!(
            list_all_v2_states(&database).unwrap()[0]
                .last_changed_at
                .as_deref(),
            Some(stamp)
        );
        assert_eq!(
            list_v2_coverage(&database).unwrap()[0]
                .last_attempt_at
                .as_deref(),
            Some(stamp)
        );
        // Invalid payloads outside scope must not be decoded or affect results.
        for (subject, profile, status) in [
            ("hidden", "developer", "resolved"),
            ("unresolved", "unknown", "unresolved"),
            ("mismatch", "core", "resolved"),
        ] {
            connection
                .execute(
                    "INSERT INTO v2_states (state_type, subject, observed_at, state_json,
                         state_hash, attribution_profile, attribution_status)
                     VALUES ('developer-descriptors', ?, ?, 'not-json', 'fixture', ?, ?)",
                    params![subject, stamp, profile, status],
                )
                .unwrap();
        }
        connection
            .execute(
                "INSERT INTO v2_collector_coverage (collector_id, coverage_status,
                     observed_at, attribution_profile, attribution_status)
                 VALUES ('developer-descriptors', 'healthy', ?, 'developer', 'resolved')",
                params![stamp],
            )
            .unwrap();
        assert_eq!(
            read_scoped_v2_evidence(&database, &[Profile::Core]).unwrap(),
            before
        );
        let empty = read_scoped_v2_evidence(&database, &[]).unwrap();
        assert!(empty.states.is_empty() && empty.coverage.is_empty());
        assert!(read_scoped_v2_evidence(&database, &[Profile::Developer]).is_err());
    }

    #[test]
    fn raw_evidence_rejects_missing_and_legacy_database_without_migration() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        assert!(read_scoped_v2_evidence(&database, &[Profile::Core]).is_err());
        assert!(!database.exists());
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();
        let connection = Connection::open(&database).unwrap();
        connection
            .execute("UPDATE v2_schema_version SET version = 3", [])
            .unwrap();
        let before = std::fs::read(&database).unwrap();
        assert!(read_scoped_v2_evidence(&database, &[Profile::Core]).is_err());
        assert_eq!(std::fs::read(&database).unwrap(), before);
    }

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
