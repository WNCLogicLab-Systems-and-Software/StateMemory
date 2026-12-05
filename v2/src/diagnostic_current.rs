//! Bounded read models derived from admitted persisted evidence, never collection.
use crate::{correlation::CorrelationError, profile::Profile, storage::open_database_read_only};
use rusqlite::params;
use serde_json::{json, Map, Value};
use std::path::Path;

const MAX_CURRENT_RECORDS: usize = 256;
const MAX_CURRENT_BYTES: usize = 1024 * 1024;

pub(crate) fn current_evidence(
    database: &Path,
    project: &str,
    profiles: &[Profile],
) -> Result<Value, CorrelationError> {
    if !profiles.contains(&Profile::Developer) {
        return Err(CorrelationError::Invalid("developer profile required"));
    }
    let c = open_database_read_only(database)?;
    let mut records = Vec::new();
    let mut bytes = 0;
    let mut statement = c.prepare(
        "SELECT state_type, subject, observed_at, state_json FROM observed_states
         WHERE attribution_status='resolved' AND attribution_profile='developer'
           AND state_type IN ('project','project_environment') AND subject=?1
         ORDER BY state_type,subject LIMIT 257",
    )?;
    let mut rows = statement.query([project])?;
    while let Some(row) = rows.next()? {
        let state_type: String = row.get(0)?;
        let raw: String = row.get(3)?;
        let state = decode_projection(&raw, &mut bytes)?;
        records.push(
            json!({"stream":"v1","state_type":state_type,"subject":row.get::<_,String>(1)?,
            "observed_at":row.get::<_,String>(2)?,"last_verified_at":null,"last_changed_at":null,
            "freshness":freshness(&state, false),"state":state}),
        );
    }
    let has_v2: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='v2_schema_version')",[],|r|r.get(0))?;
    let mut legacy = false;
    if has_v2 {
        let version: Option<i64> =
            c.query_row("SELECT MAX(version) FROM v2_schema_version", [], |r| {
                r.get(0)
            })?;
        legacy = version != Some(4);
        if !legacy {
            let mut statement = c.prepare(
                "SELECT state_type,subject,observed_at,state_json,last_verified_at,last_changed_at
                 FROM v2_states WHERE attribution_status='resolved' AND attribution_profile='developer'
                   AND ((state_type='developer-descriptors' AND subject='developer-project:'||?1)
                     OR (state_type LIKE 'developer-toolchain-%' AND CASE WHEN json_valid(state_json)
                         THEN json_extract(state_json,'$.project_id') END=?1))
                 ORDER BY state_type,subject LIMIT 257"
            )?;
            let mut rows = statement.query(params![project])?;
            while let Some(row) = rows.next()? {
                let state_type: String = row.get(0)?;
                if crate::attribution::classify_v2_state(&state_type)
                    != crate::attribution::Attribution::resolved(Profile::Developer)
                {
                    continue;
                }
                let state = decode_projection(&row.get::<_, String>(3)?, &mut bytes)?;
                let verified: Option<String> = row.get(4)?;
                records.push(
                    json!({"stream":"v2","state_type":state_type,"subject":row.get::<_,String>(1)?,
                    "observed_at":row.get::<_,String>(2)?,"last_verified_at":verified,
                    "last_changed_at":row.get::<_,Option<String>>(5)?,
                    "freshness":freshness(&state, verified.is_some()),"state":state}),
                );
            }
        }
    }
    if records.len() > MAX_CURRENT_RECORDS {
        return Err(CorrelationError::Invalid(
            "current evidence record limit exceeded",
        ));
    }
    let limitations = crate::correlation::coverage_limitations(database, profiles)?;
    let project_present = records.iter().any(|r| r["state_type"] == "project");
    Ok(
        json!({"status":if !project_present || !limitations.is_empty() || legacy {"incomplete"} else {"available"},
        "project_state_available":project_present,"records":records,"coverage_limitations":limitations,
        "legacy_v2_current_projection_unavailable":legacy,"historical_comparison_performed":false,
        "clock_semantics":"stored-only; no inferred per-field or current-wall-clock verification",
        "causation":"not-inferred"}),
    )
}

fn decode_projection(raw: &str, bytes: &mut usize) -> Result<Value, CorrelationError> {
    *bytes = bytes.saturating_add(raw.len());
    if *bytes > MAX_CURRENT_BYTES {
        return Err(CorrelationError::Invalid(
            "current evidence byte limit exceeded",
        ));
    }
    let value: Value = serde_json::from_str(raw)
        .map_err(|_| CorrelationError::Invalid("current evidence rejected"))?;
    if !within_projection_bounds(&value, 0) {
        return Err(CorrelationError::Invalid(
            "current evidence projection limit exceeded",
        ));
    }
    Ok(project_value(&value, 0))
}

fn within_projection_bounds(v: &Value, depth: usize) -> bool {
    if depth > 8 {
        return false;
    }
    match v {
        Value::Object(o) => o
            .iter()
            .filter(|(k, _)| allowed(k))
            .all(|(_, v)| within_projection_bounds(v, depth + 1)),
        Value::Array(a) => {
            a.len() <= 128 && a.iter().all(|v| within_projection_bounds(v, depth + 1))
        }
        Value::String(s) => s.len() <= 4096 && !s.chars().any(char::is_control),
        _ => true,
    }
}

fn project_value(v: &Value, depth: usize) -> Value {
    if depth > 8 {
        return Value::Null;
    }
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| allowed(k))
                .map(|(k, v)| (k.clone(), project_value(v, depth + 1)))
                .collect::<Map<_, _>>(),
        ),
        Value::Array(a) => Value::Array(
            a.iter()
                .take(128)
                .map(|v| project_value(v, depth + 1))
                .collect(),
        ),
        Value::String(s) if s.len() > 4096 || s.chars().any(char::is_control) => Value::Null,
        _ => v.clone(),
    }
}
fn allowed(k: &str) -> bool {
    matches!(
        k,
        "name"
            | "project"
            | "project_id"
            | "language"
            | "category"
            | "git"
            | "branch"
            | "head"
            | "dirty"
            | "is_repo"
            | "probe_status"
            | "last_known_good_preserved"
            | "ahead"
            | "behind"
            | "repository_ref"
            | "worktree_ref"
            | "descriptors"
            | "path"
            | "sha256"
            | "requirements"
            | "python"
            | "node"
            | "rust"
            | "go"
            | "java"
            | "configured"
            | "project_selected"
            | "scope"
            | "tool"
            | "requested_version"
            | "requested_version_opaque"
            | "runtime_relationship"
            | "status"
            | "association"
            | "runtime_refs"
            | "runtime_ref"
            | "verified"
            | "comparison_basis"
            | "observed_version"
            | "retained"
            | "retained_fields"
            | "causation"
    )
}
pub(crate) fn freshness(state: &Value, verified: bool) -> &'static str {
    if state["runtime_relationship"]["retained"] == true
        || state["retained"] == true
        || state["last_known_good_preserved"] == true
        || state["git"]["last_known_good_preserved"] == true
    {
        "retained"
    } else if [&state["probe_status"], &state["git"]["probe_status"]]
        .iter()
        .any(|status| {
            status
                .as_str()
                .is_some_and(|s| !matches!(s, "healthy" | "not_a_repo"))
        })
        || state["runtime_relationship"]["status"] == "runtime_unavailable"
    {
        "observation-incomplete"
    } else if verified {
        "verification-recorded"
    } else {
        "unknown"
    }
}
