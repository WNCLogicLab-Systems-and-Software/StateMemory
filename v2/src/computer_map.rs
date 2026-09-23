use crate::bear_views::build_bear_presentation;
use crate::storage::{
    list_collector_coverage, list_observed_state_records, open_database_read_only, StorageError,
};
use crate::v2_storage::{list_all_v2_states, list_v2_coverage};
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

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

pub fn build_computer_map(database_path: &Path) -> Result<Value, StorageError> {
    let v1_states = list_observed_state_records(database_path)?;
    let v1_coverage = list_collector_coverage(database_path)?;

    let has_v2_states = table_exists(database_path, "v2_states")?;
    let has_v2_coverage = table_exists(database_path, "v2_collector_coverage")?;

    let v2_states = if has_v2_states {
        list_all_v2_states(database_path)?
    } else {
        Vec::new()
    };
    let v2_coverage = if has_v2_coverage {
        list_v2_coverage(database_path)?
    } else {
        Vec::new()
    };

    let mut core_collections = BTreeMap::<String, Vec<Value>>::new();
    let mut development_collections = BTreeMap::<String, Vec<Value>>::new();
    let mut ai_collections = BTreeMap::<String, Vec<Value>>::new();
    let mut toolchain_counts = BTreeMap::<String, usize>::new();

    for record in v2_states {
        let item = json!({
            "subject": record.subject,
            "observed_at": record.observed_at,
            "state": record.state,
        });

        if record.state_type == "context-bjarki" {
            ai_collections
                .entry("context".to_owned())
                .or_default()
                .push(context_map_summary(&item));
        }

        if record.state_type.starts_with("developer-toolchain-") {
            *toolchain_counts
                .entry(record.state_type.clone())
                .or_default() += 1;
        }

        if record.state_type.starts_with("ai-") {
            ai_collections
                .entry(record.state_type)
                .or_default()
                .push(item);
            continue;
        }

        if record.state_type.starts_with("core-") {
            core_collections
                .entry(record.state_type)
                .or_default()
                .push(item);
        } else if record.state_type.starts_with("developer-") {
            development_collections
                .entry(record.state_type)
                .or_default()
                .push(item);
        }
    }

    if !toolchain_counts.is_empty() {
        ai_collections.insert(
            "toolchain-summary".to_owned(),
            vec![json!({
                "state_type_counts": toolchain_counts,
            })],
        );
    }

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

    for record in v1_states {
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
                    "state": record.state,
                }));
        }
    }

    sort_collections(&mut core_collections);
    sort_collections(&mut development_collections);
    sort_collections(&mut ai_collections);

    let core_coverage = v2_coverage
        .iter()
        .filter(|record| record.collector_id.starts_with("core-"))
        .map(|record| {
            json!({
                "collector_id": record.collector_id,
                "coverage_status": record.coverage_status,
                "observed_at": record.observed_at,
                "reason_code": record.reason_code,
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
                "reason_code": record.reason_code,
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
                    "reason_code": record.reason_code,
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
                "reason_code": record.reason_code,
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

    Ok(json!({
        "protocol": "logiclab-statememory-computer-map",
        "schema_version": 1,
        "authority": "observation-only",
        "domains": {
            "core": implemented_domain(core_status, core_coverage, core_collections),
            "desktop": unavailable_domain("adapter-not-implemented"),
            "artifacts": unavailable_domain("adapter-not-implemented"),
            "development": implemented_domain(
                development_status,
                development_coverage,
                development_collections,
            ),
            "gaming": unavailable_domain("adapter-not-implemented"),
            "ai": implemented_domain(ai_status, ai_coverage, ai_collections),
        }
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

fn sort_collections(collections: &mut BTreeMap<String, Vec<Value>>) {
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
}
