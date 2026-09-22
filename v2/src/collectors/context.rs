use chrono::DateTime;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const CONTEXT_COLLECTOR_ID: &str = "context-bjarki";
pub const CONTEXT_STATE_TYPE: &str = "context-bjarki";
pub const CONTEXT_STATE_SUBJECT: &str = "bjarki-context";
pub const CONTEXT_SNAPSHOT_MAX_BYTES: usize = 1024 * 1024;
const CONTEXT_SNAPSHOT_MAX_RAW_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 512;

const SNAPSHOT_SECTIONS: &[&str] = &[
    "activity",
    "machine",
    "project",
    "workspace",
    "evidence",
    "health",
];
const HEALTH_STATUSES: &[&str] = &["current", "stale", "degraded", "unavailable", "unknown"];
const DETECTION_CONFIDENCE: &[&str] = &["high", "medium", "low", "unknown"];
const FORBIDDEN_KEY_FRAGMENTS: &[&str] = &[
    "password",
    "token",
    "cookie",
    "authorization",
    "private_key",
    "fingerprint",
];
const FORBIDDEN_KEYS: &[&str] = &[
    "raw_dmi",
    "raw_hardware_id",
    "window_title",
    "terminal_command",
    "terminal_history",
    "terminal_output",
    "browser_url",
    "browser_history",
    "clipboard",
    "document_content",
    "file_content",
    "prompt",
    "response",
    "message",
    "password",
    "token",
    "cookie",
    "authorization",
    "private_key",
    "env",
    "environment",
];

#[derive(Debug, Clone, PartialEq)]
pub struct ContextCollectorResult {
    pub collector_id: String,
    pub coverage_status: String,
    pub reason_code: Option<String>,
    pub projection: Option<Value>,
}

impl ContextCollectorResult {
    fn healthy(projection: Value) -> Self {
        Self {
            collector_id: CONTEXT_COLLECTOR_ID.to_owned(),
            coverage_status: "healthy".to_owned(),
            reason_code: None,
            projection: Some(projection),
        }
    }

    fn degraded(reason_code: &str) -> Self {
        Self {
            collector_id: CONTEXT_COLLECTOR_ID.to_owned(),
            coverage_status: "degraded".to_owned(),
            reason_code: Some(reason_code.to_owned()),
            projection: None,
        }
    }

    fn unavailable(reason_code: &str) -> Self {
        Self {
            collector_id: CONTEXT_COLLECTOR_ID.to_owned(),
            coverage_status: "unavailable".to_owned(),
            reason_code: Some(reason_code.to_owned()),
            projection: None,
        }
    }
}

pub fn default_context_snapshot_path() -> PathBuf {
    if let Some(state_home) = std::env::var_os("XDG_STATE_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(state_home)
            .join("bjarki")
            .join("context")
            .join("current-v1.json");
    }

    let home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    home.join(".local")
        .join("state")
        .join("bjarki")
        .join("context")
        .join("current-v1.json")
}

pub fn collect_context_snapshot(path: &Path) -> ContextCollectorResult {
    let metadata = match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return ContextCollectorResult::unavailable("context-snapshot-not-file"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return ContextCollectorResult::unavailable("context-snapshot-unavailable");
        }
        Err(_) => return ContextCollectorResult::unavailable("context-snapshot-read-failed"),
    };

    if metadata.len() > CONTEXT_SNAPSHOT_MAX_RAW_BYTES {
        return ContextCollectorResult::degraded("context-snapshot-too-large");
    }

    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return ContextCollectorResult::unavailable("context-snapshot-read-failed"),
    };
    let value = match serde_json::from_slice::<Value>(&bytes) {
        Ok(value) => value,
        Err(_) => return ContextCollectorResult::degraded("context-snapshot-json-invalid"),
    };

    let compact = match serde_json::to_vec(&value) {
        Ok(compact) => compact,
        Err(_) => return ContextCollectorResult::degraded("context-snapshot-json-invalid"),
    };
    if compact.len() > CONTEXT_SNAPSHOT_MAX_BYTES {
        return ContextCollectorResult::degraded("context-snapshot-too-large");
    }

    if has_forbidden_key(&value) {
        return ContextCollectorResult::degraded("context-snapshot-private-field");
    }
    if validate_snapshot_contract(&value).is_err() {
        return ContextCollectorResult::degraded("context-snapshot-contract-invalid");
    }

    match semantic_projection(&value) {
        Ok(projection) => ContextCollectorResult::healthy(projection),
        Err(_) => ContextCollectorResult::degraded("context-snapshot-semantic-invalid"),
    }
}

pub fn context_preview_to_json(result: &ContextCollectorResult) -> Value {
    json!({
        "collector_id": result.collector_id,
        "coverage_status": result.coverage_status,
        "reason_code": result.reason_code,
        "projection": result.projection,
    })
}

