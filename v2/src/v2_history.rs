use crate::storage::{open_database_read_only, StorageError};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V2HistorySummary {
    pub total: usize,
    pub first_occurred_at: Option<String>,
    pub last_occurred_at: Option<String>,
    pub categories: BTreeMap<String, usize>,
    pub event_types: BTreeMap<String, usize>,
    pub sources: BTreeMap<String, usize>,
}

pub fn summarize_v2_history(database_path: &Path) -> Result<V2HistorySummary, StorageError> {
    summarize_v2_history_with_profiles(database_path, None)
}

pub fn summarize_v2_history_with_profiles(
    database_path: &Path,
    profiles: Option<&[crate::profile::Profile]>,
) -> Result<V2HistorySummary, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let has_events: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_events')",
        [],
        |row| row.get(0),
    )?;
    if !has_events {
        return Ok(V2HistorySummary {
            total: 0,
            first_occurred_at: None,
            last_occurred_at: None,
            categories: BTreeMap::new(),
            event_types: BTreeMap::new(),
            sources: BTreeMap::new(),
        });
    }

    let mut statement = connection.prepare(
        "
        SELECT occurred_at, event_type, category, source
        FROM v2_events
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
    let mut categories = BTreeMap::new();
    let mut event_types = BTreeMap::new();
    let mut sources = BTreeMap::new();

    for row in rows {
        let (occurred_at, event_type, category, source) = row?;
        if let Some(profs) = profiles {
            if !crate::profile::is_state_authorized(profs, &category)
                && !crate::profile::is_state_authorized(profs, &event_type)
            {
                continue;
            }
        }
        total += 1;
        if first.is_none() {
            first = Some(occurred_at.clone());
        }
        last = Some(occurred_at);
        *categories.entry(category).or_insert(0) += 1;
        *event_types.entry(event_type).or_insert(0) += 1;
        *sources.entry(source).or_insert(0) += 1;
    }

    Ok(V2HistorySummary {
        total,
        first_occurred_at: first,
        last_occurred_at: last,
        categories,
        event_types,
        sources,
    })
}

pub fn v2_history_summary_to_json(summary: &V2HistorySummary) -> Value {
    json!({
        "total": summary.total,
        "first_occurred_at": summary.first_occurred_at,
        "last_occurred_at": summary.last_occurred_at,
        "categories": summary.categories,
        "event_types": summary.event_types,
        "sources": summary.sources,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::initialize_database;
    use crate::v2_storage::{initialize_v2_extension, record_v2_event, NewV2Event};
    use rusqlite::Connection;
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn uninitialized_v1_database_reports_empty_v2_history_without_mutation() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();

        let summary = summarize_v2_history(&database).unwrap();
        assert_eq!(summary.total, 0);

        let connection = Connection::open(&database).unwrap();
        let has_v2: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_events')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!has_v2);
    }

    #[test]
    fn summarizes_only_v2_events() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        let state = json!({"kernel_release": "7.0.0-31-generic"});
        record_v2_event(
            &database,
            NewV2Event {
                occurred_at: "2026-09-20T20:00:00Z",
                recorded_at: "2026-09-20T20:00:00Z",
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

        let summary = summarize_v2_history(&database).unwrap();
        assert_eq!(summary.total, 1);
        assert_eq!(summary.categories["system"], 1);
        assert_eq!(summary.event_types["core_state_discovered"], 1);
        assert_eq!(summary.sources["statememory-v2-core"], 1);
    }
}
