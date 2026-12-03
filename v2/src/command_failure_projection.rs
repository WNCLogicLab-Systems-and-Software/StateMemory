//! Ordinary read projection only; canonical stored evidence and hashes stay raw.
use serde_json::Value;

/// Legacy Git stderr can occur in current state and before/after/details objects.
/// Keep controlled reason codes, replace all other diagnostic payloads regardless
/// of shape. No process output is copied into the replacement.
pub fn project_value(mut value: Value) -> Value {
    match &mut value {
        Value::Object(object) => {
            if let Some(relationships) = object.get_mut("relationships") {
                *relationships = crate::collectors::git_relationships::project(relationships)
                    .unwrap_or(Value::Null);
            }
            if let Some(error) = object.get_mut("probe_error") {
                if !error.as_str().is_some_and(|reason| {
                    matches!(
                        reason,
                        "source-boundary-invalid"
                            | "collection-policy-changed"
                            | "command-nonzero-exit"
                            | "command-signaled"
                            | "command-execution-failed"
                            | "git-indirect-metadata-unavailable"
                            | "legacy-command-diagnostic-suppressed"
                    )
                }) {
                    *error = Value::String("legacy-command-diagnostic-suppressed".to_owned());
                }
            }
            for child in object.values_mut() {
                *child = project_value(std::mem::take(child));
            }
        }
        Value::Array(values) => {
            for child in values {
                *child = project_value(std::mem::take(child));
            }
        }
        _ => {}
    }
    value
}

/// Coverage is an ordinary view too. Only the affected command collectors are
/// projected; new uncontrolled historical strings cannot become diagnostic text.
pub fn project_coverage_reason(collector_id: &str, reason: Option<String>) -> Option<String> {
    if !matches!(
        collector_id,
        "projects"
            | "path"
            | "nvm"
            | "uv"
            | "rustup"
            | "project-python-environments"
            | "project-descriptors"
            | "developer-toolchains"
    ) {
        return reason;
    }
    reason.map(|reason| {
        if matches!(
            reason.as_str(),
            "disabled"
                | "healthy"
                | "coverage-degraded"
                | "coverage-unavailable"
                | "root-unavailable"
                | "partial-read-error"
                | "git-probe-incomplete"
                | "collection-policy-changed"
                | "not-installed"
                | "not-readable"
                | "no-node-versions"
                | "no-toolchains"
                | "path-not-readable"
                | "project-not-readable"
                | "environment-not-readable"
                | "probe-missing"
                | "probe-permission"
                | "probe-error"
                | "probe-output-limit"
                | "probe-timeout"
                | "probe-failed"
                | "probe-empty"
                | "probe-malformed"
                | "runtime-version-unavailable"
                | "mise-executable-unavailable"
                | "mise-query-permission-denied"
                | "mise-query-spawn-failed"
                | "mise-query-timeout"
                | "mise-query-output-limit"
                | "mise-query-failed"
                | "mise-query-signaled"
                | "mise-json-invalid"
                | "mise-not-installed"
                | "mise-project-query-limit"
                | "project-path-missing"
                | "project-path-unavailable"
                | "path-coverage-missing"
                | "project-coverage-missing"
                | "nvm-coverage-missing"
                | "uv-coverage-missing"
                | "rustup-coverage-missing"
                | "project-python-environments-coverage-missing"
                | "project-descriptors-coverage-missing"
                | "legacy-command-diagnostic-suppressed"
        ) {
            reason
        } else {
            "legacy-command-diagnostic-suppressed".to_owned()
        }
    })
}

/// Preserve runtime identity and installation state while reducing old command
/// output through the same parser used by fresh collection.
pub fn project_runtime(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        let mut malformed = false;
        for field in ["version", "cargo_version"] {
            if let Some(version) = object.get_mut(field) {
                if !version.is_null() {
                    let safe = version
                        .as_str()
                        .and_then(crate::collectors::runtime::structural_version);
                    malformed |= safe.is_none();
                    *version = safe.map(Value::String).unwrap_or(Value::Null);
                }
            }
        }
        if malformed && object.get("probe_status").map_or(true, Value::is_null) {
            object.insert(
                "probe_status".to_owned(),
                Value::String("probe-malformed".to_owned()),
            );
        }
        for field in ["probe_status", "cargo_probe_status"] {
            if let Some(status) = object.get_mut(field) {
                if !status.is_null() {
                    *status = Value::String(
                        project_coverage_reason("path", status.as_str().map(ToOwned::to_owned))
                            .unwrap_or_else(|| "legacy-command-diagnostic-suppressed".to_owned()),
                    );
                }
            }
        }
    }
    project_value(value)
}

pub fn project_state(state_type: &str, value: Value) -> Value {
    if matches!(
        state_type,
        "runtime"
            | "developer-toolchain-path-active"
            | "developer-toolchain-manager-installed"
            | "developer-toolchain-project-environment"
    ) {
        project_runtime(value)
    } else {
        project_value(value)
    }
}

/// Select runtime projection by the writer's real event domain. The V1 runtime
/// writer uses software; toolchain events declare their state domain in details.
pub fn project_history_payload(
    event_type: &str,
    category: &str,
    details: Option<&Value>,
    value: Value,
) -> Value {
    if category == "runtime"
        || (category == "software"
            && matches!(
                event_type,
                "runtime_discovered" | "runtime_state_changed" | "runtime_removed"
            ))
    {
        project_runtime(value)
    } else if category == "toolchain"
        && matches!(
            event_type,
            "toolchain_state_discovered" | "toolchain_state_changed" | "toolchain_state_removed"
        )
    {
        project_state(
            details
                .and_then(|details| details.get("state_type"))
                .and_then(Value::as_str)
                .unwrap_or(""),
            value,
        )
    } else {
        project_value(value)
    }
}

/// Existing Git wire fields preserve nullable uncertainty. Diagnostics use only
/// collector-owned static status codes; legacy raw errors remain suppressed.
pub(crate) fn git_wire_state(git: &serde_json::Map<String, Value>) -> Value {
    let mut value = serde_json::json!({
        "is_repo":git.get("is_repo").and_then(Value::as_bool),
        "branch":git.get("branch").and_then(Value::as_str),
        "head":git.get("head").and_then(Value::as_str),
        "last_commit_at":git.get("last_commit_at").and_then(Value::as_str),
        "remote":git.get("remote").and_then(Value::as_str),
        "dirty":git.get("dirty").and_then(Value::as_bool),
    });
    if let Some(status) = git
        .get("probe_status")
        .and_then(Value::as_str)
        .filter(|status| !matches!(*status, "healthy" | "not_a_repo"))
    {
        value["probe_status"] = Value::String(
            if matches!(
                status,
                "healthy"
                    | "not_a_repo"
                    | "partial_status_failed"
                    | "partial_probe_failed"
                    | "timeout"
                    | "permission_denied"
                    | "missing_executable"
                    | "output_limit"
                    | "failed"
                    | "malformed_output"
            ) {
                status
            } else {
                "unavailable"
            }
            .into(),
        );
    }
    value
}
