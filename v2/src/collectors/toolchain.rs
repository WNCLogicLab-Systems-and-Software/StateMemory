use crate::coverage::CoverageStatus;
use crate::storage::{list_developer_observed_states as list_observed_states, StorageError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const TOOLCHAIN_COLLECTOR_ID: &str = "developer-toolchains";
pub const TOOLCHAIN_STATE_TYPES: &[&str] = &[
    "developer-toolchain-mise",
    "developer-toolchain-mise-project",
    "developer-toolchain-manager-installed",
    "developer-toolchain-project-environment",
    "developer-toolchain-project-request",
    "developer-toolchain-path-active",
];

const MAX_PROJECT_MISE_QUERIES: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub struct ToolchainEvidence {
    pub state_type: String,
    pub subject: String,
    pub state: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolchainCollectorResult {
    pub collector_id: String,
    pub complete: bool,
    pub status: Option<String>,
    pub evidence: Vec<ToolchainEvidence>,
    pub authoritative_state_types: HashSet<String>,
}

pub fn collect_toolchain_context(
    database_path: &Path,
    mise_override: Option<&Path>,
) -> Result<ToolchainCollectorResult, StorageError> {
    collect_toolchain_context_guarded(database_path, mise_override, || true)
}

pub fn collect_toolchain_context_guarded(
    database_path: &Path,
    mise_override: Option<&Path>,
    mut guard: impl FnMut() -> bool,
) -> Result<ToolchainCollectorResult, StorageError> {
    if !guard() {
        return Err(StorageError::Invalid("collection_policy_changed"));
    }
    let coverage = crate::runtime_relationships::developer_coverage(database_path)?;
    let projects_coverage = coverage
        .iter()
        .find(|record| record.collector_id == "projects");
    let path_coverage = coverage.iter().find(|record| record.collector_id == "path");
    let dependent_collectors = [
        "nvm",
        "uv",
        "rustup",
        "project-python-environments",
        "project-descriptors",
    ];

    let mut complete = true;
    let mut status = None;
    let mut authoritative_state_types = HashSet::new();

    if !projects_coverage.is_some_and(|record| record.coverage_status == CoverageStatus::Healthy) {
        complete = false;
        set_status(
            &mut status,
            coverage_reason(projects_coverage, "project-coverage-missing"),
        );
    }

    if path_coverage.is_some_and(|record| record.coverage_status == CoverageStatus::Healthy) {
        authoritative_state_types.insert("developer-toolchain-path-active".to_owned());
    } else {
        complete = false;
        set_status(
            &mut status,
            coverage_reason(path_coverage, "path-coverage-missing"),
        );
    }

    let mut manager_sources_authoritative = true;
    for collector_id in dependent_collectors {
        let record = coverage
            .iter()
            .find(|record| record.collector_id == collector_id);

        let healthy =
            record.is_some_and(|record| record.coverage_status == CoverageStatus::Healthy);
        let disabled = coverage_is_intentionally_disabled(record);

        match collector_id {
            "nvm" | "uv" | "rustup" => {
                if !healthy {
                    manager_sources_authoritative = false;
                }
            }
            "project-python-environments" if healthy => {
                authoritative_state_types
                    .insert("developer-toolchain-project-environment".to_owned());
            }
            "project-descriptors" if healthy => {
                authoritative_state_types.insert("developer-toolchain-project-request".to_owned());
            }
            _ => {}
        }

        if healthy || disabled {
            continue;
        }

        complete = false;
        set_status(
            &mut status,
            coverage_reason(record, &format!("{collector_id}-coverage-missing")),
        );
    }

    if manager_sources_authoritative {
        authoritative_state_types.insert("developer-toolchain-manager-installed".to_owned());
    }

    let projects = list_observed_states(database_path, "project")?;
    let runtimes = list_observed_states(database_path, "runtime")?
        .into_iter()
        .map(|(subject, state)| {
            (
                subject,
                crate::command_failure_projection::project_runtime(state),
            )
        })
        .collect::<Vec<_>>();
    let project_environments = list_observed_states(database_path, "project_environment")?;
    // A retained last-known-good version is not a fresh verification. Withhold
    // incomplete derived domains so persistence retains their prior clocks.
    for (_, runtime) in runtimes
        .iter()
        .filter(|(_, runtime)| runtime_probe_failed(runtime))
    {
        complete = false;
        set_status(&mut status, "runtime-version-unavailable".to_owned());
        if runtime.get("active_on_path").and_then(Value::as_bool) == Some(true) {
            authoritative_state_types.remove("developer-toolchain-path-active");
        }
        match runtime.get("source").and_then(Value::as_str) {
            Some("nvm" | "uv" | "rustup") => {
                authoritative_state_types.remove("developer-toolchain-manager-installed");
            }
            Some("project-venv") => {
                authoritative_state_types.remove("developer-toolchain-project-environment");
            }
            _ => {}
        }
    }
    // A source discovery failure may leave an old, apparently clean row in
    // storage. Withholding removal authority alone is insufficient: writing
    // such derived evidence would also refresh its verification clocks.
    let mut evidence = Vec::new();
    if authoritative_state_types.contains("developer-toolchain-path-active") {
        evidence.extend(path_active_evidence(&runtimes));
    }
    if authoritative_state_types.contains("developer-toolchain-manager-installed") {
        evidence.extend(manager_installed_evidence(&runtimes));
    }
    if authoritative_state_types.contains("developer-toolchain-project-environment") {
        evidence.extend(project_environment_evidence(&runtimes));
    }
    if authoritative_state_types.contains("developer-toolchain-project-request") {
        evidence.extend(project_requirement_evidence(
            project_environments,
            &runtimes,
            &coverage,
        ));
    }

    let mise = match resolve_mise_executable(mise_override) {
        Ok(value) => value,
        Err(reason) => {
            complete = false;
            set_status(&mut status, reason);
            None
        }
    };

    let Some(mise) = mise else {
        if status.is_none() {
            status = Some("mise-not-installed".to_owned());
        }
        sort_and_deduplicate(&mut evidence);
        return Ok(ToolchainCollectorResult {
            collector_id: TOOLCHAIN_COLLECTOR_ID.to_owned(),
            complete,
            status,
            evidence,
            authoritative_state_types,
        });
    };

    let mut mise_complete = true;

    if !guard() {
        return Err(StorageError::Invalid("collection_policy_changed"));
    }
    match run_mise_ls(&mise, &home_dir(), false) {
        Ok(value) => match mise_evidence(&value, None) {
            Ok(mut items) => evidence.append(&mut items),
            Err(reason) => {
                complete = false;
                mise_complete = false;
                set_status(&mut status, reason.to_owned());
            }
        },
        Err(reason) => {
            complete = false;
            mise_complete = false;
            set_status(&mut status, reason);
        }
    }

    let mut queried_projects = 0_usize;
    for (project_id, project_state) in projects {
        if !guard() {
            return Err(StorageError::Invalid("collection_policy_changed"));
        }
        let Some(project_path) = project_state.get("path").and_then(Value::as_str) else {
            complete = false;
            mise_complete = false;
            set_status(&mut status, "project-path-missing".to_owned());
            continue;
        };
        let project_path = PathBuf::from(project_path);
        if !project_path.is_dir() {
            complete = false;
            mise_complete = false;
            set_status(&mut status, "project-path-unavailable".to_owned());
            continue;
        }
        if !has_mise_project_marker(&project_path) {
            continue;
        }

        queried_projects += 1;
        if queried_projects > MAX_PROJECT_MISE_QUERIES {
            complete = false;
            mise_complete = false;
            set_status(&mut status, "mise-project-query-limit".to_owned());
            break;
        }

        if !guard() {
            return Err(StorageError::Invalid("collection_policy_changed"));
        }
        match run_mise_ls(&mise, &project_path, true) {
            Ok(value) => match mise_evidence(&value, Some(&project_id)) {
                Ok(mut items) => evidence.append(&mut items),
                Err(reason) => {
                    complete = false;
                    mise_complete = false;
                    set_status(&mut status, reason.to_owned());
                }
            },
            Err(reason) => {
                complete = false;
                mise_complete = false;
                set_status(&mut status, reason);
            }
        }
    }

    if !guard() {
        return Err(StorageError::Invalid("collection_policy_changed"));
    }
    if mise_complete {
        authoritative_state_types.insert("developer-toolchain-mise".to_owned());
        if projects_coverage.is_some_and(|record| record.coverage_status == CoverageStatus::Healthy)
        {
            authoritative_state_types.insert("developer-toolchain-mise-project".to_owned());
        }
    }

    sort_and_deduplicate(&mut evidence);
    Ok(ToolchainCollectorResult {
        collector_id: TOOLCHAIN_COLLECTOR_ID.to_owned(),
        complete,
        status,
        evidence,
        authoritative_state_types,
    })
}

pub fn toolchain_preview_to_json(result: &ToolchainCollectorResult) -> Value {
    json!({
        "collector_id": result.collector_id,
        "complete": result.complete,
        "status": result.status,
        "authoritative_state_types": result.authoritative_state_types,
        "evidence": result
            .evidence
            .iter()
            .map(|item| json!({
                "state_type": item.state_type,
                "subject": item.subject,
                "state": item.state,
            }))
            .collect::<Vec<_>>(),
    })
}

fn coverage_is_intentionally_disabled(record: Option<&crate::coverage::CoverageRecord>) -> bool {
    record.is_some_and(|record| {
        record.coverage_status == CoverageStatus::Unavailable
            && record.reason_code.as_deref() == Some("disabled")
    })
}

fn coverage_reason(record: Option<&crate::coverage::CoverageRecord>, missing: &str) -> String {
    let Some(record) = record else {
        return missing.to_owned();
    };
    crate::command_failure_projection::project_coverage_reason(
        &record.collector_id,
        record.reason_code.clone(),
    )
    .unwrap_or_else(|| match record.coverage_status {
        CoverageStatus::Healthy => "healthy".to_owned(),
        CoverageStatus::Degraded => "coverage-degraded".to_owned(),
        CoverageStatus::Unavailable => "coverage-unavailable".to_owned(),
    })
}

fn set_status(status: &mut Option<String>, reason: String) {
    if status.is_none() {
        *status = Some(reason);
    }
}

fn resolve_mise_executable(override_path: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if let Some(path) = override_path {
        return if is_executable_file(path) {
            Ok(Some(path.to_path_buf()))
        } else {
            Err("mise-executable-unavailable".to_owned())
        };
    }

    let mut candidates = Vec::new();
    if let Some(path) = env::var_os("PATH") {
        candidates.extend(env::split_paths(&path).map(|root| root.join("mise")));
    }
    candidates.extend([
        home_dir().join(".local/bin/mise"),
        PathBuf::from("/usr/local/bin/mise"),
        PathBuf::from("/usr/bin/mise"),
    ]);

    let mut seen = HashSet::new();
    Ok(candidates
        .into_iter()
        .filter(|path| seen.insert(path.clone()))
        .find(|path| is_executable_file(path)))
}

fn is_executable_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn run_mise_ls(mise: &Path, cwd: &Path, local: bool) -> Result<Value, String> {
    use crate::bounded_process::{
        classify_spawn_error, run_bounded, BoundedCommandStatus, CommandSpawnFailure,
        DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_TIMEOUT,
    };
    let mut command = Command::new(mise);
    command.arg("ls");
    if local {
        command.arg("--local");
    }
    command
        .arg("--json")
        .current_dir(cwd)
        .env("MISE_SAFE", "1")
        .env("MISE_AUTO_INSTALL", "false")
        .env("MISE_NOT_FOUND_AUTO_INSTALL", "false")
        .env("MISE_YES", "false");
    let output =
        run_bounded(command, DEFAULT_TIMEOUT, DEFAULT_MAX_OUTPUT_BYTES).map_err(|error| {
            match classify_spawn_error(&error) {
                CommandSpawnFailure::Unavailable => "mise-executable-unavailable",
                CommandSpawnFailure::PermissionDenied => "mise-query-permission-denied",
                CommandSpawnFailure::Other => "mise-query-spawn-failed",
            }
            .to_owned()
        })?;
    match output.status() {
        BoundedCommandStatus::Success => {
            serde_json::from_str(&output.stdout).map_err(|_| "mise-json-invalid".to_owned())
        }
        BoundedCommandStatus::Timeout => Err("mise-query-timeout".to_owned()),
        BoundedCommandStatus::OutputLimit => Err("mise-query-output-limit".to_owned()),
        BoundedCommandStatus::NonzeroExit => Err("mise-query-failed".to_owned()),
        BoundedCommandStatus::SignaledExit => Err("mise-query-signaled".to_owned()),
    }
}

fn mise_evidence(
    value: &Value,
    project_id: Option<&str>,
) -> Result<Vec<ToolchainEvidence>, &'static str> {
    let tools = value.as_object().ok_or("mise-json-invalid")?;
    let mut evidence = Vec::new();

    for (tool, rows) in tools {
        let rows = rows.as_array().ok_or("mise-json-invalid")?;
        for row in rows {
            let row = row.as_object().ok_or("mise-json-invalid")?;
            let version = row
                .get("version")
                .and_then(Value::as_str)
                .ok_or("mise-json-invalid")?;
            let installed = row
                .get("installed")
                .and_then(Value::as_bool)
                .ok_or("mise-json-invalid")?;
            let manager_active = row
                .get("active")
                .and_then(Value::as_bool)
                .ok_or("mise-json-invalid")?;
            let requested_version = row.get("requested_version").and_then(Value::as_str);
            let source_kind = row.get("source").and_then(source_kind);

            let scope = if project_id.is_some() {
                "project"
            } else {
                "user"
            };
            let state_type = if project_id.is_some() {
                "developer-toolchain-mise-project"
            } else {
                "developer-toolchain-mise"
            };

            let mut state = json!({
                "manager": "mise",
                "scope": scope,
                "installed": installed,
                "configured": requested_version.is_some(),
                "manager_active": manager_active,
                "project_selected": project_id.is_some() && requested_version.is_some(),
                "source": "mise-cli-json",
            });

            if let Some(tool) = safe_mise_text(tool) {
                state["tool"] = Value::String(tool);
            } else {
                state["tool_opaque"] = Value::Bool(true);
            }
            if let Some(version) = safe_mise_text(version) {
                state["version"] = Value::String(version);
            } else {
                state["version_opaque"] = Value::Bool(true);
            }
            if let Some(requested_version) = requested_version.and_then(safe_mise_text) {
                state["requested_version"] = Value::String(requested_version);
            } else if requested_version.is_some() {
                state["requested_version_opaque"] = Value::Bool(true);
            }
            if let Some(source_kind) = source_kind {
                state["source_kind"] = Value::String(source_kind);
            }
            if let Some(project_id) = project_id {
                state["project_id"] = Value::String(project_id.to_owned());
            }

            evidence.push(ToolchainEvidence {
                state_type: state_type.to_owned(),
                subject: hashed_subject(
                    if project_id.is_some() {
                        "mise-project"
                    } else {
                        "mise"
                    },
                    &[project_id.unwrap_or_default(), tool, version],
                ),
                state,
            });
        }
    }

    Ok(evidence)
}

fn safe_mise_text(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 240
        || value.chars().any(char::is_control)
        || value.contains("://")
        || value.contains('?')
        || value.contains('#')
        || value.contains('\\')
        || value.starts_with('/')
        || value.starts_with("~/")
        || value.starts_with("./")
        || value.starts_with("../")
        || value.to_ascii_lowercase().starts_with("file:")
        || value.to_ascii_lowercase().starts_with("path:")
    {
        return None;
    }

    Some(value.to_owned())
}

fn source_kind(value: &Value) -> Option<String> {
    let object = value.as_object()?;
    let key = object.keys().next()?;
    let normalized = key
        .chars()
        .filter_map(|character| {
            if character.is_ascii_alphanumeric() {
                Some(character.to_ascii_lowercase())
            } else if matches!(character, '-' | '_') {
                Some('-')
            } else {
                None
            }
        })
        .take(64)
        .collect::<String>();
    (!normalized.is_empty()).then_some(normalized)
}

fn runtime_probe_failed(runtime: &Value) -> bool {
    ["probe_status", "cargo_probe_status"]
        .iter()
        .any(|key| runtime.get(key).is_some_and(|value| !value.is_null()))
}

fn path_active_evidence(runtimes: &[(String, Value)]) -> Vec<ToolchainEvidence> {
    let mut evidence = Vec::new();
    for (runtime_subject, runtime) in runtimes {
        if runtime_probe_failed(runtime) {
            continue;
        }
        if runtime.get("active_on_path").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(name) = runtime.get("name").and_then(Value::as_str) else {
            continue;
        };
        let version = runtime.get("version").and_then(Value::as_str);
        let manager = runtime.get("manager").and_then(Value::as_str);
        let source = runtime.get("source").and_then(Value::as_str);

        let mut state = json!({
            "name": name,
            "active_on_observed_path": true,
            "source": "v1-path-observation",
        });
        if let Some(version) = version {
            state["version"] = Value::String(version.to_owned());
        }
        if let Some(manager) = manager {
            state["manager"] = Value::String(manager.to_owned());
        }
        if let Some(source) = source {
            state["runtime_source"] = Value::String(source.to_owned());
        }

        state["runtime_ref"] = json!(crate::runtime_relationships::runtime_ref(runtime));
        evidence.push(ToolchainEvidence {
            state_type: "developer-toolchain-path-active".to_owned(),
            subject: hashed_subject("path-active", &[runtime_subject]),
            state,
        });
    }
    evidence
}

fn manager_installed_evidence(runtimes: &[(String, Value)]) -> Vec<ToolchainEvidence> {
    let mut evidence = Vec::new();

    for (runtime_subject, runtime) in runtimes {
        if runtime_probe_failed(runtime) {
            continue;
        }
        let source = runtime.get("source").and_then(Value::as_str);
        if !matches!(source, Some("nvm" | "uv" | "rustup")) {
            continue;
        }

        let Some(name) = runtime.get("name").and_then(Value::as_str) else {
            continue;
        };
        let version = runtime.get("version").and_then(Value::as_str);
        let manager = runtime
            .get("manager")
            .and_then(Value::as_str)
            .unwrap_or(source.unwrap_or("unknown"));

        let mut state = json!({
            "installed": true,
            "scope": "user",
            "source": "v1-runtime-manager",
        });
        add_safe_text(&mut state, "name", name);
        add_safe_optional_text(&mut state, "version", version);
        add_safe_text(&mut state, "manager", manager);

        state["runtime_ref"] = json!(crate::runtime_relationships::runtime_ref(runtime));
        evidence.push(ToolchainEvidence {
            state_type: "developer-toolchain-manager-installed".to_owned(),
            subject: hashed_subject("manager-installed", &[runtime_subject]),
            state,
        });
    }

    evidence
}

fn project_environment_evidence(runtimes: &[(String, Value)]) -> Vec<ToolchainEvidence> {
    let mut evidence = Vec::new();

    for (runtime_subject, runtime) in runtimes {
        if runtime_probe_failed(runtime) {
            continue;
        }
        if runtime.get("source").and_then(Value::as_str) != Some("project-venv") {
            continue;
        }

        let Some(project_id) = runtime.get("project").and_then(Value::as_str) else {
            continue;
        };
        let name = runtime
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("python3");
        let version = runtime.get("version").and_then(Value::as_str);

        let mut state = json!({
            "installed": true,
            "scope": "project",
            "manager": "venv",
            "project_id": project_id,
            "project_scoped": true,
            "source": "v1-project-environment",
        });
        add_safe_text(&mut state, "name", name);
        add_safe_optional_text(&mut state, "version", version);

        state["runtime_ref"] = json!(crate::runtime_relationships::runtime_ref(runtime));
        evidence.push(ToolchainEvidence {
            state_type: "developer-toolchain-project-environment".to_owned(),
            subject: hashed_subject("project-environment", &[runtime_subject]),
            state,
        });
    }

    evidence
}

fn project_requirement_evidence(
    project_environments: Vec<(String, Value)>,
    runtimes: &[(String, Value)],
    coverage: &[crate::coverage::CoverageRecord],
) -> Vec<ToolchainEvidence> {
    let mut evidence = Vec::new();

    for (project_id, project_environment) in project_environments {
        let Some(descriptors) = project_environment
            .get("descriptors")
            .and_then(Value::as_array)
        else {
            continue;
        };

        for descriptor in descriptors {
            let Some(requirements) = descriptor.get("requirements").and_then(Value::as_object)
            else {
                continue;
            };

            for (tool, requested) in requirements {
                let Some(requested) = requested.as_str() else {
                    continue;
                };

                let mut state = json!({
                    "configured": true,
                    "project_selected": true,
                    "scope": "project",
                    "project_id": project_id.as_str(),
                    "source": "v1-project-descriptor",
                });
                add_safe_text(&mut state, "tool", tool);
                if crate::runtime_relationships::safe_requirement(requested) {
                    add_safe_text(&mut state, "requested_version", requested);
                } else {
                    state["requested_version_opaque"] = json!(true);
                }

                state["runtime_relationship"] = crate::runtime_relationships::compare(
                    &project_id,
                    tool,
                    requested,
                    descriptor["path"].as_str().unwrap_or(""),
                    runtimes,
                    coverage,
                );
                evidence.push(ToolchainEvidence {
                    state_type: "developer-toolchain-project-request".to_owned(),
                    subject: hashed_subject("project-request", &[&project_id, tool, requested]),
                    state,
                });
            }
        }
    }

    evidence
}

fn add_safe_text(state: &mut Value, key: &str, value: &str) {
    if let Some(value) = safe_mise_text(value) {
        state[key] = Value::String(value);
    } else {
        let opaque_key = format!("{key}_opaque");
        state[opaque_key.as_str()] = Value::Bool(true);
    }
}

fn add_safe_optional_text(state: &mut Value, key: &str, value: Option<&str>) {
    if let Some(value) = value {
        add_safe_text(state, key, value);
    }
}

fn has_mise_project_marker(project: &Path) -> bool {
    let direct = [
        project.join("mise.toml"),
        project.join(".mise.toml"),
        project.join("mise.local.toml"),
        project.join(".mise.local.toml"),
        project.join(".tool-versions"),
        project.join("mise/config.toml"),
        project.join(".mise/config.toml"),
    ];
    direct.iter().any(|path| path.is_file())
        || has_toml_child(&project.join("mise/conf.d"))
        || has_toml_child(&project.join(".mise/conf.d"))
}

fn has_toml_child(directory: &Path) -> bool {
    let Ok(entries) = fs::read_dir(directory) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry.path().is_file()
            && entry
                .path()
                .extension()
                .and_then(|extension| extension.to_str())
                == Some("toml")
    })
}

