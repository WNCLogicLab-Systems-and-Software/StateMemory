use crate::bear_views::build_bear_presentation;
use crate::profile::{Profile, ALL_PROFILES};
use crate::storage::{
    list_collector_coverage_with_profiles, list_observed_state_records_with_profiles,
    open_database_read_only, StorageError,
};
use crate::v2_storage::{list_ordinary_v2_coverage, list_ordinary_v2_states};
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::collections::BTreeMap;
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};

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

pub fn build_computer_map_with_options(
    database_path: &Path,
    options: &ComputerMapOptions,
) -> Result<Value, StorageError> {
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

    let v1_states = list_observed_state_records_with_profiles(database_path, active_profiles)?;
    let v1_coverage_all = list_collector_coverage_with_profiles(database_path, active_profiles)?;
    let v1_coverage: Vec<_> = v1_coverage_all
        .into_iter()
        .filter(|(_, attr)| {
            active_profiles
                .map(|p| attr.is_visible_in_ordinary_view(p))
                .unwrap_or(true)
        })
        .map(|(record, _)| record)
        .collect();

    let has_v2_states = table_exists(database_path, "v2_states")?;
    let has_v2_coverage = table_exists(database_path, "v2_collector_coverage")?;

    let scoped_v2 = if has_v2_states {
        active_profiles
            .map(|p| crate::v2_storage::scoped_projection_records(database_path, p))
            .transpose()?
    } else {
        None
    };
    let v2_states = if let Some(records) = scoped_v2.as_ref() {
        records.states.clone()
    } else if has_v2_states {
        list_ordinary_v2_states(database_path)?
    } else {
        Vec::new()
    };
    let v2_coverage: Vec<_> = if let Some(records) = scoped_v2 {
        records.coverage
    } else if has_v2_coverage {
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
    let mut toolchain_counts = BTreeMap::<String, usize>::new();

    for record in v2_states {
        if let Some(profs) = active_profiles {
            if !record.attribution.is_visible_in_ordinary_view(profs) {
                continue;
            }
        }
        let item = json!({
            "subject": record.subject,
            "observed_at": record.observed_at,
            "state": crate::command_failure_projection::project_state(&record.state_type, record.state),
        });

        if record.state_type == "context-bjarki"
            || record.state_type.starts_with("context-")
            || record.state_type.starts_with("personal-desktop-")
            || record.state_type.starts_with("desktop-")
        {
            if record.state_type == "context-bjarki" && ai_enabled && desktop_enabled {
                ai_collections
                    .entry("context".to_owned())
                    .or_default()
                    .push(context_map_summary(&item));
            }
            desktop_collections
                .entry(record.state_type)
                .or_default()
                .push(item);
            continue;
        }

        if record.state_type.starts_with("developer-toolchain-") {
            *toolchain_counts
                .entry(record.state_type.clone())
                .or_default() += 1;
        }

        if record.state_type.starts_with("gaming-")
            || Profile::Gaming.matches_state_type(&record.state_type)
        {
            gaming_collections
                .entry(record.state_type)
                .or_default()
                .push(item);
            continue;
        }

        if record.state_type.starts_with("ai-")
            || Profile::Ai.matches_state_type(&record.state_type)
        {
            ai_collections
                .entry(record.state_type)
                .or_default()
                .push(item);
            continue;
        }

        if record.state_type.starts_with("core-")
            || Profile::Core.matches_state_type(&record.state_type)
        {
            core_collections
                .entry(record.state_type)
                .or_default()
                .push(item);
        } else if record.state_type.starts_with("developer-")
            || Profile::Developer.matches_state_type(&record.state_type)
        {
            development_collections
                .entry(record.state_type)
                .or_default()
                .push(item);
        }
    }

    if ai_enabled && dev_enabled && !toolchain_counts.is_empty() {
        ai_collections.insert(
            "toolchain-summary".to_owned(),
            vec![json!({
                "state_type_counts": toolchain_counts,
            })],
        );
    }

    if ai_enabled {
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

    sort_collections(&mut core_collections, options.limit_per_collection);
    sort_collections(&mut desktop_collections, options.limit_per_collection);
    sort_collections(&mut development_collections, options.limit_per_collection);
    sort_collections(&mut ai_collections, options.limit_per_collection);
    sort_collections(&mut gaming_collections, options.limit_per_collection);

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
        if let Some(requested_profiles) = options.profiles.as_ref() {
            let allowed = match name {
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
            };
            if !allowed {
                continue;
            }
        }
        if let Some(requested) = options.domains.as_ref() {
            if !requested.iter().any(|d| d == name) {
                continue;
            }
        }
        domains_value.insert(name.to_owned(), domain_val);
    }

    Ok(json!({
        "protocol": "logiclab-statememory-computer-map",
        "schema_version": 1,
        "authority": "observation-only",
        "domains": Value::Object(domains_value)
    }))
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

fn sort_collections(collections: &mut BTreeMap<String, Vec<Value>>, limit: Option<usize>) {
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
        if let Some(limit) = limit {
            values.truncate(limit);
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
    let content = computer_map_canvas_content_with_profiles(profiles);
    let mut session = crate::generated_manifest::GeneratedSession::open(generated_root)
        .map_err(std::io::Error::from)?;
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
            "text": "## 🛠 Development Runtimes\n\nTracked runtime environments:\n- Python, Rust, Node/NVM, UV\n- Isolated Project Virtual Environments\n\n[[Generated/Systems/Kubuntu Workstation#Runtimes|View Runtimes in Workstation →]]",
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
