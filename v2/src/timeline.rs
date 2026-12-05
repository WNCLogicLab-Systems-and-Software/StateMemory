//! Bounded, attribution-enforced ordinary timeline queries for V1 (`events`) and V2 (`v2_events`).
//! Chronology follows `sm_time(occurred_at) DESC, id DESC`; causation is never inferred.

use crate::chronology;
use crate::correlation::diagnostic_field_allowed;
use crate::profile::Profile;
use crate::storage::{
    open_database_read_only, scoped_event_ordinals, table_has_column, StorageError, StorageResult,
};
use rusqlite::params;
use serde_json::{json, Value};
use std::path::Path;

pub const DEFAULT_TIMELINE_LIMIT: usize = 50;
pub const MAX_TIMELINE_LIMIT: usize = 200;
pub const MAX_TIMELINE_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct OrdinaryTimelineQuery<'a> {
    pub profiles: &'a [Profile],
    pub since: Option<&'a str>,
    pub until: Option<&'a str>,
    pub limit: usize,
    pub project: Option<&'a str>,
    pub include_global_context: bool,
}

fn validate_query(query: OrdinaryTimelineQuery<'_>) -> StorageResult<()> {
    if query.limit == 0 || query.limit > MAX_TIMELINE_LIMIT {
        return Err(StorageError::Invalid(
            "ordinary timeline --limit must be between 1 and 200",
        ));
    }
    if let Some(project) = query.project {
        if project.trim().is_empty() {
            return Err(StorageError::Invalid(
                "ordinary timeline --project must not be empty",
            ));
        }
    }
    if query.include_global_context && query.project.is_none() {
        return Err(StorageError::Invalid(
            "ordinary timeline --include-global-context requires --project",
        ));
    }
    let since_ts = match query.since {
        Some(raw) => Some(chronology::parse(raw).ok_or(StorageError::Invalid(
            "ordinary timeline --since must be a valid RFC3339 timestamp",
        ))?),
        None => None,
    };
    let until_ts = match query.until {
        Some(raw) => Some(chronology::parse(raw).ok_or(StorageError::Invalid(
            "ordinary timeline --until must be a valid RFC3339 timestamp",
        ))?),
        None => None,
    };
    if let (Some(since), Some(until)) = (since_ts, until_ts) {
        if since > until {
            return Err(StorageError::Invalid(
                "ordinary timeline --since must not be after --until",
            ));
        }
    }
    Ok(())
}

fn profile_scope_json(profiles: &[Profile]) -> StorageResult<String> {
    let names: Vec<&str> = profiles.iter().map(|p| p.as_str()).collect();
    Ok(serde_json::to_string(&names)?)
}

fn sanitize_v1_subject(category: &str, subject: &str, context_scope: &str) -> String {
    if category == "software" && context_scope == "project" && subject.contains('/') {
        "[software-package]".to_owned()
    } else {
        subject.to_owned()
    }
}

fn build_timeline_payload(
    stream: &str,
    query: OrdinaryTimelineQuery<'_>,
    mut events: Vec<Value>,
    mut truncated: bool,
) -> StorageResult<Value> {
    loop {
        let payload = json!({
            "mode": "events",
            "stream": stream,
            "causation": "not-inferred",
            "reference_scope": "visible-profile-prefix",
            "limit": query.limit,
            "returned_count": events.len(),
            "truncated": truncated,
            "since": query.since,
            "until": query.until,
            "project": query.project,
            "include_global_context": query.include_global_context,
            "events": events,
        });
        if serde_json::to_vec(&payload)?.len() <= MAX_TIMELINE_BYTES {
            return Ok(payload);
        }
        if events.pop().is_none() {
            return Err(StorageError::Invalid(
                "ordinary timeline response exceeded byte cap",
            ));
        }
        truncated = true;
    }
}

/// Query bounded, authorization-filtered V1 (`events`) timeline records in descending chronological order.
pub fn query_v1_ordinary_timeline(
    database_path: &Path,
    query: OrdinaryTimelineQuery<'_>,
) -> StorageResult<Value> {
    query_v1_timeline(database_path, query, false)
}