fn validate_snapshot_contract(value: &Value) -> Result<(), ()> {
    let object = value.as_object().ok_or(())?;
    let mut expected = vec![
        "protocol",
        "schema_version",
        "context_id",
        "generated_at",
    ];
    expected.extend(SNAPSHOT_SECTIONS);
    if object.len() != expected.len()
        || expected
            .iter()
            .any(|field| !object.contains_key(*field))
    {
        return Err(());
    }

    if object.get("protocol").and_then(Value::as_str) != Some("bjarki-context")
        || object.get("schema_version").and_then(Value::as_i64) != Some(1)
    {
        return Err(());
    }

    let context_id = object.get("context_id").and_then(Value::as_str).ok_or(())?;
    if !context_id.starts_with("ctx-") || bounded_text(context_id).is_none() {
        return Err(());
    }

    let generated_at = object
        .get("generated_at")
        .and_then(Value::as_str)
        .ok_or(())?;
    if !generated_at.ends_with('Z') || DateTime::parse_from_rfc3339(generated_at).is_err() {
        return Err(());
    }

    for section in SNAPSHOT_SECTIONS {
        if !object.get(*section).is_some_and(Value::is_object) {
            return Err(());
        }
    }

    Ok(())
}

fn semantic_projection(snapshot: &Value) -> Result<Value, ()> {
    let root = snapshot.as_object().ok_or(())?;
    let activity = section(root, "activity")?;
    let machine = section(root, "machine")?;
    let project = section(root, "project")?;
    let health = section(root, "health")?;

    let machine_id = optional_bounded_text(machine.get("id"))?;
    let recognition = machine
        .get("recognition")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let enrollment_status = machine
        .get("enrollment_status")
        .and_then(Value::as_str)
        .unwrap_or("unknown");

    if machine_id.is_none() {
        if recognition != "unknown" || enrollment_status != "unknown" {
            return Err(());
        }
    } else if recognition != "automatic" || enrollment_status != "enrolled" {
        return Err(());
    }

    let activity_id = match activity.get("id") {
        Some(Value::String(value)) if value.is_empty() => None,
        value => optional_bounded_text(value)?,
    };
    let profile_id = activity
        .get("profile_id")
        .and_then(Value::as_str)
        .unwrap_or("generic");
    let profile_id = bounded_text(profile_id).ok_or(())?;

    let active = active_project_projection(project.get("active"))?;
    let ambiguous = project
        .get("ambiguous")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let detected = detected_project_projection(project.get("detected"), ambiguous)?;

    let health_projection = health_projection(health)?;

    Ok(json!({
        "machine": {
            "id": machine_id,
            "recognition": recognition,
            "enrollment_status": enrollment_status,
        },
        "activity": {
            "id": activity_id,
        },
        "profile": {
            "profile_id": profile_id,
        },
        "active_project": active,
        "detected_project": detected,
        "health": health_projection,
    }))
}

fn active_project_projection(value: Option<&Value>) -> Result<Value, ()> {
    let Some(value) = value else {
        return Ok(json!({
            "project_id": null,
            "source": null,
            "confidence": null,
        }));
    };
    if value.is_null() {
        return Ok(json!({
            "project_id": null,
            "source": null,
            "confidence": null,
        }));
    }

    let object = value.as_object().ok_or(())?;
    let project_id = optional_bounded_text(object.get("id"))?;
    let source = object.get("source").and_then(Value::as_str);
    let confidence = object.get("confidence").and_then(Value::as_str);

    let Some(project_id) = project_id else {
        if source.is_some() || confidence.is_some() {
            return Err(());
        }
        return Ok(json!({
            "project_id": null,
            "source": null,
            "confidence": null,
        }));
    };

    let valid = matches!(
        (source, confidence),
        (Some("explicit"), Some("authoritative")) | (Some("detected"), Some("high"))
    );
    if !valid {
        return Err(());
    }

    Ok(json!({
        "project_id": project_id,
        "source": source,
        "confidence": confidence,
    }))
}

fn detected_project_projection(value: Option<&Value>, ambiguous: bool) -> Result<Value, ()> {
    let Some(value) = value else {
        return Ok(json!({
            "project_id": null,
            "confidence": "unknown",
            "ambiguous": ambiguous,
        }));
    };
    if value.is_null() {
        return Ok(json!({
            "project_id": null,
            "confidence": "unknown",
            "ambiguous": ambiguous,
        }));
    }

    let object = value.as_object().ok_or(())?;
    let project_id = optional_bounded_text(object.get("id"))?;
    let confidence = object
        .get("confidence")
        .and_then(Value::as_str)
        .unwrap_or("unknown");

    let Some(project_id) = project_id else {
        if confidence != "unknown" {
            return Err(());
        }
        return Ok(json!({
            "project_id": null,
            "confidence": "unknown",
            "ambiguous": ambiguous,
        }));
    };

    if !DETECTION_CONFIDENCE.contains(&confidence) || confidence == "unknown" {
        return Err(());
    }

    Ok(json!({
        "project_id": project_id,
        "confidence": confidence,
        "ambiguous": ambiguous,
    }))
}

