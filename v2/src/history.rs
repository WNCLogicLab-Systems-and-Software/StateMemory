use crate::attribution::{classify_v1_event, Attribution};
use crate::profile::Profile;
use crate::storage::{open_database_read_only, table_has_column, StorageError};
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
    pub attribution: Attribution,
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
    list_events_with_profiles(database_path, limit, None)
}

pub fn list_events_with_profiles(
    database_path: &Path,
    limit: usize,
    profiles: Option<&[Profile]>,
) -> Result<Vec<HistoryEvent>, StorageError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let connection = open_database_read_only(database_path)?;
    let has_attribution = table_has_column(&connection, "events", "attribution_profile")?;
    let attr_select = if has_attribution {
        "attribution_profile, attribution_status"
    } else {
        "NULL AS attribution_profile, NULL AS attribution_status"
    };
    if let Some(profs) = profiles.filter(|_| has_attribution) {
        let scope = serde_json::to_string(&profs.iter().map(|p| p.as_str()).collect::<Vec<_>>())?;
        let mut statement = connection.prepare(
            "SELECT id, occurred_at, recorded_at, event_type, category, subject,
                    source, observation_type, confidence, before_state, after_state, details,
                    attribution_profile, attribution_status
             FROM events WHERE attribution_status = 'resolved'
               AND attribution_profile IN (SELECT value FROM json_each(?))
             ORDER BY sm_time(occurred_at) DESC, id DESC LIMIT ?",
        )?;
        let rows = statement.query_map(
            params![scope, limit.min(i64::MAX as usize) as i64],
            decode_event_row,
        )?;
        return Ok(rows.collect::<Result<Vec<_>, _>>()?);
    }
    let scope = profiles
        .map(|profs| serde_json::to_string(&profs.iter().map(|p| p.as_str()).collect::<Vec<_>>()))
        .transpose()?;
    let sql = format!(
        "SELECT id, occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state, after_state, details,
                {attr_select}
         FROM events
         WHERE (?1 IS NULL OR sm_v1_profile(event_type, category, source)
                IN (SELECT value FROM json_each(?1)))
         ORDER BY sm_time(occurred_at) DESC, id DESC LIMIT ?2"
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(
        params![scope, limit.min(i64::MAX as usize) as i64],
        decode_event_row,
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn list_events_for_date(
    database_path: &Path,
    local_date: &str,
) -> Result<Vec<HistoryEvent>, StorageError> {
    list_events_for_date_with_profiles(database_path, local_date, None)
}

pub fn list_events_for_date_with_profiles(
    database_path: &Path,
    local_date: &str,
    profiles: Option<&[Profile]>,
) -> Result<Vec<HistoryEvent>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let has_attribution = table_has_column(&connection, "events", "attribution_profile")?;
    let attr_select = if has_attribution {
        "attribution_profile, attribution_status"
    } else {
        "NULL AS attribution_profile, NULL AS attribution_status"
    };
    if let Some(profs) = profiles.filter(|_| has_attribution) {
        let scope = serde_json::to_string(&profs.iter().map(|p| p.as_str()).collect::<Vec<_>>())?;
        let mut statement = connection.prepare(
            "SELECT id, occurred_at, recorded_at, event_type, category, subject,
                    source, observation_type, confidence, before_state, after_state, details,
                    attribution_profile, attribution_status
             FROM events WHERE substr(occurred_at, 1, 10) = ?
               AND attribution_status = 'resolved'
               AND attribution_profile IN (SELECT value FROM json_each(?))
             ORDER BY sm_time(occurred_at) ASC, id ASC",
        )?;
        let rows = statement.query_map(params![local_date, scope], decode_event_row)?;
        return Ok(rows.collect::<Result<Vec<_>, _>>()?);
    }
    let scope = profiles
        .map(|profs| serde_json::to_string(&profs.iter().map(|p| p.as_str()).collect::<Vec<_>>()))
        .transpose()?;
    let sql = format!(
        "SELECT id, occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state, after_state, details,
                {attr_select}
         FROM events
         WHERE substr(occurred_at, 1, 10) = ?1
           AND (?2 IS NULL OR sm_v1_profile(event_type, category, source)
                IN (SELECT value FROM json_each(?2)))
         ORDER BY sm_time(occurred_at) ASC, id ASC"
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params![local_date, scope], decode_event_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn list_events_by_types(
    database_path: &Path,
    event_types: &[String],
    limit: usize,
) -> Result<Vec<HistoryEvent>, StorageError> {
    list_events_by_types_with_profiles(database_path, event_types, limit, None)
}

pub fn list_events_by_types_with_profiles(
    database_path: &Path,
    event_types: &[String],
    limit: usize,
    profiles: Option<&[Profile]>,
) -> Result<Vec<HistoryEvent>, StorageError> {
    if event_types.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }

    let connection = open_database_read_only(database_path)?;
    let has_attribution = table_has_column(&connection, "events", "attribution_profile")?;
    let attr_select = if has_attribution {
        "attribution_profile, attribution_status"
    } else {
        "NULL AS attribution_profile, NULL AS attribution_status"
    };
    if let Some(profs) = profiles.filter(|_| has_attribution) {
        let scope = serde_json::to_string(&profs.iter().map(|p| p.as_str()).collect::<Vec<_>>())?;
        let types = serde_json::to_string(event_types)?;
        let mut statement = connection.prepare(
            "SELECT id, occurred_at, recorded_at, event_type, category, subject,
                    source, observation_type, confidence, before_state, after_state, details,
                    attribution_profile, attribution_status
             FROM events WHERE event_type IN (SELECT value FROM json_each(?))
               AND attribution_status = 'resolved'
               AND attribution_profile IN (SELECT value FROM json_each(?))
             ORDER BY sm_time(occurred_at) DESC, id DESC LIMIT ?",
        )?;
        let rows = statement.query_map(
            params![types, scope, limit.min(i64::MAX as usize) as i64],
            decode_event_row,
        )?;
        return Ok(rows.collect::<Result<Vec<_>, _>>()?);
    }
    let scope = profiles
        .map(|profs| serde_json::to_string(&profs.iter().map(|p| p.as_str()).collect::<Vec<_>>()))
        .transpose()?;
    let types = serde_json::to_string(event_types)?;
    let sql = format!(
        "SELECT id, occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state, after_state, details,
                {attr_select}
         FROM events WHERE event_type IN (SELECT value FROM json_each(?1))
           AND (?2 IS NULL OR sm_v1_profile(event_type, category, source)
                IN (SELECT value FROM json_each(?2)))
         ORDER BY sm_time(occurred_at) DESC, id DESC LIMIT ?3"
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(
        params![types, scope, limit.min(i64::MAX as usize) as i64],
        decode_event_row,
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn summarize_history(database_path: &Path) -> Result<HistorySummary, StorageError> {
    summarize_history_with_profiles(database_path, None)
}

pub fn summarize_history_with_profiles(
    database_path: &Path,
    profiles: Option<&[crate::profile::Profile]>,
) -> Result<HistorySummary, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let has_attribution = table_has_column(&connection, "events", "attribution_profile")?;
    let sql = if has_attribution {
        "
        SELECT occurred_at, event_type, category, observation_type, source,
               attribution_profile, attribution_status
        FROM events
        WHERE (?1 IS NULL OR (attribution_status = 'resolved'
            AND attribution_profile IN (SELECT value FROM json_each(?1))))
        ORDER BY sm_time(occurred_at) ASC, id ASC
        "
    } else {
        "
        SELECT occurred_at, event_type, category, observation_type, source,
               NULL AS attribution_profile, NULL AS attribution_status
        FROM events
        WHERE (?1 IS NULL OR sm_v1_profile(event_type, category, source)
            IN (SELECT value FROM json_each(?1)))
        ORDER BY sm_time(occurred_at) ASC, id ASC
        "
    };
    let scope = profiles
        .map(|profs| serde_json::to_string(&profs.iter().map(|p| p.as_str()).collect::<Vec<_>>()))
        .transpose()?;
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([scope], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<String>>(6)?,
        ))
    })?;

    let mut total = 0_usize;
    let mut first = None;
    let mut last = None;
    let mut observation_types = BTreeMap::new();
    let mut categories = BTreeMap::new();
    let mut event_types = BTreeMap::new();

    for row in rows {
        let (
            occurred_at,
            event_type,
            category,
            observation_type,
            source,
            attr_profile,
            attr_status,
        ) = row?;
        let attribution = if has_attribution && attr_status.is_some() {
            Attribution::from_db_fields(attr_profile.as_deref(), attr_status.as_deref())
        } else {
            classify_v1_event(&event_type, &category, &source)
        };
        if let Some(profs) = profiles {
            if !attribution.is_visible_in_ordinary_view(profs) {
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
        crate::command_failure_projection::project_history_payload(
            &event.event_type,
            &event.category,
            event.details.as_ref(),
            event.before_state.clone().unwrap_or(Value::Null),
        ),
    );
    object.insert(
        "after_state".to_owned(),
        crate::command_failure_projection::project_history_payload(
            &event.event_type,
            &event.category,
            event.details.as_ref(),
            event.after_state.clone().unwrap_or(Value::Null),
        ),
    );
    object.insert(
        "details".to_owned(),
        crate::command_failure_projection::project_history_payload(
            &event.event_type,
            &event.category,
            event.details.as_ref(),
            event.details.clone().unwrap_or(Value::Null),
        ),
    );
    Value::Object(object)
}

fn decode_event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEvent> {
    let event_type: String = row.get(3)?;
    let category: String = row.get(4)?;
    let source: String = row.get(6)?;
    let before_state: Option<String> = row.get(9)?;
    let after_state: Option<String> = row.get(10)?;
    let details: Option<String> = row.get(11)?;
    let attr_profile: Option<String> = row.get(12)?;
    let attr_status: Option<String> = row.get(13)?;
    let attribution = if attr_status.is_some() {
        Attribution::from_db_fields(attr_profile.as_deref(), attr_status.as_deref())
    } else {
        classify_v1_event(&event_type, &category, &source)
    };
    let before_state = decode_optional_json(before_state)?;
    let after_state = decode_optional_json(after_state)?;
    let details = decode_optional_json(details)?;
    let project = |value| {
        crate::command_failure_projection::project_history_payload(
            &event_type,
            &category,
            details.as_ref(),
            value,
        )
    };
    let before_state = before_state.map(project);
    let after_state = after_state.map(project);
    let details = details.clone().map(project);
    Ok(HistoryEvent {
        id: row.get(0)?,
        occurred_at: row.get(1)?,
        recorded_at: row.get(2)?,
        event_type,
        category,
        subject: row.get(5)?,
        source,
        observation_type: row.get(7)?,
        confidence: row.get(8)?,
        before_state,
        after_state,
        details,
        attribution,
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

/// Retained visual activity: bounded canonical headers before payload decoding.
/// At most32subjects per fixed state type and10events per subject for this date.
pub(crate) fn visual_activity_for_subjects(
    database: &Path,
    date: &str,
    profiles: &[Profile],
    subjects: &[(String, String)],
) -> Result<Vec<HistoryEvent>, StorageError> {
    let c = open_database_read_only(database)?;
    let scope = serde_json::to_string(&profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>())?;
    let mut out = Vec::new();
    let mut bytes = 0usize;
    let mut query=c.prepare("SELECT id,occurred_at,recorded_at,event_type,category,subject,source,observation_type,confidence,
        CASE WHEN coalesce(length(CAST(before_state AS BLOB)),0)+coalesce(length(CAST(after_state AS BLOB)),0)+coalesce(length(CAST(details AS BLOB)),0)<=131072 THEN before_state END,
        CASE WHEN coalesce(length(CAST(before_state AS BLOB)),0)+coalesce(length(CAST(after_state AS BLOB)),0)+coalesce(length(CAST(details AS BLOB)),0)<=131072 THEN after_state END,
        CASE WHEN coalesce(length(CAST(before_state AS BLOB)),0)+coalesce(length(CAST(after_state AS BLOB)),0)+coalesce(length(CAST(details AS BLOB)),0)<=131072 THEN details END,
        attribution_profile,attribution_status,
        coalesce(length(CAST(before_state AS BLOB)),0)+coalesce(length(CAST(after_state AS BLOB)),0)+coalesce(length(CAST(details AS BLOB)),0)
        FROM events WHERE substr(occurred_at,1,10)=?1 AND category=?2 AND subject=?3
        AND attribution_status='resolved' AND attribution_profile IN(SELECT value FROM json_each(?4))
        AND attribution_profile=sm_v1_profile(event_type,category,source)
        ORDER BY sm_time(occurred_at) DESC,id DESC LIMIT 10")?;
    for (category, subject) in subjects.iter().take(64) {
        let mut rows = query.query(params![date, category, subject, scope])?;
        while let Some(row) = rows.next()? {
            let size: usize = row.get(14)?;
            bytes = bytes.saturating_add(size);
            if size > 131072 || bytes > 1048576 {
                return Err(StorageError::Invalid("visual activity byte limit"));
            }
            out.push(decode_event_row(row)?);
        }
    }
    out.sort_by(|a, b| {
        crate::chronology::parse(&a.occurred_at)
            .cmp(&crate::chronology::parse(&b.occurred_at))
            .then(a.id.cmp(&b.id))
    });
    Ok(out)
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
