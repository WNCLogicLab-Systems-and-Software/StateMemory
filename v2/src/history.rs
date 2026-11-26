use crate::storage::{open_database_read_only, StorageError};
use rusqlite::params;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEvent {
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
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistorySummary {
    pub total: usize,
    pub first_occurred_at: Option<String>,
    pub last_occurred_at: Option<String>,
    pub observation_types: BTreeMap<String, usize>,
    pub categories: BTreeMap<String, usize>,
    pub event_types: BTreeMap<String, usize>,
}

pub fn list_events(database_path: &Path, limit: usize) -> Result<Vec<HistoryEvent>, StorageError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT id, occurred_at, recorded_at, event_type, category, subject,
               source, observation_type, confidence, before_state, after_state, details
        FROM events
        ORDER BY occurred_at DESC, id DESC
        LIMIT ?
        ",
    )?;
    let rows = statement.query_map(params![limit as i64], decode_event_row)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

pub fn list_events_for_date(
    database_path: &Path,
    local_date: &str,
) -> Result<Vec<HistoryEvent>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT id, occurred_at, recorded_at, event_type, category, subject,
               source, observation_type, confidence, before_state, after_state, details
        FROM events
        WHERE substr(occurred_at, 1, 10) = ?
        ORDER BY occurred_at ASC, id ASC
        ",
    )?;
    let rows = statement.query_map(params![local_date], decode_event_row)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

pub fn list_events_by_types(
    database_path: &Path,
    event_types: &[String],
    limit: usize,
) -> Result<Vec<HistoryEvent>, StorageError> {
    if event_types.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }

    let placeholders = std::iter::repeat("?")
        .take(event_types.len())
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "
        SELECT id, occurred_at, recorded_at, event_type, category, subject,
               source, observation_type, confidence, before_state, after_state, details
        FROM events
        WHERE event_type IN ({placeholders})
        ORDER BY occurred_at DESC, id DESC
        LIMIT ?
        "
    );

    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(&sql)?;
    let mut values = event_types
        .iter()
        .map(|value| value as &dyn rusqlite::ToSql)
        .collect::<Vec<_>>();
    let limit_value = limit as i64;
    values.push(&limit_value);

    let rows = statement.query_map(values.as_slice(), decode_event_row)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::from)
}

pub fn summarize_history(database_path: &Path) -> Result<HistorySummary, StorageError> {
    summarize_history_with_profiles(database_path, None)
}

pub fn summarize_history_with_profiles(
    database_path: &Path,
    profiles: Option<&[crate::profile::Profile]>,
) -> Result<HistorySummary, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT occurred_at, event_type, category, observation_type
        FROM events
        ORDER BY occurred_at ASC, id ASC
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

    let mut total = 0_usize;
    let mut first = None;
    let mut last = None;
    let mut observation_types = BTreeMap::new();
    let mut categories = BTreeMap::new();
    let mut event_types = BTreeMap::new();

    for row in rows {
        let (occurred_at, event_type, category, observation_type) = row?;
        if let Some(profs) = profiles {
            if !crate::profile::is_state_authorized(profs, &observation_type)
                && !crate::profile::is_state_authorized(profs, &category)
            {
                continue;
            }
        }
        total += 1;
        if first.is_none() {
            first = Some(occurred_at.clone());
        }
        last = Some(occurred_at);
        *observation_types.entry(observation_type).or_insert(0) += 1;
        *categories.entry(category).or_insert(0) += 1;
        *event_types.entry(event_type).or_insert(0) += 1;
    }

    Ok(HistorySummary {
        total,
        first_occurred_at: first,
        last_occurred_at: last,
        observation_types,
        categories,
        event_types,
    })
}

pub fn summary_to_json(summary: &HistorySummary) -> Value {
    serde_json::json!({
        "total": summary.total,
        "first_occurred_at": summary.first_occurred_at,
        "last_occurred_at": summary.last_occurred_at,
        "observation_types": summary.observation_types,
        "categories": summary.categories,
        "event_types": summary.event_types,
    })
}