fn health_projection(health: &Map<String, Value>) -> Result<Value, ()> {
    let mut projected = Map::new();
    for key in ["status", "activity", "machine", "project", "detectors"] {
        let status = health
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        if !HEALTH_STATUSES.contains(&status) {
            return Err(());
        }
        projected.insert(key.to_owned(), Value::String(status.to_owned()));
    }
    Ok(Value::Object(projected))
}

fn section<'a>(root: &'a Map<String, Value>, key: &str) -> Result<&'a Map<String, Value>, ()> {
    root.get(key).and_then(Value::as_object).ok_or(())
}

fn optional_bounded_text(value: Option<&Value>) -> Result<Option<String>, ()> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => bounded_text(value).map(Some).ok_or(()),
        _ => Err(()),
    }
}

fn bounded_text(value: &str) -> Option<String> {
    if value.is_empty()
        || value.len() > MAX_TEXT_BYTES
        || value.chars().any(char::is_control)
    {
        return None;
    }
    Some(value.to_owned())
}

fn has_forbidden_key(value: &Value) -> bool {
    match value {
        Value::Object(object) => object.iter().any(|(key, nested)| {
            let normalized = key.trim().to_ascii_lowercase().replace('-', "_");
            FORBIDDEN_KEYS.contains(&normalized.as_str())
                || FORBIDDEN_KEY_FRAGMENTS
                    .iter()
                    .any(|fragment| normalized.contains(fragment))
                || has_forbidden_key(nested)
        }),
        Value::Array(items) => items.iter().any(has_forbidden_key),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn valid_snapshot() -> Value {
        json!({
            "protocol": "bjarki-context",
            "schema_version": 1,
            "context_id": "ctx-fixture",
            "generated_at": "2026-08-20T06:00:00Z",
            "activity": {
                "id": "activity-dev",
                "name": "Development",
                "profile_id": "development",
                "source": "kde",
                "observed_at": "2026-08-20T06:00:00Z"
            },
            "machine": {
                "id": "gaming-pc",
                "display_name": "Gaming PC",
                "recognition": "automatic",
                "enrollment_status": "enrolled",
                "hardware_profile": {}
            },
            "project": {
                "active": null,
                "detected": null,
                "mismatch": false,
                "ambiguous": false
            },
            "workspace": {
                "profile_id": "development",
                "mode": "development",
                "preferred_tools": [],
                "restore_profile": "development-default"
            },
            "evidence": {
                "project_detection": {
                    "confidence": "unknown",
                    "signals": [],
                    "last_updated": "2026-08-20T06:00:00Z"
                }
            },
            "health": {
                "status": "current",
                "activity": "current",
                "machine": "current",
                "project": "unknown",
                "detectors": "current"
            }
        })
    }

    fn write_snapshot(root: &Path, value: &Value) -> PathBuf {
        let path = root.join("current-v1.json");
        fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
        path
    }

    #[test]
    fn reduces_current_snapshot_to_bounded_semantics() {
        let root = tempdir().unwrap();
        let mut snapshot = valid_snapshot();
        snapshot["project"]["active"] = json!({
            "id": "workbenchos",
            "name": "WorkbenchOS",
            "root": "/home/user/Projects/WorkbenchOS",
            "source": "explicit",
            "confidence": "authoritative",
            "selected_at": "2026-08-20T06:00:00Z"
        });
        snapshot["project"]["detected"] = json!({
            "id": "logiclab-statememory",
            "name": "StateMemory",
            "confidence": "medium",
            "score": 72,
            "signals": ["process_cwd", "git_repository"]
        });
        snapshot["project"]["ambiguous"] = true;
        snapshot["machine"]["hardware_profile"] = json!({
            "class": "desktop",
            "vendor_model": "producer-defined"
        });

        let path = write_snapshot(root.path(), &snapshot);
        let result = collect_context_snapshot(&path);

        assert_eq!(result.coverage_status, "healthy");
        let projection = result.projection.unwrap();
        assert_eq!(projection["machine"]["id"], "gaming-pc");
        assert_eq!(projection["activity"]["id"], "activity-dev");
        assert_eq!(projection["profile"]["profile_id"], "development");
        assert_eq!(projection["active_project"]["project_id"], "workbenchos");
        assert_eq!(projection["active_project"]["source"], "explicit");
        assert_eq!(projection["detected_project"]["project_id"], "logiclab-statememory");
        assert_eq!(projection["detected_project"]["confidence"], "medium");
        assert_eq!(projection["detected_project"]["ambiguous"], true);

        let serialized = projection.to_string();
        assert!(!serialized.contains("/home/user/"));
        assert!(!serialized.contains("WorkbenchOS"));
        assert!(!serialized.contains("process_cwd"));
        assert!(!serialized.contains("score"));
        assert!(!serialized.contains("vendor_model"));
        assert!(!serialized.contains("context_id"));
        assert!(!serialized.contains("generated_at"));
    }

    #[test]
    fn display_names_scores_signals_roots_and_timestamps_do_not_change_projection() {
        let root = tempdir().unwrap();
        let mut before = valid_snapshot();
        before["project"]["active"] = json!({
            "id": "workbenchos",
            "name": "WorkbenchOS",
            "root": "/home/user/Projects/WorkbenchOS",
            "source": "explicit",
            "confidence": "authoritative"
        });
        before["project"]["detected"] = json!({
            "id": "workbenchos",
            "name": "WorkbenchOS",
            "confidence": "high",
            "score": 90,
            "signals": ["process_cwd"]
        });

        let mut after = before.clone();
        after["context_id"] = json!("ctx-other");
        after["generated_at"] = json!("2026-08-20T06:01:00Z");
        after["activity"]["name"] = json!("Renamed Development");
        after["project"]["active"]["name"] = json!("Different Display");
        after["project"]["active"]["root"] = json!("/different/private/root");
        after["project"]["detected"]["score"] = json!(99);
        after["project"]["detected"]["signals"] = json!(["other"]);
        after["evidence"]["project_detection"]["last_updated"] =
            json!("2026-08-20T06:01:00Z");

        let before_path = write_snapshot(root.path(), &before);
        let first = collect_context_snapshot(&before_path);
        let after_path = write_snapshot(root.path(), &after);
        let second = collect_context_snapshot(&after_path);

        assert_eq!(first.projection, second.projection);
    }

    #[test]
    fn unavailable_activity_normalizes_to_null_and_generic_profile() {
        let root = tempdir().unwrap();
        let mut snapshot = valid_snapshot();
        snapshot["activity"]["id"] = json!("");
        snapshot["activity"]["profile_id"] = json!("generic");
        snapshot["workspace"]["profile_id"] = json!("generic");

        let path = write_snapshot(root.path(), &snapshot);
        let result = collect_context_snapshot(&path);

        assert_eq!(result.coverage_status, "healthy");
        let projection = result.projection.unwrap();
        assert!(projection["activity"]["id"].is_null());
        assert_eq!(projection["profile"]["profile_id"], "generic");
    }

    #[test]
    fn malformed_oversized_private_and_semantically_invalid_snapshots_degrade() {
        let root = tempdir().unwrap();
        let malformed = root.path().join("malformed.json");
        fs::write(&malformed, b"{").unwrap();
        assert_eq!(
            collect_context_snapshot(&malformed).reason_code.as_deref(),
            Some("context-snapshot-json-invalid")
        );

        let mut private = valid_snapshot();
        private["machine"]["hardware_profile"] = json!({"device_fingerprint":"secret"});
        let private_path = write_snapshot(root.path(), &private);
        assert_eq!(
            collect_context_snapshot(&private_path).reason_code.as_deref(),
            Some("context-snapshot-private-field")
        );

        let mut invalid = valid_snapshot();
        invalid["project"]["active"] = json!({
            "id":"workbenchos",
            "source":"explicit",
            "confidence":"high"
        });
        let invalid_path = write_snapshot(root.path(), &invalid);
        assert_eq!(
            collect_context_snapshot(&invalid_path)
                .reason_code
                .as_deref(),
            Some("context-snapshot-semantic-invalid")
        );

        let mut oversized = valid_snapshot();
        oversized["evidence"]["padding"] = json!("x".repeat(CONTEXT_SNAPSHOT_MAX_BYTES));
        let oversized_path = write_snapshot(root.path(), &oversized);
        assert_eq!(
            collect_context_snapshot(&oversized_path)
                .reason_code
                .as_deref(),
            Some("context-snapshot-too-large")
        );
    }

    #[test]
    fn missing_snapshot_is_unavailable() {
        let root = tempdir().unwrap();
        let result = collect_context_snapshot(&root.path().join("missing.json"));
        assert_eq!(result.coverage_status, "unavailable");
        assert_eq!(
            result.reason_code.as_deref(),
            Some("context-snapshot-unavailable")
        );
    }
}
