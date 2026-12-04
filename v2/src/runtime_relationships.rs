//! Reduced Developer relationships, derived from existing admitted observations.
//! No source reads, manager commands, installation authority or dependency solver.
use crate::coverage::{CoverageRecord, CoverageStatus};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
pub fn runtime_ref(state: &Value) -> String {
    let k = crate::runtime_identity::runtime_identity_key(state);
    let mut h = Sha256::new();
    h.update(b"runtime-relationship-v1");
    for part in [k.kind, k.manager, k.anchor, k.project] {
        h.update([0]);
        h.update(part.as_bytes());
    }
    format!("runtime-ref:{:x}", h.finalize())
}
fn numeric(text: &str) -> Option<[u64; 3]> {
    let parts = text.split('.').collect::<Vec<_>>();
    if parts.len() != 3 {
        return None;
    }
    let mut out = [0; 3];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty()
            || !p.bytes().all(|b| b.is_ascii_digit())
            || p.len() > 1 && p.starts_with('0')
        {
            return None;
        }
        out[i] = p.parse().ok()?;
    }
    Some(out)
}
fn observed(text: &str) -> Option<[u64; 3]> {
    let safe = crate::collectors::runtime::structural_version(text)?;
    let token = safe
        .split_whitespace()
        .find(|s| s.as_bytes().first().is_some_and(u8::is_ascii_digit) || s.starts_with('v'))?;
    numeric(token.strip_prefix('v').unwrap_or(token))
}
pub fn compare(
    project: &str,
    tool: &str,
    requested: &str,
    descriptor_path: &str,
    runtimes: &[(String, Value)],
    coverage: &[CoverageRecord],
) -> Value {
    let mut out = json!({"status":"declared_without_verified_runtime","association":"unestablished","runtime_refs":[],"verified":false,"causation":"not-inferred","comparison_basis":"exact_numeric_release_only"});
    let requirement = match descriptor_path {
        "pyproject.toml" => requested.strip_prefix("=="),
        "package.json" => Some(
            requested
                .strip_prefix('=')
                .unwrap_or(requested)
                .strip_prefix('v')
                .unwrap_or(requested.strip_prefix('=').unwrap_or(requested)),
        ),
        ".python-version" | "rust-toolchain" | "rust-toolchain.toml" => Some(requested),
        ".nvmrc" | ".node-version" => Some(requested.strip_prefix('v').unwrap_or(requested)),
        _ => None,
    };
    let Some(requirement) = requirement else {
        out["status"] = json!("unsupported_requirement");
        return out;
    };
    let Some(required) = numeric(requirement) else {
        out["status"] = json!("unsupported_requirement");
        return out;
    };
    let healthy = |id: &str| {
        coverage
            .iter()
            .any(|c| c.collector_id == id && c.coverage_status == CoverageStatus::Healthy)
    };
    let family = |s: &Value| {
        s["kind"].as_str().or_else(|| s["name"].as_str()).map(|s| {
            if s == "python3" {
                "python"
            } else if s == "rustc" {
                "rust"
            } else {
                s
            }
        }) == Some(tool)
    };
    let local = runtimes
        .iter()
        .filter(|(_, s)| family(s) && s["project"].as_str() == Some(project))
        .collect::<Vec<_>>();
    let (candidates, basis) = if !local.is_empty() {
        (local, "project_environment")
    } else {
        (
            runtimes
                .iter()
                .filter(|(_, s)| family(s) && s["project"].is_null() && s["active_on_path"] == true)
                .collect::<Vec<_>>(),
            "observed_process_path",
        )
    };
    out["association"] = json!(basis);
    out["runtime_refs"] = json!(candidates
        .iter()
        .map(|(_, s)| runtime_ref(s))
        .collect::<std::collections::BTreeSet<_>>());
    if !healthy("projects") || !healthy("project-descriptors") {
        out["status"] = json!("runtime_unavailable");
        return out;
    }
    if candidates.len() > 1 {
        out["status"] = json!("ambiguous_association");
        return out;
    }
    let Some((_, runtime)) = candidates.first() else {
        if !healthy("path")
            || tool == "python"
                && coverage.iter().any(|c| {
                    c.collector_id == "project-python-environments"
                        && c.coverage_status == CoverageStatus::Degraded
                })
        {
            out["status"] = json!("runtime_unavailable");
        }
        return out;
    };
    let current_environment = runtime["environment_metadata_status"] == "observed";
    if basis == "project_environment"
        && runtime["probe_status"] == "probe-missing"
        && (current_environment || healthy("project-python-environments"))
    {
        out["status"] = json!("missing_required_runtime");
        return out;
    }
    if (basis == "project_environment"
        && !healthy("project-python-environments")
        && !current_environment)
        || basis == "observed_process_path" && !healthy("path")
        || ["probe_status", "cargo_probe_status"]
            .iter()
            .any(|k| runtime[*k].is_string())
    {
        out["status"] = json!("runtime_unavailable");
        return out;
    }
    let Some(version) = runtime["version"].as_str().and_then(observed) else {
        out["status"] = json!("runtime_unavailable");
        return out;
    };
    out["status"] = json!(if version == required {
        "observed_compatible"
    } else {
        "observed_incompatible"
    });
    out["verified"] = json!(true);
    out["observed_version"] = json!(version);
    out
}

/// Restrict metadata before parsing coverage enums; hidden malformed rows are inert.
pub(crate) fn developer_coverage(
    db: &std::path::Path,
) -> Result<Vec<CoverageRecord>, crate::storage::StorageError> {
    let c = crate::storage::open_database_read_only(db)?;
    let mut q=c.prepare("SELECT collector_id,delivery_mode,coverage_status,last_success_at,reason_code FROM collector_coverage WHERE attribution_profile='developer' AND attribution_status='resolved'")?;
    let rows = q.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, mode, status, last, reason) = row?;
        out.push(
            CoverageRecord::new(
                id,
                crate::coverage::DeliveryMode::parse(&mode).map_err(|_| {
                    crate::storage::StorageError::Invalid("invalid developer coverage")
                })?,
                CoverageStatus::parse(&status).map_err(|_| {
                    crate::storage::StorageError::Invalid("invalid developer coverage")
                })?,
                last,
                reason,
            )
            .map_err(|_| crate::storage::StorageError::Invalid("invalid developer coverage"))?,
        );
    }
    Ok(out)
}

pub(crate) fn safe_requirement(value: &str) -> bool {
    [
        "stable", "nightly", "beta", "system", "latest", "lts/*", "node",
    ]
    .contains(&value)
        || value.len() <= 240
            && value.bytes().any(|b| b.is_ascii_digit())
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || b"v. <>=!~^*|,+-".contains(&b))
}