fn hashed_subject(prefix: &str, parts: &[&str]) -> String {
    let mut digest = Sha256::new();
    digest.update(prefix.as_bytes());
    for part in parts {
        digest.update([0]);
        digest.update(part.as_bytes());
    }
    let hash = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{prefix}:{hash}")
}

fn sort_and_deduplicate(evidence: &mut Vec<ToolchainEvidence>) {
    let mut deduplicated = BTreeMap::new();
    for item in evidence.drain(..) {
        deduplicated.insert((item.state_type.clone(), item.subject.clone()), item);
    }
    evidence.extend(deduplicated.into_values());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::{CoverageRecord, DeliveryMode};
    use crate::storage::{initialize_database, put_collector_coverage, put_observed_state};
    use std::io::Write;
    use tempfile::tempdir;

    fn healthy_coverage(database: &Path, collector: &str) {
        put_collector_coverage(
            database,
            &CoverageRecord::new(
                collector,
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-09-22T00:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    }

    fn healthy_toolchain_dependencies(database: &Path) {
        for collector in [
            "projects",
            "path",
            "nvm",
            "uv",
            "rustup",
            "project-python-environments",
            "project-descriptors",
        ] {
            healthy_coverage(database, collector);
        }
    }

    fn fake_mise(path: &Path) {
        let mut file = fs::File::create(path).unwrap();
        file.write_all(
            br#"#!/bin/sh
case " $* " in
  *" --local "*)
    printf '%s\n' '{"node":[{"version":"22.14.0","requested_version":"22","install_path":"/private/project/node","source":{"MiseToml":"/private/project/mise.toml"},"installed":true,"active":true}]}'
    ;;
  *)
    printf '%s\n' '{"node":[{"version":"22.14.0","requested_version":"22","install_path":"/private/global/node","source":{"MiseToml":"/private/global/config.toml"},"installed":true,"active":true}],"python":[{"version":"3.13.7","requested_version":"path:/private/python","install_path":"/private/global/python","installed":true,"active":false}]}'
    ;;
esac
"#,
        )
        .unwrap();
        let mut permissions = file.metadata().unwrap().permissions();
        permissions.set_mode(0o700);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn f06b03_failed_runtime_is_not_freshly_derived_into_toolchain_evidence() {
        let root = tempdir().unwrap();
        let db = root.path().join("state.db");
        initialize_database(&db).unwrap();
        healthy_toolchain_dependencies(&db);
        for (subject, source) in [
            ("python", "uv"),
            ("node", "nvm"),
            ("rust", "rustup"),
            ("venv", "project-venv"),
        ] {
            put_observed_state(&db,"runtime",subject,"2026-12-01T00:00:00Z",&json!({"name":subject,"source":source,"manager":source,"project":"demo","version":"1.2.3","active_on_path":true,"probe_status":"probe-failed"})).unwrap();
        }
        let missing = root.path().join("no-mise");
        let result = collect_toolchain_context(&db, Some(&missing)).unwrap();
        assert!(result.evidence.is_empty());
        for state_type in [
            "developer-toolchain-path-active",
            "developer-toolchain-manager-installed",
            "developer-toolchain-project-environment",
        ] {
            assert!(!result.authoritative_state_types.contains(state_type));
        }
        assert!(!result.complete);
    }

    #[test]
    fn f04b03_mise_classifies_missing_permission_nonzero_malformed_and_empty() {
        let root = tempdir().unwrap();
        let mise = root.path().join("mise");
        assert_eq!(
            run_mise_ls(&mise, root.path(), false),
            Err("mise-executable-unavailable".into())
        );
        fs::write(&mise, "#!/bin/sh\nprintf '{}'\n").unwrap();
        fs::set_permissions(&mise, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            run_mise_ls(&mise, root.path(), false),
            Err("mise-query-permission-denied".into())
        );
        fs::set_permissions(&mise, fs::Permissions::from_mode(0o700)).unwrap();
        for (body, expected) in [
            (
                "printf f03b03-private-canary; printf f03b03-private-canary >&2; exit 7",
                "mise-query-failed",
            ),
            ("printf f03b03-private-canary", "mise-json-invalid"),
        ] {
            fs::write(&mise, format!("#!/bin/sh\n{body}\n")).unwrap();
            assert_eq!(run_mise_ls(&mise, root.path(), false), Err(expected.into()));
        }
        fs::write(&mise, "#!/bin/sh\nprintf '{}'\n").unwrap();
        let empty = run_mise_ls(&mise, root.path(), false).unwrap();
        assert!(mise_evidence(&empty, None).unwrap().is_empty());
        fs::write(&mise, "#!/bin/sh\nprintf '[]'\n").unwrap();
        let malformed = run_mise_ls(&mise, root.path(), false).unwrap();
        assert_eq!(mise_evidence(&malformed, None), Err("mise-json-invalid"));
    }

    #[test]
    fn f04b03_mise_output_limit_is_enforced_before_json_parsing() {
        let root = tempdir().unwrap();
        let mise = root.path().join("mise");
        fs::write(&mise, "#!/bin/sh\ni=0; while [ $i -lt 70000 ]; do printf ' '; i=$((i + 1)); done; printf '{}'\n").unwrap();
        fs::set_permissions(&mise, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            run_mise_ls(&mise, root.path(), false),
            Err("mise-query-output-limit".into())
        );
    }

    #[test]
    fn mise_json_is_reduced_without_paths_or_environment_material() {
        let root = tempdir().unwrap();
        let project = root.path().join("Projects/demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("mise.toml"), "[tools]\nnode='22'\n").unwrap();

        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        put_observed_state(
            &database,
            "project",
            "demo",
            "2026-09-22T00:00:00Z",
            &json!({"name":"demo","path":project.to_string_lossy(),"types":["node"]}),
        )
        .unwrap();
        put_observed_state(
            &database,
            "runtime",
            "node-path",
            "2026-09-22T00:00:00Z",
            &json!({
                "name":"node",
                "version":"v20.19.5",
                "manager":"system",
                "source":"path",
                "active_on_path":true,
                "executable_path":"/private/system/node"
            }),
        )
        .unwrap();
        put_observed_state(
            &database,
            "runtime",
            "nvm-node",
            "2026-09-22T00:00:00Z",
            &json!({
                "name":"node",
                "version":"v22.14.0",
                "manager":"nvm",
                "source":"nvm",
                "scope":"user",
                "active_on_path":false,
                "install_root":"/private/nvm/node",
                "executable_path":"/private/nvm/node/bin/node"
            }),
        )
        .unwrap();
        put_observed_state(
            &database,
            "runtime",
            "project-venv",
            "2026-09-22T00:00:00Z",
            &json!({
                "name":"python3",
                "version":"Python 3.13.7",
                "manager":"venv",
                "source":"project-venv",
                "scope":"project",
                "project":"demo",
                "active_on_path":false,
                "install_root":"/private/demo/.venv"
            }),
        )
        .unwrap();
        put_observed_state(
            &database,
            "project_environment",
            "demo",
            "2026-09-22T00:00:00Z",
            &json!({
                "project":"demo",
                "project_path":"/private/demo",
                "descriptors":[{
                    "path":".nvmrc",
                    "size":3,
                    "sha256":"deadbeef",
                    "requirements":{"node":"22"}
                }]
            }),
        )
        .unwrap();
        healthy_toolchain_dependencies(&database);

        let mise = root.path().join("mise");
        fake_mise(&mise);

        let result = collect_toolchain_context(&database, Some(&mise)).unwrap();

        assert!(result.complete);
        assert_eq!(result.collector_id, TOOLCHAIN_COLLECTOR_ID);
        assert_eq!(
            result
                .evidence
                .iter()
                .filter(|item| item.state_type == "developer-toolchain-mise")
                .count(),
            2
        );
        assert_eq!(
            result
                .evidence
                .iter()
                .filter(|item| item.state_type == "developer-toolchain-mise-project")
                .count(),
            1
        );
        assert_eq!(
            result
                .evidence
                .iter()
                .filter(|item| item.state_type == "developer-toolchain-path-active")
                .count(),
            1
        );
        assert_eq!(
            result
                .evidence
                .iter()
                .filter(|item| item.state_type == "developer-toolchain-manager-installed")
                .count(),
            1
        );
        assert_eq!(
            result
                .evidence
                .iter()
                .filter(|item| item.state_type == "developer-toolchain-project-environment")
                .count(),
            1
        );
        assert_eq!(
            result
                .evidence
                .iter()
                .filter(|item| item.state_type == "developer-toolchain-project-request")
                .count(),
            1
        );

        let serialized = serde_json::to_string(
            &result
                .evidence
                .iter()
                .map(|item| &item.state)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(!serialized.contains("/private/"));
        assert!(!serialized.contains("install_path"));
        assert!(!serialized.contains("executable_path"));
        assert!(!serialized.contains("path:/private/python"));
        assert!(serialized.contains("\"requested_version\":\"22\""));
        assert!(serialized.contains("requested_version_opaque"));
        assert!(serialized.contains("active_on_observed_path"));
        assert!(serialized.contains("misetoml"));
    }

    #[test]
    fn missing_v1_coverage_degrades_instead_of_authorizing_absence() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();

        let result = collect_toolchain_context(&database, None).unwrap();

        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("project-coverage-missing"));
    }

    #[test]
    fn intentionally_disabled_optional_sources_do_not_degrade_or_authorize_removal() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        healthy_coverage(&database, "projects");
        healthy_coverage(&database, "path");

        for collector in [
            "nvm",
            "uv",
            "rustup",
            "project-python-environments",
            "project-descriptors",
        ] {
            put_collector_coverage(
                &database,
                &CoverageRecord::new(
                    collector,
                    DeliveryMode::Periodic,
                    CoverageStatus::Unavailable,
                    None,
                    Some("disabled".to_owned()),
                )
                .unwrap(),
            )
            .unwrap();
        }

        let mise = root.path().join("mise");
        fake_mise(&mise);
        let result = collect_toolchain_context(&database, Some(&mise)).unwrap();

        assert!(result.complete);
        assert!(result
            .authoritative_state_types
            .contains("developer-toolchain-path-active"));
        assert!(result
            .authoritative_state_types
            .contains("developer-toolchain-mise"));
        assert!(!result
            .authoritative_state_types
            .contains("developer-toolchain-manager-installed"));
        assert!(!result
            .authoritative_state_types
            .contains("developer-toolchain-project-environment"));
        assert!(!result
            .authoritative_state_types
            .contains("developer-toolchain-project-request"));
    }

    #[test]
    fn invalid_override_is_degraded_not_silently_ignored() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        healthy_toolchain_dependencies(&database);

        let missing_mise = root.path().join("missing-mise");
        let result = collect_toolchain_context(&database, Some(&missing_mise)).unwrap();

        assert!(!result.complete);
        assert_eq!(
            result.status.as_deref(),
            Some("mise-executable-unavailable")
        );
    }
}
