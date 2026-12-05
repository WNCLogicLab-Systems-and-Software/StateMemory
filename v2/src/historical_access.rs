use crate::attribution::{classify_v2_event, Attribution, AttributionStatus, UNKNOWN_PROFILE};
use crate::computer_map::{build_computer_map_with_options, ComputerMapOptions};
use crate::config::ObserverConfig;
use crate::generated_manifest::utc_now;
use crate::history::{event_to_json, list_events, summary_to_json, HistorySummary};
use crate::profile::Profile;
use crate::storage::{
    list_collector_coverage_with_attribution, list_observed_state_records, open_database_read_only,
    table_has_column, StorageError,
};
use crate::v2_history::{v2_history_summary_to_json, V2HistorySummary};
use crate::v2_storage::{list_all_v2_states, list_v2_coverage};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoricalScope {
    Profiles(Vec<Profile>),
    Unresolved,
    All,
}

impl HistoricalScope {
    pub fn matches(&self, attribution: &Attribution) -> bool {
        match self {
            Self::Profiles(profiles) => {
                attribution.status == AttributionStatus::Resolved
                    && attribution.profile.is_some_and(|p| profiles.contains(&p))
            }
            Self::Unresolved => attribution.status == AttributionStatus::Unresolved,
            Self::All => true,
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Profiles(profiles) => json!({
                "kind": "profiles",
                "profiles": profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
            }),
            Self::Unresolved => json!({
                "kind": "unresolved",
                "profile": UNKNOWN_PROFILE,
            }),
            Self::All => json!({
                "kind": "all",
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoricalSurface {
    Summary,
    V2Summary,
    ComputerMap,
    Events,
    States,
}

impl HistoricalSurface {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::V2Summary => "v2-summary",
            Self::ComputerMap => "computer-map",
            Self::Events => "events",
            Self::States => "states",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "summary" => Some(Self::Summary),
            "v2-summary" => Some(Self::V2Summary),
            "computer-map" => Some(Self::ComputerMap),
            "events" => Some(Self::Events),
            "states" => Some(Self::States),
            _ => None,
        }
    }
}

pub struct HistoricalAccessRequest<'a> {
    pub config: &'a ObserverConfig,
    pub scope: HistoricalScope,
    pub surface: HistoricalSurface,
    pub limit: usize,
    pub audit_log_path: Option<&'a Path>,
}

#[derive(Debug)]
pub enum HistoricalAccessError {
    PolicyDisabled,
    Storage(StorageError),
    Io(std::io::Error),
    InvalidScope(String),
}

impl HistoricalAccessError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::PolicyDisabled => "historical_access_disabled",
            Self::Storage(_) => "storage_error",
            Self::Io(_) => "io_error",
            Self::InvalidScope(_) => "invalid_historical_scope",
        }
    }
}

