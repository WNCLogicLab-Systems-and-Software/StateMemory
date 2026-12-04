use crate::collectors::runtime::CollectorResult;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuntimeIdentityKey {
    pub kind: String,
    pub manager: String,
    pub anchor: String,
    pub project: String,
}

pub fn runtime_identity_key(state: &Value) -> RuntimeIdentityKey {
    let object = state.as_object();
    let kind = object
        .and_then(|value| value.get("kind"))
        .and_then(Value::as_str)
        .or_else(|| {
            object
                .and_then(|value| value.get("name"))
                .and_then(Value::as_str)
        })
        .unwrap_or("unknown")
        .to_owned();
    let manager = string_field(state, "manager").unwrap_or_else(|| "path".to_owned());
    let project = string_field(state, "project").unwrap_or_default();
    let real_path = string_field(state, "real_path")
        .or_else(|| string_field(state, "executable_path"))
        .unwrap_or_default();
    let install_root = string_field(state, "install_root").unwrap_or_default();
    let anchor =
        if matches!(manager.as_str(), "system" | "path" | "snap") || install_root.is_empty() {
            real_path
        } else {
            install_root
        };

    RuntimeIdentityKey {
        kind,
        manager,
        anchor,
        project,
    }
}

/// Keep failed version verification from replacing the last safe version or
/// advancing the timestamp used by ordinary evidence envelopes.
pub(crate) fn preserve_runtime_verification(
    state: &mut Value,
    previous: Option<&crate::storage::ObservedStateRecord>,
) -> Option<String> {
    let previous = previous?;
    let mut failed = false;
    for (version_field, status_field) in [
        ("version", "probe_status"),
        ("cargo_version", "cargo_probe_status"),
    ] {
        if state.get(status_field).and_then(Value::as_str).is_none() {
            continue;
        }
        failed = true;
        if state.get(version_field).map_or(true, Value::is_null) {
            if let Some(version) = previous
                .state
                .get(version_field)
                .and_then(Value::as_str)
                .and_then(crate::collectors::runtime::structural_version)
            {
                state[version_field] = Value::String(version);
            }
        }
    }
    failed.then(|| previous.observed_at.clone())
}

/// Record the current attempt and preserve stale version freshness atomically.
pub(crate) fn record_runtime_observation(
    database_path: &std::path::Path,
    subject: &str,
    state: &Value,
    observed_at: &str,
    source: &str,
    previous_time: Option<&str>,
) -> Result<crate::observation::ObservationResult, crate::storage::StorageError> {
    let mut connection = crate::storage::open_database_read_write(database_path)?;
    let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let untrusted_previous: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM observed_states
         WHERE state_type = 'runtime' AND subject = ?
         AND NOT (COALESCE(attribution_profile, '') = 'developer'
                  AND COALESCE(attribution_status, '') = 'resolved'))",
        [subject],
        |row| row.get(0),
    )?;
    use rusqlite::OptionalExtension;
    let previous:Option<String>=tx.query_row("SELECT state_json FROM observed_states WHERE state_type='runtime' AND subject=? AND attribution_profile='developer' AND attribution_status='resolved'",[subject],|r|r.get(0)).optional()?;
    let previous: Option<Value> = previous
        .as_ref()
        .map(|s| serde_json::from_str(s))
        .transpose()?;
    let mut ignored = vec![
        "active_on_path",
        "probe_status",
        "cargo_probe_status",
        "environment_metadata_status",
        "environment_ref",
        "environment_scope",
        "version_basis",
    ];
    if let Some(old) = previous.as_ref() {
        for field in ["version", "cargo_version"] {
            if old[field].is_null() || state[field].is_null() {
                ignored.push(field);
            }
        }
    }
    let outcome = if untrusted_previous {
        // A newly authorized runtime observation cannot import another profile's
        // predecessor into its before_state. Historical events stay untouched.
        let details = serde_json::json!({"changed_fields": state.as_object().map(|object| object.keys().cloned().collect::<Vec<_>>()).unwrap_or_default()});
        let event_id = crate::storage::record_event_conn(
            &tx,
            crate::storage::NewEvent {
                occurred_at: observed_at,
                recorded_at: observed_at,
                event_type: "runtime_discovered",
                category: "software",
                subject,
                source,
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(state),
                details: Some(&details),
                event_key: None,
            },
        )?;
        crate::storage::put_observed_state_conn(&tx, "runtime", subject, observed_at, state)?;
        crate::observation::ObservationResult {
            changed: true,
            event_id: Some(event_id),
        }
    } else {
        crate::observation::record_observation_tx(
            &tx,
            "runtime",
            subject,
            state,
            observed_at,
            "software",
            "runtime_discovered",
            "runtime_state_changed",
            source,
            &ignored,
        )?
    };
    if let Some(previous_time) = previous_time.filter(|_| !untrusted_previous) {
        crate::storage::put_observed_state_conn(&tx, "runtime", subject, previous_time, state)?;
    }
    tx.commit()?;
    Ok(outcome)
}

