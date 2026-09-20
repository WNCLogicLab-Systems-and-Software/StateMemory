use crate::storage::{
    event_id_for_key, make_event_key, record_event, NewEvent, StorageError,
};
use chrono::{DateTime, FixedOffset};
use serde_json::Value;
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportResult {
    pub considered: usize,
    pub imported: usize,
    pub duplicates: usize,
    pub filtered: usize,
}

#[derive(Debug)]
pub enum ImportError {
    Storage(StorageError),
    Invalid(&'static str),
    InvalidTimestamp(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
            Self::InvalidTimestamp(value) => write!(formatter, "invalid event timestamp: {value}"),
        }
    }
}

impl std::error::Error for ImportError {}

impl From<StorageError> for ImportError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

pub fn import_event_candidates(
    database_path: &Path,
    events: &[Value],
    recorded_at: &str,
    history_start: Option<&str>,
) -> Result<ImportResult, ImportError> {
    let boundary = history_start.map(parse_timestamp).transpose()?;
    let mut result = ImportResult {
        considered: 0,
        imported: 0,
        duplicates: 0,
        filtered: 0,
    };

    for event in events {
        result.considered += 1;
        let object = event
            .as_object()
            .ok_or(ImportError::Invalid("event candidate must be an object"))?;

        let occurred_at = required_text(object.get("occurred_at"), "missing occurred_at")?;
        let occurred = parse_timestamp(occurred_at)?;
        if boundary.as_ref().is_some_and(|boundary| occurred < *boundary) {
            result.filtered += 1;
            continue;
        }

        let event_type = required_text(object.get("event_type"), "missing event_type")?;
        let category = required_text(object.get("category"), "missing category")?;
        let subject = required_text(object.get("subject"), "missing subject")?;
        let source = required_text(object.get("source"), "missing source")?;
        let observation_type =
            required_text(object.get("observation_type"), "missing observation_type")?;
        let confidence = required_text(object.get("confidence"), "missing confidence")?;
        let before_state = optional_non_null(object.get("before_state"));
        let after_state = optional_non_null(object.get("after_state"));
        let details = optional_non_null(object.get("details"));

        let event_key = make_event_key(
            occurred_at,
            event_type,
            subject,
            source,
            before_state,
            after_state,
        )?;

        if event_id_for_key(database_path, &event_key)?.is_some() {
            result.duplicates += 1;
            continue;
        }

        record_event(
            database_path,
            NewEvent {
                occurred_at,
                recorded_at,
                event_type,
                category,
                subject,
                source,
                observation_type,
                confidence,
                before_state,
                after_state,
                details,
                event_key: Some(&event_key),
            },
        )?;
        result.imported += 1;
    }

    Ok(result)
}

fn required_text<'a>(
    value: Option<&'a Value>,
    error: &'static str,
) -> Result<&'a str, ImportError> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or(ImportError::Invalid(error))
}

fn optional_non_null(value: Option<&Value>) -> Option<&Value> {
    value.filter(|value| !value.is_null())
}

fn parse_timestamp(value: &str) -> Result<DateTime<FixedOffset>, ImportError> {
    DateTime::parse_from_rfc3339(value)
        .map_err(|_| ImportError::InvalidTimestamp(value.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apt_history::parse_apt_history;
    use crate::storage::{current_revision, initialize_database};
    use tempfile::tempdir;

    #[test]
    fn import_is_idempotent_by_deterministic_event_key() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let events = parse_apt_history(
            "Start-Date: 2026-08-18  18:33:00\n\
Commandline: apt install alpha\n\
Install: alpha:amd64 (1.2.3)\n\
End-Date: 2026-08-18  18:33:04\n",
            "-04:00",
        );

        let first = import_event_candidates(
            &database,
            &events,
            "2026-08-19T00:00:00-04:00",
            None,
        )
        .unwrap();
        let revision = current_revision(&database).unwrap();
        let second = import_event_candidates(
            &database,
            &events,
            "2026-08-19T00:01:00-04:00",
            None,
        )
        .unwrap();

        assert_eq!(first.imported, 1);
        assert_eq!(first.duplicates, 0);
        assert_eq!(second.imported, 0);
        assert_eq!(second.duplicates, 1);
        assert_eq!(current_revision(&database).unwrap(), revision);
    }

    #[test]
    fn history_boundary_filters_older_reconstructed_events() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let events = parse_apt_history(
            "Start-Date: 2026-08-18  18:33:00\n\
Commandline: apt install alpha\n\
Install: alpha:amd64 (1.2.3)\n\
End-Date: 2026-08-18  18:33:04\n",
            "-04:00",
        );

        let result = import_event_candidates(
            &database,
            &events,
            "2026-08-20T00:00:00-04:00",
            Some("2026-08-19T00:00:00-04:00"),
        )
        .unwrap();

        assert_eq!(result.considered, 1);
        assert_eq!(result.filtered, 1);
        assert_eq!(result.imported, 0);
    }
}