impl fmt::Display for HistoricalAccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PolicyDisabled => {
                f.write_str("explicit historical access is disabled by policy (historical_access_enabled = false)")
            }
            Self::Storage(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "{err}"),
            Self::InvalidScope(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for HistoricalAccessError {}

impl From<StorageError> for HistoricalAccessError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<std::io::Error> for HistoricalAccessError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

pub fn inspect_historical_evidence(
    request: &HistoricalAccessRequest<'_>,
) -> Result<Value, HistoricalAccessError> {
    if !request.config.historical_access_enabled {
        return Err(HistoricalAccessError::PolicyDisabled);
    }

    let database_path = &request.config.database_path;
    let data = match request.surface {
        HistoricalSurface::Summary => inspect_v1_summary(database_path, &request.scope)?,
        HistoricalSurface::V2Summary => inspect_v2_summary(database_path, &request.scope)?,
        HistoricalSurface::ComputerMap => inspect_computer_map(database_path, &request.scope)?,
        HistoricalSurface::Events => inspect_events(database_path, &request.scope, request.limit)?,
        HistoricalSurface::States => inspect_states(database_path, &request.scope, request.limit)?,
    };

    if let Some(audit_path) = request.audit_log_path {
        append_audit_entry(audit_path, request)?;
    }

    Ok(json!({
        "authority": "observation-only",
        "access_mode": "explicit_historical",
        "retained_historical_evidence": true,
        "surface": request.surface.as_str(),
        "requested_scope": request.scope.to_json(),
        "data": data,
    }))
}

fn inspect_v1_summary(
    database_path: &Path,
    scope: &HistoricalScope,
) -> Result<Value, HistoricalAccessError> {
    let all_events = list_events(database_path, usize::MAX)?;
    let mut total = 0usize;
    let mut first: Option<String> = None;
    let mut last: Option<String> = None;
    let mut observation_types = BTreeMap::new();
    let mut categories = BTreeMap::new();
    let mut event_types = BTreeMap::new();
    let mut attribution_counts = BTreeMap::<String, usize>::new();

    for event in all_events.into_iter().rev() {
        if !scope.matches(&event.attribution) {
            continue;
        }
        total += 1;
        if first.is_none() {
            first = Some(event.occurred_at.clone());
        }
        last = Some(event.occurred_at.clone());
        *observation_types.entry(event.observation_type).or_insert(0) += 1;
        *categories.entry(event.category).or_insert(0) += 1;
        *event_types.entry(event.event_type).or_insert(0) += 1;
        *attribution_counts
            .entry(format!(
                "{}:{}",
                event.attribution.profile_str(),
                event.attribution.status_str()
            ))
            .or_insert(0) += 1;
    }

    let summary = HistorySummary {
        total,
        first_occurred_at: first,
        last_occurred_at: last,
        observation_types,
        categories,
        event_types,
    };
    let mut val = summary_to_json(&summary);
    if let Some(obj) = val.as_object_mut() {
        obj.insert("attribution_counts".to_owned(), json!(attribution_counts));
    }
    Ok(val)
}

fn inspect_v2_summary(
    database_path: &Path,
    scope: &HistoricalScope,
) -> Result<Value, HistoricalAccessError> {
    let connection = open_database_read_only(database_path)?;
    let has_events: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_events')",
            [],
            |row| row.get(0),
        )
        .map_err(StorageError::from)?;
    if !has_events {
        let empty = V2HistorySummary {
            total: 0,
            first_occurred_at: None,
            last_occurred_at: None,
            categories: BTreeMap::new(),
            event_types: BTreeMap::new(),
            sources: BTreeMap::new(),
        };
        let mut val = v2_history_summary_to_json(&empty);
        if let Some(obj) = val.as_object_mut() {
            obj.insert("attribution_counts".to_owned(), json!({}));
        }
        return Ok(val);
    }

    let has_attr = table_has_column(&connection, "v2_events", "attribution_profile")?;
    let sql = if has_attr {
        "
        SELECT occurred_at, event_type, category, source, attribution_profile, attribution_status
        FROM v2_events
        ORDER BY sm_time(occurred_at) ASC, id ASC
        "
    } else {
        "
        SELECT occurred_at, event_type, category, source, NULL AS attribution_profile, NULL AS attribution_status
        FROM v2_events
        ORDER BY sm_time(occurred_at) ASC, id ASC
        "
    };
    let mut stmt = connection.prepare(sql).map_err(StorageError::from)?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })
        .map_err(StorageError::from)?;

    let mut total = 0usize;
    let mut first = None;
    let mut last = None;
    let mut categories = BTreeMap::new();
    let mut event_types = BTreeMap::new();
    let mut sources = BTreeMap::new();
    let mut attribution_counts = BTreeMap::<String, usize>::new();

    for row in rows {
        let (occurred_at, event_type, category, source, attr_profile, attr_status) =
            row.map_err(StorageError::from)?;
        let attribution = if has_attr && attr_status.is_some() {
            Attribution::from_db_fields(attr_profile.as_deref(), attr_status.as_deref())
        } else {
            classify_v2_event(&event_type, &category, &source)
        };
        if !scope.matches(&attribution) {
            continue;
        }
        total += 1;
        if first.is_none() {
            first = Some(occurred_at.clone());
        }
        last = Some(occurred_at);
        *categories.entry(category).or_insert(0) += 1;
        *event_types.entry(event_type).or_insert(0) += 1;
        *sources.entry(source).or_insert(0) += 1;
        *attribution_counts
            .entry(format!(
                "{}:{}",
                attribution.profile_str(),
                attribution.status_str()
            ))
            .or_insert(0) += 1;
    }

    let summary = V2HistorySummary {
        total,
        first_occurred_at: first,
        last_occurred_at: last,
        categories,
        event_types,
        sources,
    };
    let mut val = v2_history_summary_to_json(&summary);
    if let Some(obj) = val.as_object_mut() {
        obj.insert("attribution_counts".to_owned(), json!(attribution_counts));
    }
    Ok(val)
}