fn query_v1_timeline(
    database_path: &Path,
    query: OrdinaryTimelineQuery<'_>,
    context: bool,
) -> StorageResult<Value> {
    validate_query(query)?;
    let connection = open_database_read_only(database_path)?;
    if query.profiles.is_empty() {
        return build_timeline_payload("v1", query, Vec::new(), false);
    }
    if !table_has_column(&connection, "events", "attribution_status")? {
        return Err(StorageError::Invalid(
            "ordinary timeline requires schema-4 attribution columns on events",
        ));
    }

    let project_match_sql = "
        (
            (category = 'project' AND subject = ?4)
            OR (
                category = 'software'
                AND (before_state IS NULL OR json_valid(before_state))
                AND (after_state IS NULL OR json_valid(after_state))
                AND COALESCE(CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.project') END, ?4) = ?4
                AND COALESCE(CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.project') END, ?4) = ?4
                AND (
                    CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.project') END = ?4
                    OR CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.project') END = ?4
                )
            )
        )
    ";
    let global_match_sql = "
        (
            (
                category = 'software'
                AND (before_state IS NULL OR json_valid(before_state))
                AND (after_state IS NULL OR json_valid(after_state))
                AND CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.project') END IS NULL
                AND CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.project') END IS NULL
            )
            OR (category != 'project' AND category != 'software')
        )
    ";

    let (context_scope_expr, project_filter_sql) = if query.project.is_some() {
        let scope_expr = format!("CASE WHEN {project_match_sql} THEN 'project' ELSE 'global' END");
        let filter_sql = if query.include_global_context {
            format!("AND ({project_match_sql} OR {global_match_sql})")
        } else {
            format!("AND {project_match_sql}")
        };
        (scope_expr, filter_sql)
    } else {
        let scope_expr = "
            CASE
                WHEN category = 'project'
                     OR (
                         category = 'software'
                         AND (
                             (json_valid(before_state) AND json_extract(before_state, '$.project') IS NOT NULL)
                             OR (json_valid(after_state) AND json_extract(after_state, '$.project') IS NOT NULL)
                         )
                     )
                THEN 'project'
                ELSE 'global'
            END
        "
        .to_owned();
        (scope_expr, String::new())
    };

    let lower_op = if context { ">" } else { ">=" };
    let field = |name: &str| {
        if context {
            format!("CASE WHEN length(CAST({name} AS BLOB))<=512 THEN {name} ELSE '[withheld-oversized]' END")
        } else {
            name.to_owned()
        }
    };
    let occurred = field("occurred_at");
    let event_type = field("event_type");
    let category = field("category");
    let subject = field("subject");
    let source = field("source");
    let confidence = field("confidence");
    let observation_type = field("observation_type");
    let sql = format!(
        "
        SELECT id, {occurred}, {event_type}, {category}, {subject}, {source},
               {observation_type}, {confidence}, attribution_profile,
               {context_scope_expr} AS context_scope
        FROM events
        WHERE attribution_status = 'resolved'
          AND attribution_profile IN (SELECT value FROM json_each(?1))
          AND attribution_profile = sm_v1_profile(event_type, category, source)
          AND (?2 IS NULL OR sm_time(occurred_at) {lower_op} sm_time(?2))
          AND (?3 IS NULL OR sm_time(occurred_at) <= sm_time(?3))
          {project_filter_sql}
        ORDER BY sm_time(occurred_at) DESC, id DESC
        LIMIT ?5
        "
    );
    let mut statement = connection.prepare(&sql)?;
    let fetch_limit = (query.limit + 1) as i64;
    let scope_json = profile_scope_json(query.profiles)?;
    let mut rows = statement.query(params![
        scope_json,
        query.since,
        query.until,
        query.project,
        fetch_limit,
    ])?;

    struct RawV1Row {
        id: i64,
        occurred_at: String,
        event_type: String,
        category: String,
        subject: String,
        source: String,
        observation_type: String,
        confidence: String,
        attribution_profile: String,
        context_scope: String,
    }

    let mut raw_rows = Vec::new();
    while let Some(row) = rows.next()? {
        raw_rows.push(RawV1Row {
            id: row.get(0)?,
            occurred_at: row.get(1)?,
            event_type: row.get(2)?,
            category: row.get(3)?,
            subject: row.get(4)?,
            source: row.get(5)?,
            observation_type: row.get(6)?,
            confidence: row.get(7)?,
            attribution_profile: row.get(8)?,
            context_scope: row.get(9)?,
        });
    }

    let truncated = raw_rows.len() > query.limit;
    raw_rows.truncate(query.limit);
    let raw_ids: Vec<i64> = raw_rows.iter().map(|r| r.id).collect();
    let ordinals = if context {
        raw_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, i as i64 + 1))
            .collect()
    } else {
        scoped_event_ordinals(database_path, "v1", query.profiles, &raw_ids)?
    };

    let mut events = Vec::with_capacity(raw_rows.len());
    for row in raw_rows {
        let ordinal = ordinals.get(&row.id).copied().ok_or(StorageError::Invalid(
            "ordinary timeline reference is no longer visible",
        ))?;
        let subject = sanitize_v1_subject(&row.category, &row.subject, &row.context_scope);
        events.push(json!({
            "event_id": ordinal,
            "occurred_at": row.occurred_at,
            "event_type": row.event_type,
            "category": row.category,
            "subject": subject,
            "source": row.source,
            "observation_type": row.observation_type,
            "confidence": row.confidence,
            "context_scope": row.context_scope,
            "attribution_profile": row.attribution_profile,
        }));
    }

    build_timeline_payload("v1", query, events, truncated)
}