pub fn event_to_json(event: &HistoryEvent) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::Number(event.id.into()));
    object.insert(
        "occurred_at".to_owned(),
        Value::String(event.occurred_at.clone()),
    );
    object.insert(
        "recorded_at".to_owned(),
        Value::String(event.recorded_at.clone()),
    );
    object.insert(
        "event_type".to_owned(),
        Value::String(event.event_type.clone()),
    );
    object.insert("category".to_owned(), Value::String(event.category.clone()));
    object.insert("subject".to_owned(), Value::String(event.subject.clone()));
    object.insert("source".to_owned(), Value::String(event.source.clone()));
    object.insert(
        "observation_type".to_owned(),
        Value::String(event.observation_type.clone()),
    );
    object.insert(
        "confidence".to_owned(),
        Value::String(event.confidence.clone()),
    );
    object.insert(
        "before_state".to_owned(),
        event.before_state.clone().unwrap_or(Value::Null),
    );
    object.insert(
        "after_state".to_owned(),
        event.after_state.clone().unwrap_or(Value::Null),
    );
    object.insert(
        "details".to_owned(),
        event.details.clone().unwrap_or(Value::Null),
    );
    Value::Object(object)
}

fn decode_event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEvent> {
    let before_state: Option<String> = row.get(9)?;
    let after_state: Option<String> = row.get(10)?;
    let details: Option<String> = row.get(11)?;
    Ok(HistoryEvent {
        id: row.get(0)?,
        occurred_at: row.get(1)?,
        recorded_at: row.get(2)?,
        event_type: row.get(3)?,
        category: row.get(4)?,
        subject: row.get(5)?,
        source: row.get(6)?,
        observation_type: row.get(7)?,
        confidence: row.get(8)?,
        before_state: decode_optional_json(before_state)?,
        after_state: decode_optional_json(after_state)?,
        details: decode_optional_json(details)?,
    })
}

fn decode_optional_json(value: Option<String>) -> rusqlite::Result<Option<Value>> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{initialize_database, record_event, NewEvent};
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn list_events_returns_newest_first_with_decoded_state() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let installed = json!({"present": true, "version": "1.13.7"});
        record_event(
            &database,
            NewEvent {
                occurred_at: "2026-08-18T18:33:00-04:00",
                recorded_at: "2026-08-18T19:00:00-04:00",
                event_type: "software_installed",
                category: "software",
                subject: "Obsidian",
                source: "dpkg",
                observation_type: "reconstructed",
                confidence: "high",
                before_state: None,
                after_state: Some(&installed),
                details: None,
                event_key: None,
            },
        )
        .unwrap();

        let commit = json!({"commit": "687292f", "branch": "development"});
        record_event(
            &database,
            NewEvent {
                occurred_at: "2026-08-18T19:05:00-04:00",
                recorded_at: "2026-08-18T19:05:05-04:00",
                event_type: "project_commit",
                category: "project",
                subject: "logiclab-statememory",
                source: "git",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&commit),
                details: None,
                event_key: None,
            },
        )
        .unwrap();

        let events = list_events(&database, 10).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].subject, "logiclab-statememory");
        assert_eq!(events[0].after_state.as_ref(), Some(&commit));
        assert_eq!(events[1].subject, "Obsidian");
        assert_eq!(events[1].after_state.as_ref(), Some(&installed));
    }

    #[test]
    fn summary_matches_v1_aggregate_semantics() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        for (occurred_at, event_type, category, observation_type) in [
            (
                "2026-08-18T18:33:00-04:00",
                "software_installed",
                "software",
                "reconstructed",
            ),
            (
                "2026-08-18T19:05:00-04:00",
                "project_commit",
                "project",
                "observed",
            ),
        ] {
            record_event(
                &database,
                NewEvent {
                    occurred_at,
                    recorded_at: occurred_at,
                    event_type,
                    category,
                    subject: "subject",
                    source: "test",
                    observation_type,
                    confidence: "direct",
                    before_state: None,
                    after_state: None,
                    details: None,
                    event_key: None,
                },
            )
            .unwrap();
        }

        let summary = summarize_history(&database).unwrap();
        assert_eq!(summary.total, 2);
        assert_eq!(
            summary.first_occurred_at.as_deref(),
            Some("2026-08-18T18:33:00-04:00")
        );
        assert_eq!(
            summary.last_occurred_at.as_deref(),
            Some("2026-08-18T19:05:00-04:00")
        );
        assert_eq!(summary.categories["project"], 1);
        assert_eq!(summary.categories["software"], 1);
    }
}