fn inspect_computer_map(
    database_path: &Path,
    scope: &HistoricalScope,
) -> Result<Value, HistoricalAccessError> {
    match scope {
        HistoricalScope::Profiles(profiles) => Ok(build_computer_map_with_options(
            database_path,
            &ComputerMapOptions {
                domains: None,
                limit_per_collection: None,
                profiles: Some(profiles.clone()),
            },
        )?),
        HistoricalScope::All => {
            let map = build_computer_map_with_options(
                database_path,
                &ComputerMapOptions {
                    domains: None,
                    limit_per_collection: None,
                    profiles: None,
                },
            )?;
            let unresolved = collect_unresolved_states_and_coverage(database_path)?;
            let mut combined = map;
            if let Some(obj) = combined.as_object_mut() {
                obj.insert("unresolved_records".to_owned(), unresolved);
            }
            Ok(combined)
        }
        HistoricalScope::Unresolved => {
            let unresolved = collect_unresolved_states_and_coverage(database_path)?;
            Ok(json!({
                "protocol": "logiclab-statememory-computer-map",
                "schema_version": 1,
                "authority": "observation-only",
                "domains": {},
                "unresolved_records": unresolved,
            }))
        }
    }
}

fn collect_unresolved_states_and_coverage(
    database_path: &Path,
) -> Result<Value, HistoricalAccessError> {
    let scope = HistoricalScope::Unresolved;
    inspect_states(database_path, &scope, usize::MAX)
}

fn inspect_events(
    database_path: &Path,
    scope: &HistoricalScope,
    limit: usize,
) -> Result<Value, HistoricalAccessError> {
    let effective_limit = limit;
    let mut v1_out = Vec::new();
    if effective_limit > 0 {
        for event in list_events(database_path, usize::MAX)? {
            if !scope.matches(&event.attribution) {
                continue;
            }
            let mut val = event_to_json(&event);
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "attribution_profile".to_owned(),
                    Value::String(event.attribution.profile_str().to_owned()),
                );
                obj.insert(
                    "attribution_status".to_owned(),
                    Value::String(event.attribution.status_str().to_owned()),
                );
            }
            v1_out.push(val);
            if v1_out.len() >= effective_limit {
                break;
            }
        }
    }

    let mut v2_out = Vec::new();
    if effective_limit > 0 {
        let connection = open_database_read_only(database_path)?;
        let has_v2: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_events')",
                [],
                |row| row.get(0),
            )
            .map_err(StorageError::from)?;
        if has_v2 {
            let has_attr = table_has_column(&connection, "v2_events", "attribution_profile")?;
            let sql = if has_attr {
                "
                SELECT id, occurred_at, recorded_at, event_type, category, subject, source,
                       confidence, attribution_profile, attribution_status
                FROM v2_events
                ORDER BY sm_time(occurred_at) DESC, id DESC
                "
            } else {
                "
                SELECT id, occurred_at, recorded_at, event_type, category, subject, source,
                       confidence, NULL AS attribution_profile, NULL AS attribution_status
                FROM v2_events
                ORDER BY sm_time(occurred_at) DESC, id DESC
                "
            };
            let mut stmt = connection.prepare(sql).map_err(StorageError::from)?;
            let mut rows = stmt.query([]).map_err(StorageError::from)?;
            while let Some(row) = rows.next().map_err(StorageError::from)? {
                let id: i64 = row.get(0).map_err(StorageError::from)?;
                let occurred_at: String = row.get(1).map_err(StorageError::from)?;
                let recorded_at: String = row.get(2).map_err(StorageError::from)?;
                let event_type: String = row.get(3).map_err(StorageError::from)?;
                let category: String = row.get(4).map_err(StorageError::from)?;
                let subject: String = row.get(5).map_err(StorageError::from)?;
                let source: String = row.get(6).map_err(StorageError::from)?;
                let confidence: String = row.get(7).map_err(StorageError::from)?;
                let attr_profile: Option<String> = row.get(8).map_err(StorageError::from)?;
                let attr_status: Option<String> = row.get(9).map_err(StorageError::from)?;
                let attribution = if has_attr && attr_status.is_some() {
                    Attribution::from_db_fields(attr_profile.as_deref(), attr_status.as_deref())
                } else {
                    classify_v2_event(&event_type, &category, &source)
                };
                if !scope.matches(&attribution) {
                    continue;
                }
                v2_out.push(json!({
                    "id": id,
                    "occurred_at": occurred_at,
                    "recorded_at": recorded_at,
                    "event_type": event_type,
                    "category": category,
                    "subject": subject,
                    "source": source,
                    "confidence": confidence,
                    "attribution_profile": attribution.profile_str(),
                    "attribution_status": attribution.status_str(),
                }));
                if v2_out.len() >= effective_limit {
                    break;
                }
            }
        }
    }

    Ok(json!({
        "events": v1_out,
        "v2_events": v2_out,
    }))
}

