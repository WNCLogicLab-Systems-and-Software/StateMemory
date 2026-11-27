use crate::generated_cleanup::prune_generated_detail_views;
use crate::generated_manifest::GeneratedSession;
use crate::history::HistoryEvent;
use crate::runtime_identity::runtime_detail_filename;
use crate::snapshot::PeriodicCoverageInput;
use chrono::{DateTime, FixedOffset};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};

pub fn render_system_provenance_view(
    generated_root: &Path,
    observed_at: &str,
    runtimes: &[Value],
    projects: &[Value],
    project_environment_states: &[Value],
    coverage: &BTreeMap<String, PeriodicCoverageInput>,
    recent_events: &[HistoryEvent],
) -> std::io::Result<Vec<PathBuf>> {
    let path = generated_root.join("Systems").join("System Provenance.md");
    let duplicate_names = duplicate_runtime_names(runtimes);

    let mut lines = vec![
        "# 🧬 System Provenance".to_owned(),
        String::new(),
        "[[Generated/Systems/Kubuntu Workstation|← Workstation]] · [[Generated/Systems/Setup History|Setup History]] · [[Generated/Daily/Today|Today]]".to_owned(),
        String::new(),
        "> [!summary] Provenance ledger".to_owned(),
        "> Direct discoveries mean **first observed by StateMemory**, not an unsupported historical install time.".to_owned(),
        format!(
            "> Current runtimes/environments: **{}** · Projects: **{}**",
            runtimes.len(),
            projects.len()
        ),
        String::new(),
        "## Collector coverage".to_owned(),
        String::new(),
        "| Collector | Complete | Status |".to_owned(),
        "|---|---|---|".to_owned(),
    ];

    let mut coverage_items = coverage.iter().collect::<Vec<_>>();
    coverage_items.sort_by_key(|(collector_id, _)| collector_id.to_lowercase());
    for (collector_id, state) in coverage_items {
        lines.push(format!(
            "| {} | {} | {} |",
            table_text(collector_id),
            if state.complete { "yes" } else { "no" },
            table_text(state.status.as_deref().unwrap_or("ok"))
        ));
    }

    lines.extend([
        String::new(),
        "## Runtime installations".to_owned(),
        String::new(),
        "| Runtime | Version | Manager | Scope | PATH | Install root |".to_owned(),
        "|---|---|---|---|---|---|".to_owned(),
    ]);

    const MAX_PROVENANCE_ROWS: usize = 50;

    for runtime in runtimes.iter().take(MAX_PROVENANCE_ROWS) {
        let name = runtime_name(runtime);
        let duplicate_count = duplicate_names.get(&name).copied().unwrap_or(1);
        let filename = runtime_detail_filename(runtime, duplicate_count);
        let version = string_or(runtime.get("version"), "—");
        let manager = string_or(runtime.get("manager"), "—");
        let scope = string_or(runtime.get("scope"), "—");
        let install_root = string_or(runtime.get("install_root"), "—");
        let label = format!(
            "{name} · {} · {version}",
            runtime
                .get("manager")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .unwrap_or("path")
        );
        let link = wikilink(
            &format!("Generated/Systems/Runtimes/{filename}"),
            Some(&label),
            true,
        );
        lines.push(format!(
            "| {link} | {} | {} | {} | {} | `{}` |",
            table_text(&version),
            table_text(&manager),
            table_text(&scope),
            if runtime
                .get("active_on_path")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                "yes"
            } else {
                "no"
            },
            code_text(&install_root),
        ));
    }
    if runtimes.is_empty() {
        lines.push("| — | — | — | — | — | — |".to_owned());
    } else if runtimes.len() > MAX_PROVENANCE_ROWS {
        lines.push(String::new());
        lines.push(format!(
            "> [!note] Bounded view: showing 50 of {} runtime installations. See [[Generated/Systems/Kubuntu Workstation|Workstation]] or [[Views/Runtimes.base|Runtimes Base]] for all.",
            runtimes.len()
        ));
    }

    lines.extend([
        String::new(),
        "## Project environment definitions".to_owned(),
        String::new(),
    ]);
    let descriptor_by_project = project_environment_states
        .iter()
        .filter_map(|state| {
            state
                .get("project")
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty())
                .map(|name| (name.to_owned(), state))
        })
        .collect::<HashMap<_, _>>();

    if projects.is_empty() {
        lines.push("No projects were successfully observed in this scan.".to_owned());
    } else {
        lines.extend([
            "| Project | Descriptors | Requirements |".to_owned(),
            "|---|---|---|".to_owned(),
        ]);
        let mut sorted_projects = projects.iter().collect::<Vec<_>>();
        sorted_projects.sort_by_key(|project| {
            project
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_lowercase()
        });
        let total_projects = sorted_projects.len();
        for project in sorted_projects.into_iter().take(MAX_PROVENANCE_ROWS) {
            let name = project
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let descriptors = descriptor_by_project
                .get(name)
                .and_then(|state| state.get("descriptors"))
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let descriptor_names = descriptors
                .iter()
                .filter_map(Value::as_object)
                .map(|descriptor| {
                    format!(
                        "`{}`",
                        code_text(
                            descriptor
                                .get("path")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                        )
                    )
                })
                .collect::<Vec<_>>();
            let descriptor_names = if descriptor_names.is_empty() {
                "—".to_owned()
            } else {
                descriptor_names.join(", ")
            };
            let requirements = requirements_summary(descriptors);
            let project_link = wikilink(
                &format!("Generated/Projects/Details/{name}"),
                Some(name),
                true,
            );
            lines.push(format!(
                "| {project_link} | {descriptor_names} | {} |",
                table_text(&requirements)
            ));
        }
        if total_projects > MAX_PROVENANCE_ROWS {
            lines.push(String::new());
            lines.push(format!(
                "> [!note] Bounded view: showing 50 of {} project definitions to preserve graph aesthetics. See [[Generated/Projects/Dashboard|Projects Dashboard]] or [[Views/Projects.base|Projects Base]] for all.",
                total_projects
            ));
        }
    }

    lines.extend([
        String::new(),
        "## Recent provenance lifecycle".to_owned(),
        String::new(),
    ]);
    if recent_events.is_empty() {
        lines.push("- No recent provenance lifecycle events.".to_owned());
    } else {
        for event in recent_events.iter().take(20) {
            lines.push(event_line(event));
        }
    }

    lines.extend([
        String::new(),
        "## Package provenance".to_owned(),
        String::new(),
        "APT install/upgrade/remove/purge reconstruction remains in [[Generated/Systems/Setup History|Setup History]].".to_owned(),
        String::new(),
        format!("Last scan: `{observed_at}`"),
        String::new(),
    ]);

    let rel = Path::new("Systems/System Provenance.md");
    let outcome = {
        let mut session = GeneratedSession::open(generated_root).map_err(std::io::Error::from)?;
        let outcome = session
            .stage_file(
                rel,
                lines.join("\n").as_bytes(),
                "provenance",
                "core",
                observed_at,
                true,
            )
            .map_err(std::io::Error::from)?;
        session.commit().map_err(std::io::Error::from)?;
        outcome
    };
    prune_generated_detail_views(
        generated_root,
        projects,
        runtimes,
        collector_authoritative(coverage, "projects"),
        runtime_cleanup_authoritative(coverage),
    )?;
    if outcome.is_managed() {
        Ok(vec![path])
    } else {
        Ok(Vec::new())
    }
}

