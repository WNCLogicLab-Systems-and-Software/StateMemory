use crate::bear_views::build_bear_presentation;
use crate::profile::{Profile, ALL_PROFILES};
use crate::storage::{
    list_collector_coverage_with_profiles, list_observed_state_records_with_profiles,
    open_database_read_only, StorageError,
};
use crate::v2_storage::{list_ordinary_v2_coverage, list_ordinary_v2_states};
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};

pub const VALID_DOMAINS: &[&str] = &[
    "core",
    "desktop",
    "artifacts",
    "development",
    "gaming",
    "ai",
];
pub const MAX_COLLECTION_LIMIT: usize = 500;
pub const MAX_RELATIONSHIP_REFS_PER_ITEM: usize = 64;
pub const MAX_COMPUTER_MAP_BYTES: usize = 8 * 1024 * 1024;

pub fn parse_domains(raw: &[String]) -> Result<Vec<String>, String> {
    if raw.is_empty() {
        return Err("computer-map --domain must not be empty".to_owned());
    }
    let mut selected = BTreeSet::new();
    for entry in raw {
        if entry.trim().is_empty() {
            return Err("computer-map --domain must not be empty".to_owned());
        }
        for token in entry.split(',') {
            let domain = token.trim();
            if domain.is_empty() {
                return Err("computer-map --domain must not contain empty tokens".to_owned());
            }
            if !VALID_DOMAINS.contains(&domain) {
                return Err(format!("unsupported computer-map domain: {domain}"));
            }
            selected.insert(domain);
        }
    }
    Ok(VALID_DOMAINS
        .iter()
        .filter(|domain| selected.contains(**domain))
        .map(|domain| (*domain).to_owned())
        .collect())
}

const AI_V2_COVERAGE: &[&str] = &[
    "context-bjarki",
    "developer-toolchains",
    "ai-ollama-installed",
    "ai-ollama-running",
];

const DEVELOPMENT_V1_COVERAGE: &[&str] = &[
    "projects",
    "path",
    "nvm",
    "uv",
    "rustup",
    "project-python-environments",
    "project-descriptors",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComputerMapOptions {
    pub domains: Option<Vec<String>>,
    pub limit_per_collection: Option<usize>,
    pub profiles: Option<Vec<Profile>>,
}

pub fn build_computer_map(database_path: &Path) -> Result<Value, StorageError> {
    build_computer_map_with_options(database_path, &ComputerMapOptions::default())
}

fn count_toolchain_state_types(
    database_path: &Path,
    ordinary: bool,
) -> Result<BTreeMap<String, usize>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let has_attr =
        crate::storage::table_has_column(&connection, "v2_states", "attribution_status")?;
    let sql = if ordinary && has_attr {
        "SELECT state_type, COUNT(*) FROM v2_states
         WHERE attribution_status = 'resolved'
           AND attribution_profile = 'developer'
           AND substr(state_type, 1, 20) = 'developer-toolchain-'
         GROUP BY state_type"
    } else {
        "SELECT state_type, COUNT(*) FROM v2_states
         WHERE substr(state_type, 1, 20) = 'developer-toolchain-'
         GROUP BY state_type"
    };
    let mut stmt = connection.prepare(sql)?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut counts = BTreeMap::new();
    for row in rows {
        let (state_type, count) = row?;
        if count > 0 {
            counts.insert(state_type, count as usize);
        }
    }
    Ok(counts)
}

fn domain_allowed_by_profiles(name: &str, requested_profiles: Option<&[Profile]>) -> bool {
    let Some(requested_profiles) = requested_profiles else {
        return true;
    };
    match name {
        "core" => requested_profiles.contains(&Profile::Core),
        "development" => requested_profiles.contains(&Profile::Developer),
        "gaming" => requested_profiles.contains(&Profile::Gaming),
        "ai" => requested_profiles.contains(&Profile::Ai),
        "desktop" => requested_profiles.contains(&Profile::PersonalDesktop),
        "artifacts" => {
            requested_profiles.contains(&Profile::Developer)
                || requested_profiles.contains(&Profile::Work)
        }
        _ => false,
    }
}