pub fn runtime_subject(state: &Value) -> String {
    let key = runtime_identity_key(state);
    let mut subject = format!(
        "{} [{}] @ {}",
        key.kind,
        key.manager,
        if key.anchor.is_empty() {
            "unknown"
        } else {
            &key.anchor
        }
    );
    if !key.project.is_empty() {
        subject.push_str(" (project ");
        subject.push_str(&key.project);
        subject.push(')');
    }
    subject
}

pub fn runtime_detail_filename(state: &Value, duplicate_name_count: usize) -> String {
    let name = string_field(state, "name")
        .or_else(|| string_field(state, "kind"))
        .unwrap_or_else(|| "runtime".to_owned());
    if duplicate_name_count <= 1 {
        return safe_filename(&name);
    }

    let key = runtime_identity_key(state);
    let toolchain = string_field(state, "toolchain").unwrap_or_default();
    let qualifier = if !key.project.is_empty() {
        key.project.clone()
    } else if !toolchain.is_empty() {
        toolchain
    } else {
        key.manager.clone()
    };
    let identity = [key.kind, key.manager, key.anchor, key.project].join("\0");
    let digest = Sha256::digest(identity.as_bytes());
    let suffix = digest
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();

    safe_filename(&format!("{name} — {qualifier} — {suffix}"))
}

pub fn reconcile_runtime_evidence(
    path_states: &[Value],
    managed_results: &[CollectorResult],
) -> Vec<Value> {
    let mut reconciled = BTreeMap::<RuntimeIdentityKey, Value>::new();

    for result in managed_results {
        for state in &result.states {
            let mut normalized = state.clone();
            if let Some(object) = normalized.as_object_mut() {
                object.insert("active_on_path".to_owned(), Value::Bool(false));
            }
            reconciled.insert(runtime_identity_key(&normalized), normalized);
        }
    }

    for path_state in path_states {
        let state = path_state.clone();
        let mut key = runtime_identity_key(&state);
        if !reconciled.contains_key(&key)
            && state["source"] == "path"
            && state["real_path"].as_str().is_some_and(|p| !p.is_empty())
        {
            let same = reconciled
                .iter()
                .filter(|(k, v)| {
                    k.kind == key.kind
                        && k.project == key.project
                        && v["real_path"] == state["real_path"]
                })
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>();
            if same.len() == 1 {
                key = same[0].clone();
            }
        }
        if let Some(existing) = reconciled.get_mut(&key) {
            if let Some(object) = existing.as_object_mut() {
                let active = object
                    .get("active_on_path")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || state
                        .get("active_on_path")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                object.insert("active_on_path".to_owned(), Value::Bool(active));
                for field in ["probe_status", "cargo_probe_status"] {
                    if state[field].is_string() {
                        object.insert(field.into(), state[field].clone());
                    }
                }
                let existing_version = object
                    .get("version")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty());
                if existing_version.is_none() {
                    if let Some(version) = state
                        .get("version")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                    {
                        object.insert("version".to_owned(), Value::String(version.to_owned()));
                    }
                }
            }
        } else {
            reconciled.insert(key, state);
        }
    }

    let mut states = reconciled.into_values().collect::<Vec<_>>();
    states.sort_by_key(runtime_subject);
    states
}

pub fn runtime_subjects_by_source(states: &[Value]) -> HashMap<String, Vec<String>> {
    let mut subjects = HashMap::<String, Vec<String>>::new();
    for state in states {
        let source = string_field(state, "source").unwrap_or_else(|| "path".to_owned());
        subjects
            .entry(source)
            .or_default()
            .push(runtime_subject(state));
    }
    for values in subjects.values_mut() {
        values.sort();
        values.dedup();
    }
    subjects
}