fn allowed_v2_state_type(state_type: &str) -> bool {
    !state_type.is_empty()
        && state_type.len() <= 64
        && state_type
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

/// Query bounded, attribution-filtered V2 (`v2_events`) timeline records in descending chronological order.
pub fn query_v2_ordinary_timeline(
    database_path: &Path,
    query: OrdinaryTimelineQuery<'_>,
) -> StorageResult<Value> {
    query_v2_timeline(database_path, query, false)
}

fn query_v2_timeline(
    database_path: &Path,
    query: OrdinaryTimelineQuery<'_>,
    context: bool,
) -> StorageResult<Value> {
    validate_query(query)?;
    let connection = open_database_read_only(database_path)?;
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='v2_events')",
        [],
        |r| r.get(0),
    )?;
    if !exists || query.profiles.is_empty() {
        return build_timeline_payload("v2", query, Vec::new(), false);
    }
    if !table_has_column(&connection, "v2_events", "attribution_status")? {
        return Err(StorageError::Invalid(
            "ordinary timeline requires schema-4 attribution columns on v2_events",
        ));
    }

    let project_match_sql = "
        (
            (category = 'project' AND subject = ?4)
            OR (
                source = 'statememory-v2-developer'
                AND (subject = ?4 OR subject = 'developer-project:' || ?4)
            )
            OR (
                source = 'statememory-v2-toolchain'
                AND (before_state IS NULL OR json_valid(before_state))
                AND (after_state IS NULL OR json_valid(after_state))
                AND COALESCE(CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.project_id') END, ?4) = ?4
                AND COALESCE(CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.project_id') END, ?4) = ?4
                AND (
                    CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.project_id') END = ?4
                    OR CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.project_id') END = ?4
                )
            )
        )
    ";
    let global_match_sql = "
        (
            source = 'statememory-v2-core'
            OR (source = 'statememory-v2-developer' AND substr(subject, 1, 18) != 'developer-project:')
            OR (
                source = 'statememory-v2-toolchain'
                AND (before_state IS NULL OR json_valid(before_state))
                AND (after_state IS NULL OR json_valid(after_state))
                AND COALESCE(CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.scope') END, 'user') != 'project'
                AND COALESCE(CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.scope') END, 'user') != 'project'
                AND CASE WHEN json_valid(before_state) THEN json_extract(before_state, '$.project_id') END IS NULL
                AND CASE WHEN json_valid(after_state) THEN json_extract(after_state, '$.project_id') END IS NULL
            )
        )
    ";

    let (context_scope_expr, project_filter_sql) = if query.project.is_some() {
        let scope_expr = format!("CASE WHEN {project_match_sql} THEN 'project' ELSE 'global' END");
        let filter_sql = if query.include_global_context {
            format!("AND ({project_match_sql} OR {global_match_sql})")
        } else {
            format!("AND {project_match_sql}")
        };
        (scope_expr, filter_sql)
    } else {
        let scope_expr = "
            CASE
                WHEN (source != 'statememory-v2-toolchain' AND (substr(subject, 1, 18) = 'developer-project:' OR category = 'project'))
                     OR (
                         source = 'statememory-v2-toolchain'
                         AND (
                             (json_valid(before_state) AND (json_extract(before_state, '$.project_id') IS NOT NULL OR json_extract(before_state, '$.scope') = 'project'))
                             OR (json_valid(after_state) AND (json_extract(after_state, '$.project_id') IS NOT NULL OR json_extract(after_state, '$.scope') = 'project'))
                         )
                     )
                THEN 'project'
                ELSE 'global'
            END
        "
        .to_owned();
        (scope_expr, String::new())
    };

    let lower_op = if context { ">" } else { ">=" };
    let field = |name: &str| {
        if context {
            format!("CASE WHEN length(CAST({name} AS BLOB))<=512 THEN {name} ELSE '[withheld-oversized]' END")
        } else {
            name.to_owned()
        }
    };
    let occurred = field("occurred_at");
    let event_type = field("event_type");
    let category = field("category");
    let subject = field("subject");
    let source = field("source");
    let confidence = field("confidence");
    let sql = format!(
        "
        SELECT id, {occurred}, {event_type}, {category}, {subject}, {source}, {confidence},
               attribution_profile, {context_scope_expr} AS context_scope,
               CASE WHEN length(details) <= 65536 AND json_valid(details)
                    THEN CASE WHEN json_type(details, '$.changed_fields') = 'array'
                         THEN json_extract(details, '$.changed_fields') END END,
               CASE WHEN length(details) <= 65536 AND json_valid(details)
                    THEN CASE WHEN json_type(details, '$.state_type') = 'text'
                         THEN json_extract(details, '$.state_type') END END
        FROM v2_events
        WHERE attribution_status = 'resolved'
          AND attribution_profile IN (SELECT value FROM json_each(?1))
          AND attribution_profile = sm_v2_profile(event_type, category, source)
          AND (?2 IS NULL OR sm_time(occurred_at) {lower_op} sm_time(?2))
          AND (?3 IS NULL OR sm_time(occurred_at) <= sm_time(?3))
          {project_filter_sql}
        ORDER BY sm_time(occurred_at) DESC, id DESC
        LIMIT ?5
        "
    );
    let mut statement = connection.prepare(&sql)?;
    let fetch_limit = (query.limit + 1) as i64;
    let scope_json = profile_scope_json(query.profiles)?;
    let mut rows = statement.query(params![
        scope_json,
        query.since,
        query.until,
        query.project,
        fetch_limit,
    ])?;

    struct RawV2Row {
        id: i64,
        occurred_at: String,
        event_type: String,
        category: String,
        subject: String,
        source: String,
        confidence: String,
        attribution_profile: String,
        context_scope: String,
        changed_fields_json: Option<String>,
        state_type: Option<String>,
    }

    let mut raw_rows = Vec::new();
    while let Some(row) = rows.next()? {
        raw_rows.push(RawV2Row {
            id: row.get(0)?,
            occurred_at: row.get(1)?,
            event_type: row.get(2)?,
            category: row.get(3)?,
            subject: row.get(4)?,
            source: row.get(5)?,
            confidence: row.get(6)?,
            attribution_profile: row.get(7)?,
            context_scope: row.get(8)?,
            changed_fields_json: row.get(9)?,
            state_type: row.get(10)?,
        });
    }

    let truncated = raw_rows.len() > query.limit;
    raw_rows.truncate(query.limit);
    let raw_ids: Vec<i64> = raw_rows.iter().map(|r| r.id).collect();
    let ordinals = if context {
        raw_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, i as i64 + 1))
            .collect()
    } else {
        scoped_event_ordinals(database_path, "v2", query.profiles, &raw_ids)?
    };

    let mut events = Vec::with_capacity(raw_rows.len());
    for row in raw_rows {
        let ordinal = ordinals.get(&row.id).copied().ok_or(StorageError::Invalid(
            "ordinary timeline reference is no longer visible",
        ))?;
        let mut changed_fields = Vec::new();
        if let Some(Value::Array(items)) = row
            .changed_fields_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        {
            for field in items.iter().take(64).filter_map(Value::as_str) {
                if diagnostic_field_allowed(field) && !changed_fields.iter().any(|f| f == field) {
                    changed_fields.push(field.to_owned());
                }
            }
        }
        let bounded_state_type = row.state_type.filter(|st| allowed_v2_state_type(st));
        events.push(json!({
            "event_id": ordinal,
            "occurred_at": row.occurred_at,
            "event_type": row.event_type,
            "category": row.category,
            "subject": row.subject,
            "source": row.source,
            "confidence": row.confidence,
            "context_scope": row.context_scope,
            "attribution_profile": row.attribution_profile,
            "state_type": bounded_state_type,
            "changed_fields": changed_fields,
        }));
    }

    build_timeline_payload("v2", query, events, truncated)
}

/// Compact context reuses the ordinary selectors without global-prefix identities.
pub(crate) fn project_context_timeline(
    database: &Path,
    query: OrdinaryTimelineQuery<'_>,
    stream: &str,
) -> StorageResult<Value> {
    let mut value = match stream {
        "v1" => query_v1_timeline(database, query, true)?,
        "v2" => query_v2_timeline(database, query, true)?,
        _ => return Err(StorageError::Invalid("invalid context stream")),
    };
    value["reference_scope"] = json!("project-local");
    Ok(value)
}