pub fn build_computer_map_with_options(
    database_path: &Path,
    options: &ComputerMapOptions,
) -> Result<Value, StorageError> {
    if let Some(limit) = options.limit_per_collection {
        if limit == 0 || limit > MAX_COLLECTION_LIMIT {
            return Err(StorageError::Invalid(
                "computer-map --limit must be between 1 and 500",
            ));
        }
    }
    if let Some(requested_domains) = options.domains.as_ref() {
        if requested_domains.is_empty() {
            return Err(StorageError::Invalid(
                "computer-map --domain must not be empty",
            ));
        }
        for domain in requested_domains {
            if !VALID_DOMAINS.contains(&domain.as_str()) {
                return Err(StorageError::Invalid("unsupported computer-map domain"));
            }
        }
    }

    let is_bounded = options.domains.is_some() || options.limit_per_collection.is_some();
    let active_profiles = options.profiles.as_deref();
    let ai_enabled = active_profiles
        .map(|p| p.contains(&Profile::Ai))
        .unwrap_or(true);
    let dev_enabled = active_profiles
        .map(|p| p.contains(&Profile::Developer))
        .unwrap_or(true);
    let desktop_enabled = active_profiles
        .map(|p| p.contains(&Profile::PersonalDesktop))
        .unwrap_or(true);

    let domain_selected = |name: &str| -> bool {
        domain_allowed_by_profiles(name, active_profiles)
            && options
                .domains
                .as_ref()
                .map(|req| req.iter().any(|d| d == name))
                .unwrap_or(true)
    };
    let need_core = domain_selected("core");
    let need_desktop = domain_selected("desktop");
    let need_dev = domain_selected("development");
    let need_gaming = domain_selected("gaming");
    let need_ai = domain_selected("ai");
    let need_any_v2 = need_core || need_desktop || need_dev || need_gaming || need_ai;

    let mut acquisition_v1_truncated = BTreeSet::new();
    let mut selected_projects = None;
    let (v1_states, v1_coverage) = if need_dev {
        let states = if is_bounded {
            let bounded = crate::storage::list_observed_states_bounded(
                database_path,
                active_profiles.unwrap_or(ALL_PROFILES),
                options.limit_per_collection,
            )?;
            acquisition_v1_truncated = bounded.truncated_state_types;
            selected_projects = bounded.selected_projects;
            bounded.states
        } else {
            list_observed_state_records_with_profiles(database_path, active_profiles)?
        };
        let coverage = list_collector_coverage_with_profiles(database_path, active_profiles)?
            .into_iter()
            .filter(|(_, attr)| {
                active_profiles
                    .map(|p| attr.is_visible_in_ordinary_view(p))
                    .unwrap_or(true)
            })
            .map(|(record, _)| record)
            .collect();
        (states, coverage)
    } else {
        (Vec::new(), Vec::new())
    };

    let has_v2_states = need_any_v2 && table_exists(database_path, "v2_states")?;
    let has_v2_coverage = need_any_v2 && table_exists(database_path, "v2_collector_coverage")?;

    let state_type_for_domains = |state_type: &str| -> bool {
        if state_type == "context-bjarki"
            || state_type.starts_with("context-")
            || state_type.starts_with("personal-desktop-")
            || state_type.starts_with("desktop-")
        {
            return need_desktop
                || (state_type == "context-bjarki" && need_ai && ai_enabled && desktop_enabled);
        }
        if state_type.starts_with("gaming-") || Profile::Gaming.matches_state_type(state_type) {
            return need_gaming;
        }
        if state_type.starts_with("ai-") || Profile::Ai.matches_state_type(state_type) {
            return need_ai;
        }
        if state_type.starts_with("core-") || Profile::Core.matches_state_type(state_type) {
            return need_core;
        }
        if state_type.starts_with("developer-") || Profile::Developer.matches_state_type(state_type)
        {
            return need_dev;
        }
        false
    };
    let domain_state_filter: Option<&dyn Fn(&str) -> bool> = if options.domains.is_some() {
        Some(&state_type_for_domains)
    } else {
        None
    };

    let narrowed_v2_profiles: Option<Vec<Profile>> = active_profiles.map(|profs| {
        if options.domains.is_none() {
            return profs.to_vec();
        }
        profs
            .iter()
            .copied()
            .filter(|profile| match profile {
                Profile::Core => need_core,
                Profile::PersonalDesktop => need_desktop || need_ai,
                Profile::Developer => need_dev,
                Profile::Ai => need_ai,
                Profile::Gaming => need_gaming,
                Profile::Work => false,
            })
            .collect()
    });

    let mut acquisition_v2_truncated = BTreeSet::new();
    let scoped_v2 = if has_v2_states && is_bounded {
        let (records, truncated) = crate::v2_storage::scoped_projection_records_bounded(
            database_path,
            narrowed_v2_profiles.as_deref().unwrap_or(ALL_PROFILES),
            domain_state_filter,
            options.limit_per_collection,
            selected_projects.as_ref(),
        )?;
        acquisition_v2_truncated = truncated;
        Some(records)
    } else if has_v2_states {
        match narrowed_v2_profiles.as_deref() {
            Some([]) => None,
            Some(profs) => Some(crate::v2_storage::scoped_projection_records_filtered(
                database_path,
                profs,
                domain_state_filter,
            )?),
            None => None,
        }
    } else {
        None
    };
    let v2_states = if let Some(records) = scoped_v2.as_ref() {
        records.states.clone()
    } else if has_v2_states && narrowed_v2_profiles.is_none() {
        if let Some(filter) = domain_state_filter {
            crate::v2_storage::list_ordinary_v2_states_for_domains(database_path, filter)?
        } else {
            list_ordinary_v2_states(database_path)?
        }
    } else {
        Vec::new()
    };
    let v2_coverage: Vec<_> = if let Some(records) = scoped_v2 {
        records.coverage
    } else if has_v2_coverage && narrowed_v2_profiles.is_none() {
        list_ordinary_v2_coverage(database_path)?
            .into_iter()
            .filter(|record| {
                active_profiles
                    .map(|p| record.attribution.is_visible_in_ordinary_view(p))
                    .unwrap_or(true)
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut core_collections = BTreeMap::<String, Vec<Value>>::new();
    let mut desktop_collections = BTreeMap::<String, Vec<Value>>::new();
    let mut development_collections = BTreeMap::<String, Vec<Value>>::new();
    let mut ai_collections = BTreeMap::<String, Vec<Value>>::new();
    let mut gaming_collections = BTreeMap::<String, Vec<Value>>::new();
    let mut toolchain_counts = if has_v2_states && need_ai && ai_enabled && dev_enabled && !need_dev
    {
        count_toolchain_state_types(database_path, active_profiles.is_some())?
    } else {
        BTreeMap::<String, usize>::new()
    };

    for record in v2_states {
        if let Some(profs) = active_profiles {
            if !record.attribution.is_visible_in_ordinary_view(profs) {
                continue;
            }
        }

        if record.state_type.starts_with("developer-toolchain-") {
            *toolchain_counts
                .entry(record.state_type.clone())
                .or_default() += 1;
        }

        if record.state_type == "context-bjarki"
            || record.state_type.starts_with("context-")
            || record.state_type.starts_with("personal-desktop-")
            || record.state_type.starts_with("desktop-")
        {
            if !need_desktop
                && !(record.state_type == "context-bjarki"
                    && need_ai
                    && ai_enabled
                    && desktop_enabled)
            {
                continue;
            }
            let item = json!({
                "subject": record.subject,
                "observed_at": record.observed_at,
                "state": crate::command_failure_projection::project_state(&record.state_type, record.state),
            });
            if record.state_type == "context-bjarki" && need_ai && ai_enabled && desktop_enabled {
                ai_collections
                    .entry("context".to_owned())
                    .or_default()
                    .push(context_map_summary(&item));
            }
            if need_desktop {
                desktop_collections
                    .entry(record.state_type)
                    .or_default()
                    .push(item);
            }
            continue;
        }

        if record.state_type.starts_with("gaming-")
            || Profile::Gaming.matches_state_type(&record.state_type)
        {
            if need_gaming {
                gaming_collections
                    .entry(record.state_type.clone())
                    .or_default()
                    .push(json!({
                        "subject": record.subject,
                        "observed_at": record.observed_at,
                        "state": crate::command_failure_projection::project_state(&record.state_type, record.state),
                    }));
            }
            continue;
        }

        if record.state_type.starts_with("ai-")
            || Profile::Ai.matches_state_type(&record.state_type)
        {
            if need_ai {
                ai_collections
                    .entry(record.state_type.clone())
                    .or_default()
                    .push(json!({
                        "subject": record.subject,
                        "observed_at": record.observed_at,
                        "state": crate::command_failure_projection::project_state(&record.state_type, record.state),
                    }));
            }
            continue;
        }

        if record.state_type.starts_with("core-")
            || Profile::Core.matches_state_type(&record.state_type)
        {
            if need_core {
                core_collections
                    .entry(record.state_type.clone())
                    .or_default()
                    .push(json!({
                        "subject": record.subject,
                        "observed_at": record.observed_at,
                        "state": crate::command_failure_projection::project_state(&record.state_type, record.state),
                    }));
            }
            continue;
        }
        if need_dev
            && (record.state_type.starts_with("developer-")
                || Profile::Developer.matches_state_type(&record.state_type))
        {
            development_collections
                .entry(record.state_type.clone())
                .or_default()
                .push(json!({
                    "subject": record.subject,
                    "observed_at": record.observed_at,
                    "state": crate::command_failure_projection::project_state(&record.state_type, record.state),
                }));
        }
    }

    if need_ai && ai_enabled && dev_enabled && !toolchain_counts.is_empty() {
        let mut summary = serde_json::Map::new();
        summary.insert("state_type_counts".to_owned(), json!(toolchain_counts));
        if options.limit_per_collection.is_some() {
            summary.insert("partial".to_owned(), Value::Bool(true));
        }
        ai_collections.insert("toolchain-summary".to_owned(), vec![Value::Object(summary)]);
    }

    if need_ai && ai_enabled {
        let bear = build_bear_presentation(database_path, 50)?;
        if bear.active_profile.is_some()
            || !bear.service_health.is_empty()
            || !bear.recent_events.is_empty()
        {
            ai_collections.insert(
                "bear-provenance-summary".to_owned(),
                vec![json!({
                    "active_profile": bear.active_profile,
                    "profile_activation": bear.profile_activation,
                    "service_health": bear.service_health,
                    "recent_event_count": bear.recent_events.len(),
                })],
            );
        }
    }

    for record in v1_states {
        if let Some(profs) = active_profiles {
            if !record.attribution.is_visible_in_ordinary_view(profs) {
                continue;
            }
        }
        if matches!(
            record.state_type.as_str(),
            "project" | "runtime" | "project_environment"
        ) {
            development_collections
                .entry(format!("v1-{}", record.state_type))
                .or_default()
                .push(json!({
                    "subject": record.subject,
                    "observed_at": record.observed_at,
                    "state": crate::command_failure_projection::project_state(&record.state_type, record.state),
                }));
        }
    }

    let mut truncated_collections = BTreeSet::new();
    // Preserve empty scoped collection keys as well as the existing truncation contract.
    for state_type in acquisition_v1_truncated {
        let key = format!("v1-{state_type}");
        development_collections.entry(key.clone()).or_default();
        truncated_collections.insert(format!("development.{key}"));
    }
    for state_type in acquisition_v2_truncated {
        if state_type == "context-bjarki"
            || state_type.starts_with("context-")
            || state_type.starts_with("personal-desktop-")
            || state_type.starts_with("desktop-")
        {
            if need_desktop {
                desktop_collections.entry(state_type.clone()).or_default();
                truncated_collections.insert(format!("desktop.{state_type}"));
            }
            if state_type == "context-bjarki" && need_ai && ai_enabled && desktop_enabled {
                ai_collections.entry("context".into()).or_default();
                truncated_collections.insert("ai.context".into());
            }
        } else {
            let (domain, collections) = if state_type.starts_with("gaming-")
                || Profile::Gaming.matches_state_type(&state_type)
            {
                ("gaming", &mut gaming_collections)
            } else if state_type.starts_with("ai-") || Profile::Ai.matches_state_type(&state_type) {
                ("ai", &mut ai_collections)
            } else if state_type.starts_with("core-")
                || Profile::Core.matches_state_type(&state_type)
            {
                ("core", &mut core_collections)
            } else {
                ("development", &mut development_collections)
            };
            collections.entry(state_type.clone()).or_default();
            truncated_collections.insert(format!("{domain}.{state_type}"));
        }
    }
    sort_and_bound_collections(
        "core",
        &mut core_collections,
        options.limit_per_collection,
        is_bounded,
        &mut truncated_collections,
    );
    sort_and_bound_collections(
        "desktop",
        &mut desktop_collections,
        options.limit_per_collection,
        is_bounded,
        &mut truncated_collections,
    );
    sort_and_bound_collections(
        "development",
        &mut development_collections,
        options.limit_per_collection,
        is_bounded,
        &mut truncated_collections,
    );
    sort_and_bound_collections(
        "ai",
        &mut ai_collections,
        options.limit_per_collection,
        is_bounded,
        &mut truncated_collections,
    );
    sort_and_bound_collections(
        "gaming",
        &mut gaming_collections,
        options.limit_per_collection,
        is_bounded,
        &mut truncated_collections,
    );
    if is_bounded && !truncated_collections.is_empty() {
        if let Some(items) = ai_collections.get_mut("toolchain-summary") {
            for item in items {
                if let Some(obj) = item.as_object_mut() {
                    obj.insert("partial".to_owned(), Value::Bool(true));
                }
            }
        }
    }

    let core_coverage = v2_coverage
        .iter()
        .filter(|record| record.collector_id.starts_with("core-"))
        .map(|record| {
            json!({
                "collector_id": record.collector_id,
                "coverage_status": record.coverage_status,
                "observed_at": record.observed_at,
                "reason_code": crate::command_failure_projection::project_coverage_reason(&record.collector_id, record.reason_code.clone()),
            })
        })
        .collect::<Vec<_>>();

    let mut development_coverage = v1_coverage
        .iter()
        .filter(|record| DEVELOPMENT_V1_COVERAGE.contains(&record.collector_id.as_str()))
        .map(|record| {
            json!({
                "collector_id": record.collector_id,
                "source_namespace": "v1",
                "delivery_mode": record.delivery_mode.as_str(),
                "coverage_status": record.coverage_status.as_str(),
                "last_success_at": record.last_success_at,
                "reason_code": crate::command_failure_projection::project_coverage_reason(&record.collector_id, record.reason_code.clone()),
            })
        })
        .collect::<Vec<_>>();
    development_coverage.extend(
        v2_coverage
            .iter()
            .filter(|record| record.collector_id.starts_with("developer-"))
            .map(|record| {
                json!({
                    "collector_id": record.collector_id,
                    "source_namespace": "v2",
                    "coverage_status": record.coverage_status,
                    "observed_at": record.observed_at,
                    "reason_code": crate::command_failure_projection::project_coverage_reason(&record.collector_id, record.reason_code.clone()),
                })
            }),
    );
    development_coverage.sort_by_key(|value| {
        value
            .get("collector_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    });

    let ai_coverage = v2_coverage
        .iter()
        .filter(|record| AI_V2_COVERAGE.contains(&record.collector_id.as_str()))
        .map(|record| {
            json!({
                "collector_id": record.collector_id,
                "source_namespace": "v2",
                "coverage_status": record.coverage_status,
                "observed_at": record.observed_at,
                "reason_code": crate::command_failure_projection::project_coverage_reason(&record.collector_id, record.reason_code.clone()),
            })
        })
        .collect::<Vec<_>>();

    let gaming_coverage = v2_coverage
        .iter()
        .filter(|record| record.collector_id.starts_with("gaming-"))
        .map(|record| {
            json!({
                "collector_id": record.collector_id,
                "source_namespace": "v2",
                "coverage_status": record.coverage_status,
                "observed_at": record.observed_at,
                "reason_code": crate::command_failure_projection::project_coverage_reason(&record.collector_id, record.reason_code.clone()),
            })
        })
        .collect::<Vec<_>>();

    let core_status = aggregate_status(
        v2_coverage
            .iter()
            .filter(|record| record.collector_id.starts_with("core-"))
            .map(|record| record.coverage_status.as_str()),
    );
    let development_status = aggregate_status(
        v1_coverage
            .iter()
            .filter(|record| DEVELOPMENT_V1_COVERAGE.contains(&record.collector_id.as_str()))
            .map(|record| record.coverage_status.as_str())
            .chain(
                v2_coverage
                    .iter()
                    .filter(|record| record.collector_id.starts_with("developer-"))
                    .map(|record| record.coverage_status.as_str()),
            ),
    );
    let ai_status = aggregate_status(
        v2_coverage
            .iter()
            .filter(|record| AI_V2_COVERAGE.contains(&record.collector_id.as_str()))
            .map(|record| record.coverage_status.as_str()),
    );
    let gaming_status = aggregate_status(
        v2_coverage
            .iter()
            .filter(|record| record.collector_id.starts_with("gaming-"))
            .map(|record| record.coverage_status.as_str()),
    );

    let desktop_coverage = v2_coverage
        .iter()
        .filter(|record| {
            record.collector_id.starts_with("context-")
                || record.collector_id.starts_with("personal-desktop-")
                || record.collector_id.starts_with("desktop-")
        })
        .map(|record| {
            json!({
                "collector_id": record.collector_id,
                "source_namespace": "v2",
                "coverage_status": record.coverage_status,
                "observed_at": record.observed_at,
                "reason_code": crate::command_failure_projection::project_coverage_reason(&record.collector_id, record.reason_code.clone()),
            })
        })
        .collect::<Vec<_>>();

    let desktop_status = aggregate_status(
        v2_coverage
            .iter()
            .filter(|record| {
                record.collector_id.starts_with("context-")
                    || record.collector_id.starts_with("personal-desktop-")
                    || record.collector_id.starts_with("desktop-")
            })
            .map(|record| record.coverage_status.as_str()),
    );

    let all_domains = [
        (
            "core",
            implemented_domain(core_status, core_coverage, core_collections),
        ),
        (
            "desktop",
            if desktop_coverage.is_empty() && desktop_collections.is_empty() {
                unavailable_domain("adapter-not-implemented")
            } else {
                implemented_domain(desktop_status, desktop_coverage, desktop_collections)
            },
        ),
        ("artifacts", unavailable_domain("adapter-not-implemented")),
        (
            "development",
            implemented_domain(
                development_status,
                development_coverage,
                development_collections,
            ),
        ),
        (
            "gaming",
            if gaming_coverage.is_empty() {
                unavailable_domain("adapter-not-implemented")
            } else {
                implemented_domain(gaming_status, gaming_coverage, gaming_collections)
            },
        ),
        (
            "ai",
            implemented_domain(ai_status, ai_coverage, ai_collections),
        ),
    ];

    let mut domains_value = serde_json::Map::new();
    for (name, domain_val) in all_domains {
        if !domain_selected(name) {
            continue;
        }
        domains_value.insert(name.to_owned(), domain_val);
    }

    let mut root = serde_json::Map::new();
    root.insert(
        "protocol".to_owned(),
        Value::String("logiclab-statememory-computer-map".to_owned()),
    );
    root.insert("schema_version".to_owned(), json!(1));
    root.insert(
        "authority".to_owned(),
        Value::String("observation-only".to_owned()),
    );
    root.insert("domains".to_owned(), Value::Object(domains_value));
    if is_bounded {
        let truncated_list: Vec<String> = truncated_collections.into_iter().collect();
        root.insert(
            "bounds".to_owned(),
            json!({
                "domains": options.domains,
                "limit": options.limit_per_collection,
                "max_relationship_refs_per_item": MAX_RELATIONSHIP_REFS_PER_ITEM,
                "truncated": !truncated_list.is_empty(),
                "truncated_collections": truncated_list,
            }),
        );
    }

    let result = Value::Object(root);
    if serde_json::to_vec(&result)?.len() > MAX_COMPUTER_MAP_BYTES {
        return Err(StorageError::Invalid(
            "computer-map serialized output exceeded 8 MiB limit",
        ));
    }
    Ok(result)
}

fn context_map_summary(item: &Value) -> Value {
    let state = item.get("state").unwrap_or(&Value::Null);
    json!({
        "observed_at": item.get("observed_at").cloned().unwrap_or(Value::Null),
        "profile_id": state.pointer("/profile/profile_id").cloned().unwrap_or(Value::Null),
        "active_project_id": state.pointer("/active_project/project_id").cloned().unwrap_or(Value::Null),
        "active_project_source": state.pointer("/active_project/source").cloned().unwrap_or(Value::Null),
        "detected_project_id": state.pointer("/detected_project/project_id").cloned().unwrap_or(Value::Null),
        "detected_project_confidence": state.pointer("/detected_project/confidence").cloned().unwrap_or(Value::Null),
        "detected_project_ambiguous": state.pointer("/detected_project/ambiguous").cloned().unwrap_or(Value::Null),
        "context_health": state.pointer("/health/status").cloned().unwrap_or(Value::Null),
    })
}

fn implemented_domain(
    coverage_status: &'static str,
    coverage: Vec<Value>,
    collections: BTreeMap<String, Vec<Value>>,
) -> Value {
    json!({
        "coverage_status": coverage_status,
        "reason_code": Value::Null,
        "implemented": true,
        "coverage": coverage,
        "collections": collections,
    })
}

fn unavailable_domain(reason: &str) -> Value {
    json!({
        "coverage_status": "unavailable",
        "reason_code": reason,
        "implemented": false,
        "coverage": [],
        "collections": {},
    })
}

fn aggregate_status<'a, I>(statuses: I) -> &'static str
where
    I: Iterator<Item = &'a str>,
{
    let mut seen = false;
    let mut healthy = false;
    let mut degraded = false;
    let mut unavailable = false;

    for status in statuses {
        seen = true;
        match status {
            "healthy" => healthy = true,
            "degraded" => degraded = true,
            "unavailable" => unavailable = true,
            _ => degraded = true,
        }
    }

    if !seen {
        "unavailable"
    } else if degraded || (healthy && unavailable) {
        "degraded"
    } else if healthy {
        "healthy"
    } else {
        "unavailable"
    }
}

fn project_scoped_item_id(col_name: &str, item: &Value) -> Option<String> {
    if let Some(subject) = item.get("subject").and_then(Value::as_str) {
        if let Some(proj) = subject.strip_prefix("developer-project:") {
            return Some(proj.to_owned());
        }
        if col_name == "v1-project_environment" || col_name == "v1-project" {
            return Some(subject.to_owned());
        }
    }
    item.pointer("/state/project_id")
        .and_then(Value::as_str)
        .or_else(|| item.pointer("/state/project").and_then(Value::as_str))
        .map(ToOwned::to_owned)
}

fn cap_nested_arrays(value: &mut Value, max_refs: usize, depth_remaining: usize) -> bool {
    if depth_remaining == 0 {
        return false;
    }
    let mut truncated = false;
    match value {
        Value::Array(items) => {
            if items.len() > max_refs {
                items.truncate(max_refs);
                truncated = true;
            }
            for item in items.iter_mut() {
                if cap_nested_arrays(item, max_refs, depth_remaining - 1) {
                    truncated = true;
                }
            }
        }
        Value::Object(map) => {
            for val in map.values_mut() {
                if cap_nested_arrays(val, max_refs, depth_remaining - 1) {
                    truncated = true;
                }
            }
        }
        _ => {}
    }
    truncated
}

fn sort_and_bound_collections(
    domain_name: &str,
    collections: &mut BTreeMap<String, Vec<Value>>,
    limit: Option<usize>,
    cap_nested: bool,
    truncated_collections: &mut BTreeSet<String>,
) {
    for values in collections.values_mut() {
        values.sort_by(|left, right| {
            let left_subject = left
                .get("subject")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let right_subject = right
                .get("subject")
                .and_then(Value::as_str)
                .unwrap_or_default();
            left_subject.cmp(right_subject)
        });
    }

    let selected_projects: Option<BTreeSet<String>> = if domain_name == "development" {
        if let Some(limit) = limit {
            if let Some(projects) = collections.get_mut("v1-project") {
                if !projects.is_empty() {
                    if projects.len() > limit {
                        projects.truncate(limit);
                        truncated_collections.insert("development.v1-project".to_owned());
                    }
                    Some(
                        projects
                            .iter()
                            .filter_map(|item| item.get("subject").and_then(Value::as_str))
                            .map(ToOwned::to_owned)
                            .collect(),
                    )
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    for (col_name, values) in collections.iter_mut() {
        if let Some(selected) = selected_projects.as_ref() {
            if col_name != "v1-project" {
                let before = values.len();
                values.retain(|item| match project_scoped_item_id(col_name, item) {
                    Some(proj_id) => selected.contains(&proj_id),
                    None => true,
                });
                if values.len() < before {
                    truncated_collections.insert(format!("{domain_name}.{col_name}"));
                }
            }
        }
        if let Some(limit) = limit {
            if values.len() > limit {
                values.truncate(limit);
                truncated_collections.insert(format!("{domain_name}.{col_name}"));
            }
        }
        if cap_nested {
            for item in values.iter_mut() {
                let nested_hit = item
                    .get_mut("state")
                    .map(|state| cap_nested_arrays(state, MAX_RELATIONSHIP_REFS_PER_ITEM, 8))
                    .unwrap_or(false);
                if nested_hit {
                    if let Some(obj) = item.as_object_mut() {
                        obj.insert("relationships_truncated".to_owned(), Value::Bool(true));
                    }
                    truncated_collections.insert(format!("{domain_name}.{col_name}"));
                }
            }
        }
    }
}

pub fn render_computer_map_canvas(generated_root: &Path) -> std::io::Result<PathBuf> {
    render_computer_map_canvas_with_profiles(generated_root, ALL_PROFILES)
}

pub fn render_computer_map_canvas_with_profiles(
    generated_root: &Path,
    profiles: &[Profile],
) -> std::io::Result<PathBuf> {
    let canvas_path = generated_root.join("Computer Map.canvas");
    let mut session = crate::generated_manifest::GeneratedSession::open(generated_root)
        .map_err(std::io::Error::from)?;
    let mut available = std::collections::BTreeSet::new();
    for (path, _, profile) in crate::vault_provision::NAVIGATION_DESTINATIONS {
        if !profile.is_some_and(|p| !profiles.contains(&p))
            && session
                .target_exists(Path::new(path))
                .map_err(std::io::Error::from)?
        {
            available.insert((*path).to_owned());
        }
    }
    let content = available_canvas_content(profiles, &available);
    let _ = session
        .stage_file(
            Path::new("Computer Map.canvas"),
            content.as_bytes(),
            "canvas:computer-map",
            "core",
            &crate::generated_manifest::utc_now(),
            false,
        )
        .map_err(std::io::Error::from)?;
    session.commit().map_err(std::io::Error::from)?;
    Ok(canvas_path)
}

pub fn computer_map_canvas_content() -> String {
    computer_map_canvas_content_with_profiles(ALL_PROFILES)
}

pub fn computer_map_canvas_content_with_profiles(profiles: &[Profile]) -> String {
    let has_dev = profiles.contains(&Profile::Developer);
    let has_ai = profiles.contains(&Profile::Ai);
    let has_gaming = profiles.contains(&Profile::Gaming);

    let mut nodes = vec![
        json!({
            "id": "start-here",
            "type": "file",
            "file": "Generated/Start Here.md",
            "x": -100,
            "y": -500,
            "width": 440,
            "height": 220
        }),
        json!({
            "id": "workstation",
            "type": "file",
            "file": "Generated/Systems/Kubuntu Workstation.md",
            "x": -540,
            "y": -200,
            "width": 380,
            "height": 280,
            "color": "1"
        }),
        json!({
            "id": "provenance",
            "type": "file",
            "file": "Generated/Systems/System Provenance.md",
            "x": -540,
            "y": 160,
            "width": 380,
            "height": 260,
            "color": "6"
        }),
    ];

    if has_dev {
        nodes.push(json!({
            "id": "projects",
            "type": "file",
            "file": "Generated/Projects/Dashboard.md",
            "x": -60,
            "y": -200,
            "width": 380,
            "height": 280,
            "color": "2"
        }));
        nodes.push(json!({
            "id": "runtimes",
            "type": "text",
            "text": "## 🛠 Development Runtimes\n\nStored runtime and project-environment relationships.\nMissing and retained evidence remain explicit; activation is not inferred.\n\n[[Generated/Systems/Runtime Relationships#Runtime and environment relationships|View Runtime Relationships →]]",
            "x": -60,
            "y": 160,
            "width": 380,
            "height": 260,
            "color": "3"
        }));
    }

    if has_ai {
        nodes.push(json!({
            "id": "ai-evidence",
            "type": "file",
            "file": "Generated/Systems/AI OS Evidence.md",
            "x": 420,
            "y": -200,
            "width": 380,
            "height": 280,
            "color": "4"
        }));
    }

    if has_gaming {
        nodes.push(json!({
            "id": "gaming-context",
            "type": "file",
            "file": "Generated/Systems/Gaming Context.md",
            "x": -60,
            "y": 480,
            "width": 380,
            "height": 240,
            "color": "4"
        }));
    }

    nodes.push(json!({
        "id": "daily-today",
        "type": "file",
        "file": "Generated/Daily/Today.md",
        "x": 420,
        "y": 160,
        "width": 380,
        "height": 260,
        "color": "5"
    }));

    let mut edges = vec![
        json!({
            "id": "edge-start-workstation",
            "fromNode": "start-here",
            "fromSide": "bottom",
            "toNode": "workstation",
            "toSide": "top",
            "label": "Hardware & OS"
        }),
        json!({
            "id": "edge-workstation-provenance",
            "fromNode": "workstation",
            "fromSide": "bottom",
            "toNode": "provenance",
            "toSide": "top",
            "label": "Hardware & Package History"
        }),
    ];

    if has_dev {
        edges.push(json!({
            "id": "edge-start-projects",
            "fromNode": "start-here",
            "fromSide": "bottom",
            "toNode": "projects",
            "toSide": "top",
            "label": "Projects & Repositories"
        }));
        edges.push(json!({
            "id": "edge-workstation-runtimes",
            "fromNode": "workstation",
            "fromSide": "right",
            "toNode": "runtimes",
            "toSide": "left",
            "label": "System Runtimes"
        }));
        edges.push(json!({
            "id": "edge-projects-runtimes",
            "fromNode": "projects",
            "fromSide": "bottom",
            "toNode": "runtimes",
            "toSide": "top",
            "label": "Project Virtual Environments"
        }));
        edges.push(json!({
            "id": "edge-projects-daily",
            "fromNode": "projects",
            "fromSide": "right",
            "toNode": "daily-today",
            "toSide": "left",
            "label": "Active Work"
        }));
    } else {
        edges.push(json!({
            "id": "edge-workstation-daily",
            "fromNode": "workstation",
            "fromSide": "right",
            "toNode": "daily-today",
            "toSide": "left",
            "label": "Daily Activity"
        }));
    }

    if has_ai {
        edges.push(json!({
            "id": "edge-start-ai",
            "fromNode": "start-here",
            "fromSide": "bottom",
            "toNode": "ai-evidence",
            "toSide": "top",
            "label": "AI & Context Diagnostics"
        }));
        edges.push(json!({
            "id": "edge-ai-daily",
            "fromNode": "ai-evidence",
            "fromSide": "bottom",
            "toNode": "daily-today",
            "toSide": "top",
            "label": "Daily Activity"
        }));
    }

    if has_gaming {
        edges.push(json!({
            "id": "edge-provenance-gaming",
            "fromNode": "provenance",
            "fromSide": "bottom",
            "toNode": "gaming-context",
            "toSide": "top",
            "label": "Gaming & Graphics Context"
        }));
    }

    json!({
        "nodes": nodes,
        "edges": edges,
    })
    .to_string()
}

fn table_exists(database_path: &Path, table: &str) -> Result<bool, StorageError> {
    let connection = open_database_read_only(database_path)?;
    connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ? LIMIT 1",
            [table],
            |_row| Ok(true),
        )
        .optional()
        .map(|value| value.unwrap_or(false))
        .map_err(StorageError::from)
}

pub(crate) fn available_canvas_content(
    profiles: &[Profile],
    available: &std::collections::BTreeSet<String>,
) -> String {
    let mut canvas: Value =
        serde_json::from_str(&computer_map_canvas_content_with_profiles(profiles))
            .expect("fixed Canvas schema");
    for node in canvas["nodes"].as_array_mut().unwrap() {
        if node["type"] == "file" {
            let exists = node["file"]
                .as_str()
                .and_then(|p| p.strip_prefix("Generated/"))
                .is_some_and(|p| available.contains(p));
            if !exists {
                let name = node["id"].as_str().unwrap_or("view").to_owned();
                node["type"] = json!("text");
                node.as_object_mut().unwrap().remove("file");
                node["text"]=json!(format!("{name}: evidence/view unavailable under the current profile. No observation is established."));
            }
        } else if node["id"] == "runtimes"
            && !available.contains("Systems/Runtime Relationships.md")
        {
            node["text"]=json!("Runtime Relationships view unavailable; activation and compatibility are not inferred.");
        }
    }
    let ids: std::collections::BTreeSet<String> = canvas["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["id"].as_str().map(str::to_owned))
        .collect();
    canvas["edges"].as_array_mut().unwrap().retain(|e| {
        e["fromNode"].as_str().is_some_and(|id| ids.contains(id))
            && e["toNode"].as_str().is_some_and(|id| ids.contains(id))
    });
    serde_json::to_string_pretty(&canvas).expect("fixed Canvas serialization")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
    use crate::storage::{
        initialize_database, put_collector_coverage, put_observed_state, record_external_event,
        NewExternalEvent,
    };
    use crate::v2_storage::{initialize_v2_extension, put_v2_coverage, put_v2_state};
    use serde_json::json;
    use tempfile::tempdir;

    #[test]
    fn computer_map_groups_existing_core_and_development_state() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_observed_state(
            &database,
            "project",
            "demo",
            "2026-09-21T01:00:00Z",
            &json!({"name": "demo", "path": "/example/demo", "types": ["rust"]}),
        )
        .unwrap();
        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-09-21T01:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();

        put_v2_state(
            &database,
            "core-os",
            "system:os",
            "2026-09-21T01:00:00Z",
            &json!({"kernel_release": "7.0.0-31-generic"}),
        )
        .unwrap();
        put_v2_coverage(
            &database,
            "core-os",
            "healthy",
            "2026-09-21T01:00:00Z",
            None,
        )
        .unwrap();

        put_v2_state(
            &database,
            "developer-descriptors",
            "developer-project:demo",
            "2026-09-21T01:00:00Z",
            &json!({"project_id": "demo", "descriptors": []}),
        )
        .unwrap();
        put_v2_coverage(
            &database,
            "developer-descriptors",
            "healthy",
            "2026-09-21T01:00:00Z",
            None,
        )
        .unwrap();

        let map = build_computer_map(&database).unwrap();

        assert_eq!(map["protocol"], "logiclab-statememory-computer-map");
        assert_eq!(map["domains"]["core"]["coverage_status"], "healthy");
        assert_eq!(
            map["domains"]["core"]["collections"]["core-os"][0]["subject"],
            "system:os"
        );
        assert_eq!(
            map["domains"]["development"]["collections"]["v1-project"][0]["subject"],
            "demo"
        );
        assert_eq!(
            map["domains"]["development"]["collections"]["developer-descriptors"][0]["subject"],
            "developer-project:demo"
        );
        assert_eq!(map["domains"]["gaming"]["coverage_status"], "unavailable");
        assert_eq!(
            map["domains"]["gaming"]["reason_code"],
            "adapter-not-implemented"
        );
    }

    #[test]
    fn computer_map_ai_domain_uses_bounded_durable_summaries() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_v2_state(
            &database,
            "context-bjarki",
            "bjarki-context",
            "2026-09-22T22:00:00Z",
            &json!({
                "machine": {
                    "id": "gaming-pc",
                    "recognition": "automatic",
                    "enrollment_status": "enrolled"
                },
                "profile": {"profile_id": "development"},
                "active_project": {
                    "project_id": "logiclab-statememory",
                    "source": "explicit",
                    "confidence": "authoritative"
                },
                "detected_project": {
                    "project_id": "logiclab-statememory",
                    "confidence": "high",
                    "ambiguous": false
                },
                "health": {"status": "current"}
            }),
        )
        .unwrap();
        put_v2_coverage(
            &database,
            "context-bjarki",
            "healthy",
            "2026-09-22T22:00:00Z",
            None,
        )
        .unwrap();

        put_v2_state(
            &database,
            "developer-toolchain-mise",
            "mise:node",
            "2026-09-22T22:00:00Z",
            &json!({
                "tool": "node",
                "version": "22.14.0"
            }),
        )
        .unwrap();
        put_v2_coverage(
            &database,
            "developer-toolchains",
            "degraded",
            "2026-09-22T22:00:00Z",
            Some("mise-partial"),
        )
        .unwrap();

        let bear_details = json!({
            "previous_profile": "balanced",
            "profile": "performance",
            "activation": "manual"
        });
        record_external_event(
            &database,
            NewExternalEvent {
                occurred_at: "2026-09-22T22:00:01Z",
                recorded_at: "2026-09-22T22:00:01Z",
                event_type: "profile.activated",
                category: "operating-profile",
                subject: "BEAR",
                source: "bear",
                observation_type: "reported",
                confidence: "direct",
                source_event_id: "computer-map-ai-bear-profile",
                before_state: None,
                after_state: None,
                details: Some(&bear_details),
            },
        )
        .unwrap();

        let map = build_computer_map(&database).unwrap();
        let ai = &map["domains"]["ai"];

        assert_eq!(ai["implemented"], true);
        assert_eq!(ai["coverage_status"], "degraded");
        assert_eq!(ai["collections"]["context"][0]["profile_id"], "development");
        assert_eq!(
            ai["collections"]["context"][0]["active_project_id"],
            "logiclab-statememory"
        );
        assert_eq!(
            ai["collections"]["toolchain-summary"][0]["state_type_counts"]
                ["developer-toolchain-mise"],
            1
        );
        assert_eq!(
            ai["collections"]["bear-provenance-summary"][0]["active_profile"],
            "performance"
        );
        assert_eq!(
            ai["collections"]["bear-provenance-summary"][0]["recent_event_count"],
            1
        );

        let serialized = serde_json::to_string(ai).unwrap();
        assert!(!serialized.contains("gaming-pc"));
        assert!(!serialized.contains("22.14.0"));
        assert!(!serialized.contains("previous_profile"));
        assert!(!serialized.contains("/private/"));
    }

    #[test]
    fn computer_map_ai_domain_projects_bounded_local_ai_state() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_v2_state(
            &database,
            "ai-ollama-model",
            "ollama:qwen:test",
            "2026-09-23T00:00:00Z",
            &json!({
                "model": "qwen:test",
                "digest": "abc123",
                "size_bytes": 1234,
                "modified_at": "2026-09-23T00:00:00Z",
                "format": "gguf",
                "family": "qwen",
                "families": ["qwen"],
                "parameter_size": "3B",
                "quantization_level": "Q4_K_M"
            }),
        )
        .unwrap();
        put_v2_coverage(
            &database,
            "ai-ollama-installed",
            "healthy",
            "2026-09-23T00:00:00Z",
            None,
        )
        .unwrap();
        put_v2_coverage(
            &database,
            "ai-ollama-running",
            "healthy",
            "2026-09-23T00:00:00Z",
            None,
        )
        .unwrap();

        let map = build_computer_map(&database).unwrap();
        let ai = &map["domains"]["ai"];

        assert_eq!(ai["implemented"], true);
        assert_eq!(ai["coverage_status"], "healthy");
        assert_eq!(
            ai["collections"]["ai-ollama-model"][0]["state"]["model"],
            "qwen:test"
        );

        let serialized = serde_json::to_string(ai).unwrap();
        assert!(!serialized.contains("prompt"));
        assert!(!serialized.contains("response"));
        assert!(!serialized.contains("template"));
        assert!(!serialized.contains("model_path"));
    }

    #[test]
    fn computer_map_does_not_require_v2_namespace() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-09-21T01:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();

        let map = build_computer_map(&database).unwrap();

        assert_eq!(map["domains"]["core"]["coverage_status"], "unavailable");
        assert_eq!(map["domains"]["development"]["coverage_status"], "healthy");
        assert_eq!(map["domains"]["ai"]["implemented"], true);
        assert_eq!(map["domains"]["ai"]["coverage_status"], "unavailable");
        assert_eq!(map["domains"]["ai"]["collections"], json!({}));
        assert!(!table_exists(&database, "v2_states").unwrap());
    }

    #[test]
    fn computer_map_options_filters_domains_and_truncates_collections() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        for i in 1..=3 {
            put_v2_state(
                &database,
                "core-os",
                &format!("system:os:{i}"),
                "2026-09-21T01:00:00Z",
                &json!({"kernel_release": format!("7.0.0-{i}")}),
            )
            .unwrap();
        }

        let options = ComputerMapOptions {
            domains: Some(vec!["core".to_owned()]),
            limit_per_collection: Some(2),
            ..Default::default()
        };
        let map = build_computer_map_with_options(&database, &options).unwrap();
        let domains = map["domains"].as_object().unwrap();
        assert!(domains.contains_key("core"));
        assert!(!domains.contains_key("development"));
        assert!(!domains.contains_key("ai"));

        let os_items = map["domains"]["core"]["collections"]["core-os"]
            .as_array()
            .unwrap();
        assert_eq!(os_items.len(), 2);
    }

    #[test]
    fn computer_map_canvas_renders_valid_obsidian_canvas() {
        let root = tempdir().unwrap();
        let generated_root = root.path().join("Generated");
        let canvas_file = render_computer_map_canvas(&generated_root).unwrap();

        assert!(canvas_file.is_file());
        let raw = fs::read_to_string(&canvas_file).unwrap();
        let canvas: Value = serde_json::from_str(&raw).unwrap();
        let nodes = canvas["nodes"].as_array().unwrap();
        let edges = canvas["edges"].as_array().unwrap();

        assert!(nodes.len() >= 6);
        assert!(edges.len() >= 6);
        assert!(nodes.iter().any(|n| n["id"] == "start-here"));
        assert!(nodes.iter().any(|n| n["id"] == "workstation"));
        assert!(nodes.iter().any(|n| n["id"] == "projects"));
        assert!(edges.iter().any(|e| e["id"] == "edge-start-workstation"));
    }

    #[test]
    fn computer_map_canvas_omits_nodes_for_disabled_profiles() {
        let root = tempdir().unwrap();
        let generated_root = root.path().join("Generated");
        let canvas_file =
            render_computer_map_canvas_with_profiles(&generated_root, &[Profile::Core]).unwrap();

        assert!(canvas_file.is_file());
        let raw = fs::read_to_string(&canvas_file).unwrap();
        let canvas: Value = serde_json::from_str(&raw).unwrap();
        let nodes = canvas["nodes"].as_array().unwrap();
        let edges = canvas["edges"].as_array().unwrap();

        assert!(nodes.iter().any(|n| n["id"] == "start-here"));
        assert!(nodes.iter().any(|n| n["id"] == "workstation"));
        assert!(!nodes.iter().any(|n| n["id"] == "projects"));
        assert!(!nodes.iter().any(|n| n["id"] == "runtimes"));
        assert!(!nodes.iter().any(|n| n["id"] == "ai-evidence"));
        assert!(!edges.iter().any(|e| e["id"] == "edge-start-projects"));
        assert!(!edges.iter().any(|e| e["id"] == "edge-start-ai"));
    }

    #[test]
    fn gaming_domain_becomes_implemented_when_gaming_coverage_present() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_v2_coverage(
            &database,
            "gaming-platform",
            "healthy",
            "2026-09-22T22:30:00Z",
            None,
        )
        .unwrap();

        put_v2_state(
            &database,
            "gaming-platform",
            "platform:steam:native",
            "2026-09-22T22:30:00Z",
            &json!({"install_type": "native", "installed": true}),
        )
        .unwrap();

        let map = build_computer_map(&database).unwrap();
        let gaming = &map["domains"]["gaming"];
        assert_eq!(gaming["implemented"], true);
        assert_eq!(gaming["coverage_status"], "healthy");
        let collections = gaming["collections"]["gaming-platform"].as_array().unwrap();
        assert_eq!(collections.len(), 1);
        assert_eq!(collections[0]["subject"], "platform:steam:native");
    }
}