fn string_field(state: &Value, field: &str) -> Option<String> {
    state
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn safe_filename(value: &str) -> String {
    let mut output = String::new();
    let mut pending_space = false;

    for character in value.chars() {
        let mapped = if matches!(
            character,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
        ) {
            '-'
        } else {
            character
        };

        if mapped.is_whitespace() {
            pending_space = true;
            continue;
        }

        if pending_space && !output.is_empty() {
            output.push(' ');
        }
        pending_space = false;
        output.push(mapped);
    }

    let cleaned = output.trim().trim_matches('.').to_owned();
    if cleaned.is_empty() {
        "runtime".to_owned()
    } else {
        cleaned
    }
}

/// Mark an unobserved project association unavailable without refreshing its
/// whole-row clock or importing hidden predecessors. Historical events stay raw.
pub(crate) fn mark_unobserved_environments(
    db: &std::path::Path,
    seen: &std::collections::HashSet<String>,
) -> Result<(), crate::storage::StorageError> {
    for record in crate::storage::list_runtime_observed_state_records(db)? {
        if record.state["source"] != "project-venv" || seen.contains(&record.subject) {
            continue;
        }
        let mut state = record.state;
        state["environment_metadata_status"] = serde_json::json!("unavailable");
        crate::storage::put_observed_state(
            db,
            "runtime",
            &record.subject,
            &record.observed_at,
            &state,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn project_venv_identity_does_not_collapse_to_base_python() {
        let system = json!({
            "kind": "python",
            "manager": "system",
            "scope": "system",
            "source": "path",
            "install_root": "/usr",
            "executable_path": "/usr/bin/python3",
            "real_path": "/usr/bin/python3.14",
            "project": null
        });
        let venv = json!({
            "kind": "python",
            "manager": "venv",
            "scope": "project",
            "source": "project-venv",
            "install_root": "/home/test/Projects/demo/.venv",
            "executable_path": "/home/test/Projects/demo/.venv/bin/python",
            "real_path": "/usr/bin/python3.14",
            "project": "demo"
        });

        assert_ne!(runtime_identity_key(&system), runtime_identity_key(&venv));
        assert_ne!(runtime_subject(&system), runtime_subject(&venv));
    }

    #[test]
    fn reconcile_merges_path_and_manager_evidence_for_same_nvm_node() {
        let path_state = json!({
            "kind": "node",
            "name": "node",
            "version": "v22.13.0",
            "manager": "nvm",
            "scope": "user",
            "source": "path",
            "install_root": "/home/test/.nvm/versions/node/v22.13.0",
            "executable_path": "/home/test/.nvm/versions/node/v22.13.0/bin/node",
            "real_path": "/home/test/.nvm/versions/node/v22.13.0/bin/node",
            "project": null,
            "provenance_hint": "nvm",
            "active_on_path": true
        });
        let managed_state = json!({
            "kind": "node",
            "name": "node",
            "version": "v22.13.0",
            "manager": "nvm",
            "scope": "user",
            "source": "nvm",
            "install_root": "/home/test/.nvm/versions/node/v22.13.0",
            "executable_path": "/home/test/.nvm/versions/node/v22.13.0/bin/node",
            "real_path": "/home/test/.nvm/versions/node/v22.13.0/bin/node",
            "project": null,
            "provenance_hint": "nvm",
            "active_on_path": false
        });
        let managed = CollectorResult {
            collector_id: "nvm".to_owned(),
            complete: true,
            states: vec![managed_state],
            status: None,
        };

        let reconciled = reconcile_runtime_evidence(&[path_state], &[managed]);

        assert_eq!(reconciled.len(), 1);
        assert_eq!(reconciled[0]["source"], "nvm");
        assert_eq!(reconciled[0]["active_on_path"], true);
    }

    #[test]
    fn runtime_subject_is_stable_for_one_installation() {
        let first = json!({
            "kind": "python",
            "manager": "uv",
            "install_root": "/home/test/.local/share/uv/python/cpython-3.14",
            "real_path": "/home/test/.local/share/uv/python/cpython-3.14/bin/python3",
            "project": null
        });
        let second = json!({
            "kind": "python",
            "manager": "uv",
            "install_root": "/home/test/.local/share/uv/python/cpython-3.14",
            "real_path": "/home/test/.local/share/uv/python/cpython-3.14/bin/python3",
            "executable_path": "/home/test/.local/bin/python3",
            "active_on_path": true,
            "project": null
        });

        assert_eq!(runtime_identity_key(&first), runtime_identity_key(&second));
        assert_eq!(runtime_subject(&first), runtime_subject(&second));
    }

    #[test]
    fn detail_filename_is_stable_and_safe() {
        let state = json!({
            "kind": "rust",
            "name": "rust-toolchain",
            "manager": "rustup",
            "install_root": "/home/test/.rustup/toolchains/stable",
            "toolchain": "stable/x86_64",
            "project": null
        });
        let filename = runtime_detail_filename(&state, 2);
        assert!(!filename.contains('/'));
        assert!(filename.starts_with("rust-toolchain"));
    }
}