fn inspect_states(
    database_path: &Path,
    scope: &HistoricalScope,
    limit: usize,
) -> Result<Value, HistoricalAccessError> {
    let mut v1_states = Vec::new();
    if limit > 0 {
        for record in list_observed_state_records(database_path)? {
            if !scope.matches(&record.attribution) {
                continue;
            }
            v1_states.push(json!({
                "state_type": record.state_type,
                "subject": record.subject,
                "observed_at": record.observed_at,
                "state": record.state,
                "attribution_profile": record.attribution.profile_str(),
                "attribution_status": record.attribution.status_str(),
            }));
            if v1_states.len() >= limit {
                break;
            }
        }
    }

    let v1_coverage = list_collector_coverage_with_attribution(database_path)?
        .into_iter()
        .filter(|(_, attr)| scope.matches(attr))
        .map(|(record, attr)| {
            json!({
                "collector_id": record.collector_id,
                "delivery_mode": record.delivery_mode.as_str(),
                "coverage_status": record.coverage_status.as_str(),
                "last_success_at": record.last_success_at,
                "reason_code": record.reason_code,
                "attribution_profile": attr.profile_str(),
                "attribution_status": attr.status_str(),
            })
        })
        .collect::<Vec<_>>();

    let connection = open_database_read_only(database_path)?;
    let has_v2_states: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_states')",
            [],
            |row| row.get(0),
        )
        .map_err(StorageError::from)?;
    let has_v2_coverage: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_collector_coverage')",
            [],
            |row| row.get(0),
        )
        .map_err(StorageError::from)?;

    let mut v2_states = Vec::new();
    if has_v2_states && limit > 0 {
        for record in list_all_v2_states(database_path)? {
            if !scope.matches(&record.attribution) {
                continue;
            }
            v2_states.push(json!({
                "state_type": record.state_type,
                "subject": record.subject,
                "observed_at": record.observed_at,
                "first_observed_at": record.first_observed_at,
                "last_changed_at": record.last_changed_at,
                "last_verified_at": record.last_verified_at,
                "state": record.state,
                "attribution_profile": record.attribution.profile_str(),
                "attribution_status": record.attribution.status_str(),
            }));
            if v2_states.len() >= limit {
                break;
            }
        }
    }

    let mut v2_coverage = Vec::new();
    if has_v2_coverage {
        for record in list_v2_coverage(database_path)? {
            if !scope.matches(&record.attribution) {
                continue;
            }
            v2_coverage.push(json!({
                "collector_id": record.collector_id,
                "coverage_status": record.coverage_status,
                "observed_at": record.observed_at,
                "reason_code": record.reason_code,
                "attribution_profile": record.attribution.profile_str(),
                "attribution_status": record.attribution.status_str(),
            }));
        }
    }

    let mut result = Map::new();
    result.insert("v1_states".to_owned(), Value::Array(v1_states));
    result.insert("v1_coverage".to_owned(), Value::Array(v1_coverage));
    result.insert("v2_states".to_owned(), Value::Array(v2_states));
    result.insert("v2_coverage".to_owned(), Value::Array(v2_coverage));
    Ok(Value::Object(result))
}

fn append_audit_entry(
    audit_path: &Path,
    request: &HistoricalAccessRequest<'_>,
) -> Result<(), HistoricalAccessError> {
    if let Some(parent) = audit_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(audit_path)?;
    let entry = json!({
        "accessed_at": utc_now(),
        "access_mode": "explicit_historical",
        "surface": request.surface.as_str(),
        "requested_scope": request.scope.to_json(),
        "database_path": request.config.database_path.to_string_lossy(),
    });
    writeln!(file, "{entry}")?;
    file.sync_all()?;
    Ok(())
}