fn collector_authoritative(
    coverage: &BTreeMap<String, PeriodicCoverageInput>,
    collector_id: &str,
) -> bool {
    coverage
        .get(collector_id)
        .is_some_and(|state| state.complete && state.status.as_deref() != Some("disabled"))
}

fn runtime_cleanup_authoritative(coverage: &BTreeMap<String, PeriodicCoverageInput>) -> bool {
    ["path", "nvm", "uv", "rustup", "project-python-environments"]
        .iter()
        .all(|collector_id| collector_authoritative(coverage, collector_id))
}

fn requirements_summary(descriptors: &[Value]) -> String {
    let mut values = Vec::new();
    for descriptor in descriptors {
        let Some(requirements) = descriptor.get("requirements").and_then(Value::as_object) else {
            continue;
        };
        let mut items = requirements.iter().collect::<Vec<_>>();
        items.sort_by_key(|(key, _)| *key);
        for (kind, value) in items {
            values.push(format!("{kind} {}", pythonish_value(value)));
        }
    }
    if values.is_empty() {
        "—".to_owned()
    } else {
        values.join(", ")
    }
}

fn pythonish_value(value: &Value) -> String {
    match value {
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Null => "None".to_owned(),
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

fn event_line(event: &HistoryEvent) -> String {
    let stamp = DateTime::<FixedOffset>::parse_from_rfc3339(&event.occurred_at)
        .map(|stamp| stamp.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|_| event.occurred_at.clone());
    let event_type = title_case_event(&event.event_type);
    let subject = if event.subject.is_empty() {
        "unknown"
    } else {
        &event.subject
    };
    format!("- `{stamp}` **{event_type}** — {subject}")
}

fn title_case_event(value: &str) -> String {
    value
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn duplicate_runtime_names(runtimes: &[Value]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for runtime in runtimes {
        *counts.entry(runtime_name(runtime)).or_insert(0) += 1;
    }
    counts
}

fn runtime_name(runtime: &Value) -> String {
    runtime
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| runtime.get("kind").and_then(Value::as_str))
        .unwrap_or("runtime")
        .to_owned()
}

fn string_or(value: Option<&Value>, fallback: &str) -> String {
    match value {
        Some(Value::String(value)) if !value.is_empty() => value.clone(),
        Some(Value::Null) | None => fallback.to_owned(),
        Some(value) => value.to_string(),
    }
}

fn wikilink(target: &str, label: Option<&str>, table: bool) -> String {
    match label {
        None => format!("[[{target}]]"),
        Some(label) if table => format!("[[{target}\\|{label}]]"),
        Some(label) => format!("[[{target}|{label}]]"),
    }
}

fn table_text(value: &str) -> String {
    value.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn code_text(value: &str) -> String {
    value
        .replace('`', "'")
        .replace('|', "\\|")
        .replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn healthy_coverage() -> BTreeMap<String, PeriodicCoverageInput> {
        [
            "projects",
            "path",
            "nvm",
            "uv",
            "rustup",
            "project-python-environments",
        ]
        .into_iter()
        .map(|id| {
            (
                id.to_owned(),
                PeriodicCoverageInput {
                    complete: true,
                    status: None,
                },
            )
        })
        .collect()
    }

    #[test]
    fn renders_system_provenance_and_authoritatively_prunes_stale_details() {
        let root = tempdir().unwrap();
        let project = json!({
            "name": "demo",
            "path": "/home/test/Projects/demo",
            "types": ["rust"],
            "git": {"is_repo": false, "dirty": false}
        });
        let runtime = json!({
            "kind": "python",
            "name": "python3",
            "version": "Python 3.13",
            "manager": "system",
            "scope": "system",
            "source": "path",
            "install_root": "/usr",
            "executable_path": "/usr/bin/python3",
            "real_path": "/usr/bin/python3.13",
            "project": null,
            "active_on_path": true
        });
        let descriptor = json!({
            "project": "demo",
            "descriptors": [{
                "path": "Cargo.toml",
                "requirements": {"rust": ">=1.80"}
            }]
        });

        let stale_project = root.path().join("Projects/Details/stale.md");
        let stale_runtime = root.path().join("Systems/Runtimes/stale.md");
        let valid_fm = "---\nsm_schema: \"statememory.obsidian.v1\"\nsm_source: \"statememory\"\nsm_generated: true\n---\n# Stale\n";
        crate::generated_manifest::publish_manifest_file(
            root.path(),
            Path::new("Projects/Details/stale.md"),
            valid_fm.as_bytes(),
            "project:stale",
            "developer",
            "2026-09-20T20:00:00-04:00",
        )
        .unwrap();
        crate::generated_manifest::publish_manifest_file(
            root.path(),
            Path::new("Systems/Runtimes/stale.md"),
            valid_fm.as_bytes(),
            "runtime:stale",
            "developer",
            "2026-09-20T20:00:00-04:00",
        )
        .unwrap();
        let unmanifested_forged = root.path().join("Projects/Details/forged.md");
        fs::write(&unmanifested_forged, valid_fm).unwrap();

        render_system_provenance_view(
            root.path(),
            "2026-09-20T20:30:00-04:00",
            &[runtime],
            &[project],
            &[descriptor],
            &healthy_coverage(),
            &[],
        )
        .unwrap();

        let text = fs::read_to_string(root.path().join("Systems/System Provenance.md")).unwrap();
        assert!(text.contains("# 🧬 System Provenance"));
        assert!(text.contains("| path | yes | ok |"));
        assert!(text.contains("Generated/Systems/Runtimes/python3"));
        assert!(text.contains("`Cargo.toml`"));
        assert!(text.contains("rust >=1.80"));
        assert!(!stale_project.exists());
        assert!(!stale_runtime.exists());
        assert!(unmanifested_forged.exists());
    }

    #[test]
    fn degraded_coverage_preserves_stale_details() {
        let root = tempdir().unwrap();
        let stale_project = root.path().join("Projects/Details/stale.md");
        let stale_runtime = root.path().join("Systems/Runtimes/stale.md");
        fs::create_dir_all(stale_project.parent().unwrap()).unwrap();
        fs::create_dir_all(stale_runtime.parent().unwrap()).unwrap();
        fs::write(&stale_project, "project").unwrap();
        fs::write(&stale_runtime, "runtime").unwrap();

        let mut coverage = healthy_coverage();
        coverage.insert(
            "projects".to_owned(),
            PeriodicCoverageInput {
                complete: false,
                status: Some("root-unavailable".to_owned()),
            },
        );
        coverage.insert(
            "uv".to_owned(),
            PeriodicCoverageInput {
                complete: false,
                status: Some("not-readable".to_owned()),
            },
        );

        render_system_provenance_view(
            root.path(),
            "2026-09-20T20:30:00-04:00",
            &[],
            &[],
            &[],
            &coverage,
            &[],
        )
        .unwrap();

        assert!(stale_project.exists());
        assert!(stale_runtime.exists());
    }
}
