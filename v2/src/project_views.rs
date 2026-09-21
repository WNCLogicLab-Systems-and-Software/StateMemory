use crate::history::HistoryEvent;
use crate::project_metadata::{metadata_for_project, ProjectMetadata};
use crate::runtime_identity::runtime_detail_filename;
use chrono::{DateTime, FixedOffset};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub fn render_project_metadata_views(
    generated_root: &Path,
    observed_at: &str,
    projects: &[Value],
    metadata: &BTreeMap<String, ProjectMetadata>,
    daily_events: &[HistoryEvent],
    runtimes: &[Value],
    project_environment_states: &[Value],
) -> std::io::Result<Vec<PathBuf>> {
    let root = generated_root;
    let dashboard_path = root.join("Projects").join("Dashboard.md");
    let duplicate_runtime_names = duplicate_runtime_names(runtimes);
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

    let mut grouped = BTreeMap::<String, Vec<&Value>>::new();
    for project in projects {
        let Some(name) = project_name(project) else {
            continue;
        };
        let organization = metadata_for_project(name, metadata);
        grouped
            .entry(organization.category)
            .or_default()
            .push(project);
    }

    let expected_category_paths = grouped
        .keys()
        .map(|category| category_path(root, category))
        .collect::<Vec<_>>();
    let expected_detail_paths = projects
        .iter()
        .filter_map(project_name)
        .map(|name| {
            root.join("Projects")
                .join("Details")
                .join(format!("{name}.md"))
        })
        .collect::<Vec<_>>();

    prune_stale_markdown(
        &root.join("Projects").join("Categories"),
        &expected_category_paths,
    )?;
    prune_stale_markdown(
        &root.join("Projects").join("Details"),
        &expected_detail_paths,
    )?;

    let mut generated = Vec::new();
    atomic_write(
        &dashboard_path,
        &dashboard_markdown(observed_at, &grouped, metadata),
    )?;
    generated.push(dashboard_path);

    for category in sorted_categories(&grouped) {
        let path = category_path(root, category);
        atomic_write(
            &path,
            &category_markdown(
                observed_at,
                category,
                grouped.get(category).map(Vec::as_slice).unwrap_or_default(),
                metadata,
            ),
        )?;
        generated.push(path);
    }

    for project in projects {
        let Some(name) = project_name(project) else {
            continue;
        };
        let organization = metadata_for_project(name, metadata);
        let path = root
            .join("Projects")
            .join("Details")
            .join(format!("{name}.md"));
        atomic_write(
            &path,
            &project_detail_markdown(
                observed_at,
                project,
                &organization.category,
                &organization.status,
                daily_events,
                descriptor_by_project.get(name).copied(),
                runtimes,
                &duplicate_runtime_names,
            ),
        )?;
        generated.push(path);
    }

    Ok(generated)
}

fn dashboard_markdown(
    observed_at: &str,
    grouped: &BTreeMap<String, Vec<&Value>>,
    metadata: &BTreeMap<String, ProjectMetadata>,
) -> String {
    let project_count = grouped.values().map(Vec::len).sum::<usize>();
    let mut lines = vec![
        "# 🛠 Project Dashboard".to_owned(),
        String::new(),
        "[[Generated/Daily/Today|Today]] · [[Generated/Systems/Kubuntu Workstation|Workstation]] · [[Generated/Systems/System Provenance|System Provenance]]".to_owned(),
        String::new(),
        "> [!summary] Workspace".to_owned(),
        format!("> Projects visible: **{project_count}**"),
        format!("> Categories: **{}**", grouped.len()),
        String::new(),
        "> Categories and statuses come from your human-owned `projects.json`; Git/runtime state remains directly observed.".to_owned(),
        String::new(),
    ];

    if grouped.is_empty() {
        lines.push("No projects are currently visible.".to_owned());
        lines.push(String::new());
    }

    for category in sorted_categories(grouped) {
        let mut projects = grouped.get(category).cloned().unwrap_or_default();
        projects.sort_by_key(|project| {
            project_name(project)
                .unwrap_or_default()
                .to_lowercase()
        });
        lines.extend([
            format!("## {category}"),
            String::new(),
            wikilink(
                &category_link_target(category),
                Some(&format!("Open {category} →")),
                false,
            ),
            String::new(),
            "| Project | Status | Type | Branch | Commit | Worktree |".to_owned(),
            "|---|---|---|---|---|---|".to_owned(),
        ]);
        for project in projects {
            let Some(name) = project_name(project) else {
                continue;
            };
            let organization = metadata_for_project(name, metadata);
            lines.push(project_table_row(project, &organization.status));
        }
        lines.push(String::new());
    }

    lines.push(format!("Last scan: `{observed_at}`"));
    lines.push(String::new());
    lines.join("\n")
}

fn category_markdown(
    observed_at: &str,
    category: &str,
    projects: &[&Value],
    metadata: &BTreeMap<String, ProjectMetadata>,
) -> String {
    let mut lines = vec![
        format!("# 🗂 {category}"),
        String::new(),
        "[[Generated/Projects/Dashboard|← Project Dashboard]] · [[Generated/Daily/Today|Today]] · [[Generated/Systems/System Provenance|System Provenance]]".to_owned(),
        String::new(),
        "> [!summary] Category".to_owned(),
        format!("> Projects: **{}**", projects.len()),
        String::new(),
        "| Project | Status | Type | Branch | Commit | Worktree |".to_owned(),
        "|---|---|---|---|---|---|".to_owned(),
    ];

    let mut projects = projects.to_vec();
    projects.sort_by_key(|project| {
        project_name(project)
            .unwrap_or_default()
            .to_lowercase()
    });
    for project in projects {
        let Some(name) = project_name(project) else {
            continue;
        };
        let organization = metadata_for_project(name, metadata);
        lines.push(project_table_row(project, &organization.status));
    }
    lines.extend([String::new(), format!("Last scan: `{observed_at}`"), String::new()]);
    lines.join("\n")
}

#[allow(clippy::too_many_arguments)]
fn project_detail_markdown(
    observed_at: &str,
    project: &Value,
    category: &str,
    status: &str,
    daily_events: &[HistoryEvent],
    descriptor_state: Option<&Value>,
    runtimes: &[Value],
    duplicate_runtime_names: &BTreeMap<String, usize>,
) -> String {
    let name = project_name(project).unwrap_or_default();
    let git = project.get("git").and_then(Value::as_object);
    let types = project_types(project);
    let branch = git
        .and_then(|git| git.get("branch"))
        .and_then(Value::as_str)
        .unwrap_or("—");
    let commit = git
        .and_then(|git| git.get("head"))
        .and_then(Value::as_str)
        .unwrap_or("—");
    let short_commit = if commit == "—" {
        commit
    } else {
        &commit[..commit.len().min(10)]
    };
    let dirty = git
        .and_then(|git| git.get("dirty"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let worktree = if dirty { "dirty" } else { "clean" };
    let is_repo = git
        .and_then(|git| git.get("is_repo"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let last_commit_at = git
        .and_then(|git| git.get("last_commit_at"))
        .and_then(Value::as_str)
        .unwrap_or("—");
    let remote = git
        .and_then(|git| git.get("remote"))
        .and_then(Value::as_str)
        .unwrap_or("—");
    let location = project
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default();

    let mut lines = vec![
        format!("# 🛠 {name}"),
        String::new(),
        format!(
            "[[Generated/Projects/Dashboard|← Projects]] · {} · [[Generated/Daily/Today|Today]] · [[Generated/Systems/System Provenance|System Provenance]]",
            wikilink(&category_link_target(category), Some(category), false)
        ),
        String::new(),
        "> [!summary] Project".to_owned(),
        format!("> Category: **{category}**"),
        format!("> Status: **{status}**"),
        format!("> Type: **{types}**"),
        format!("> Git: `{branch}` @ `{short_commit}` · **{worktree}**"),
        String::new(),
        "## Location".to_owned(),
        String::new(),
        format!("`{location}`"),
        String::new(),
        "## Git".to_owned(),
        String::new(),
        format!("- Repository: **{}**", if is_repo { "yes" } else { "no" }),
        format!("- Branch: `{branch}`"),
        format!("- Commit: `{commit}`"),
        format!("- Last commit: `{last_commit_at}`"),
        format!("- Worktree: **{worktree}**"),
        format!("- Remote: `{remote}`"),
        String::new(),
    ];

    lines.extend(project_provenance_lines(
        name,
        descriptor_state,
        runtimes,
        duplicate_runtime_names,
    ));
    lines.extend([String::new(), "## Activity today".to_owned(), String::new()]);

    let project_events = daily_events
        .iter()
        .filter(|event| {
            event.observation_type == "observed"
                && event.category == "project"
                && event.subject == name
        })
        .collect::<Vec<_>>();
    if project_events.is_empty() {
        lines.push("- No project-state changes recorded today.".to_owned());
    } else {
        for event in project_events.iter().rev().take(10).rev() {
            lines.push(project_event_summary(event));
        }
    }

    lines.extend([String::new(), format!("Last scan: `{observed_at}`"), String::new()]);
    lines.join("\n")
}

fn project_provenance_lines(
    project_name: &str,
    descriptor_state: Option<&Value>,
    runtimes: &[Value],
    duplicate_runtime_names: &BTreeMap<String, usize>,
) -> Vec<String> {
    let mut lines = vec![
        "## Environment / Provenance".to_owned(),
        String::new(),
        "[[Generated/Systems/System Provenance|System Provenance]]".to_owned(),
        String::new(),
    ];

    let descriptors = descriptor_state
        .and_then(|state| state.get("descriptors"))
        .and_then(Value::as_array);
    if let Some(descriptors) = descriptors.filter(|items| !items.is_empty()) {
        lines.push("**Environment descriptors**".to_owned());
        for descriptor in descriptors {
            let Some(descriptor) = descriptor.as_object() else {
                continue;
            };
            let path = descriptor
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let digest = descriptor
                .get("sha256")
                .and_then(Value::as_str)
                .unwrap_or("");
            let digest = &digest[..digest.len().min(12)];
            let requirements = requirements_summary(std::slice::from_ref(&Value::Object(
                descriptor.clone(),
            )));
            let suffix = if requirements == "—" {
                String::new()
            } else {
                format!(" · {requirements}")
            };
            lines.push(format!(
                "- `{path}` · SHA-256 `{digest}`{suffix}"
            ));
        }
    } else {
        lines.push("- No approved environment descriptors observed.".to_owned());
    }

    lines.extend([String::new(), "**Project-owned runtimes**".to_owned()]);
    let owned = runtimes
        .iter()
        .filter(|runtime| {
            runtime
                .get("project")
                .and_then(Value::as_str)
                .unwrap_or_default()
                == project_name
        })
        .collect::<Vec<_>>();
    if owned.is_empty() {
        lines.push("- No project-owned runtime environment observed.".to_owned());
    } else {
        for runtime in owned {
            let name = runtime
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| runtime.get("kind").and_then(Value::as_str))
                .unwrap_or("runtime");
            let duplicate_count = duplicate_runtime_names.get(name).copied().unwrap_or(1);
            let filename = runtime_detail_filename(runtime, duplicate_count);
            let manager = runtime
                .get("manager")
                .and_then(Value::as_str)
                .unwrap_or("path");
            let version = runtime
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or("version unavailable");
            lines.push(format!(
                "- {} · {version}",
                wikilink(
                    &format!("Generated/Systems/Runtimes/{filename}"),
                    Some(&format!("{name} · {manager}")),
                    false,
                )
            ));
        }
    }
    lines
}

fn project_table_row(project: &Value, status: &str) -> String {
    let name = project_name(project).unwrap_or_default();
    let git = project.get("git").and_then(Value::as_object);
    let branch = git
        .and_then(|git| git.get("branch"))
        .and_then(Value::as_str)
        .unwrap_or("—");
    let commit = git
        .and_then(|git| git.get("head"))
        .and_then(Value::as_str)
        .unwrap_or("—");
    let commit = if commit == "—" {
        commit
    } else {
        &commit[..commit.len().min(10)]
    };
    let dirty = git
        .and_then(|git| git.get("dirty"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let worktree = if dirty { "dirty" } else { "clean" };
    let link = wikilink(
        &format!("Generated/Projects/Details/{name}"),
        Some(name),
        true,
    );
    format!(
        "| {link} | {status} | {} | {branch} | {commit} | {worktree} |",
        project_types(project)
    )
}

fn project_event_summary(event: &HistoryEvent) -> String {
    let label = match event.event_type.as_str() {
        "project_discovered" => "Project discovered".to_owned(),
        "project_state_changed" => "Project changed".to_owned(),
        "project_removed" => "Project removed".to_owned(),
        "project_environment_discovered" => "Project environment discovered".to_owned(),
        "project_environment_changed" => "Project environment changed".to_owned(),
        "project_environment_removed" => "Project environment removed".to_owned(),
        other => title_case_event(other),
    };
    let stamp = event_time(&event.occurred_at);

    let state = event.after_state.as_ref().or(event.before_state.as_ref());
    let detail = state
        .and_then(|state| state.get("git"))
        .and_then(Value::as_object)
        .filter(|git| git.get("is_repo").and_then(Value::as_bool).unwrap_or(false))
        .map(|git| {
            let branch = git
                .get("branch")
                .and_then(Value::as_str)
                .unwrap_or("detached");
            let commit = git
                .get("head")
                .and_then(Value::as_str)
                .unwrap_or("—");
            let commit = if commit == "—" {
                commit
            } else {
                &commit[..commit.len().min(10)]
            };
            let worktree = if git.get("dirty").and_then(Value::as_bool).unwrap_or(false) {
                "dirty"
            } else {
                "clean"
            };
            format!(" — `{branch}` @ `{commit}`, {worktree}")
        })
        .unwrap_or_default();

    format!("- `{stamp}` **{label}**{detail}")
}

fn requirements_summary(descriptors: &[Value]) -> String {
    let mut values = Vec::new();
    for descriptor in descriptors {
        let Some(requirements) = descriptor.get("requirements").and_then(Value::as_object) else {
            continue;
        };
        let mut items = requirements.iter().collect::<Vec<_>>();
        items.sort_by(|(left, _), (right, _)| left.cmp(right));
        for (kind, value) in items {
            let value = value
                .as_str()
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| value.to_string());
            values.push(format!("{kind} {value}"));
        }
    }
    if values.is_empty() {
        "—".to_owned()
    } else {
        values.join(", ")
    }
}

fn project_name(project: &Value) -> Option<&str> {
    project
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
}

fn project_types(project: &Value) -> String {
    let Some(types) = project.get("types").and_then(Value::as_array) else {
        return "unclassified".to_owned();
    };
    if types.is_empty() {
        return "unclassified".to_owned();
    }
    types
        .iter()
        .map(|item| item.as_str().map(ToOwned::to_owned).unwrap_or_else(|| item.to_string()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn duplicate_runtime_names(runtimes: &[Value]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for runtime in runtimes {
        let name = runtime
            .get("name")
            .and_then(Value::as_str)
            .or_else(|| runtime.get("kind").and_then(Value::as_str))
            .unwrap_or("runtime")
            .to_owned();
        *counts.entry(name).or_insert(0) += 1;
    }
    counts
}

fn sorted_categories<'a>(grouped: &'a BTreeMap<String, Vec<&Value>>) -> Vec<&'a String> {
    let mut categories = grouped.keys().collect::<Vec<_>>();
    categories.sort_by_key(|category| category.to_lowercase());
    categories
}

fn category_path(root: &Path, category: &str) -> PathBuf {
    root.join("Projects")
        .join("Categories")
        .join(format!("{}.md", category_filename(category)))
}

fn category_link_target(category: &str) -> String {
    format!("Generated/Projects/Categories/{}", category_filename(category))
}

fn category_filename(category: &str) -> String {
    let replaced = category.replace('/', " - ").replace('\\', " - ");
    let sanitized = replaced
        .chars()
        .map(|character| {
            if matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '-'
            } else {
                character
            }
        })
        .collect::<String>();
    let collapsed = sanitized.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim().trim_matches('.');
    if trimmed.is_empty() {
        "Uncategorized".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn wikilink(target: &str, label: Option<&str>, table: bool) -> String {
    match label {
        None => format!("[[{target}]]"),
        Some(label) if table => format!("[[{target}\\|{label}]]"),
        Some(label) => format!("[[{target}|{label}]]"),
    }
}

fn event_time(value: &str) -> String {
    DateTime::<FixedOffset>::parse_from_rfc3339(value)
        .map(|stamp| stamp.format("%H:%M").to_string())
        .unwrap_or_else(|_| {
            if value.len() >= 16 {
                value[11..16].to_owned()
            } else {
                "--:--".to_owned()
            }
        })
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

fn prune_stale_markdown(directory: &Path, expected_paths: &[PathBuf]) -> std::io::Result<()> {
    if !directory.exists() {
        return Ok(());
    }
    let expected = expected_paths
        .iter()
        .map(|path| canonical_or_original(path))
        .collect::<Vec<_>>();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().and_then(|value| value.to_str()) != Some("md") {
            continue;
        }
        if !expected.contains(&canonical_or_original(&path)) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn atomic_write(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_file_name(format!(
        "{}.tmp",
        path.file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("generated")
    ));
    fs::write(&temporary, content)?;
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::HistoryEvent;
    use serde_json::json;
    use tempfile::tempdir;

    fn project(name: &str, branch: &str) -> Value {
        json!({
            "name": name,
            "path": format!("/home/test/Projects/{name}"),
            "types": ["rust"],
            "git": {
                "is_repo": true,
                "branch": branch,
                "head": "1234567890abcdef",
                "last_commit_at": "2026-09-20T20:00:00-04:00",
                "remote": "git@github.com:test/demo.git",
                "dirty": false
            }
        })
    }

    fn event(subject: &str) -> HistoryEvent {
        HistoryEvent {
            id: 1,
            occurred_at: "2026-09-20T20:15:00-04:00".to_owned(),
            recorded_at: "2026-09-20T20:15:00-04:00".to_owned(),
            event_type: "project_state_changed".to_owned(),
            category: "project".to_owned(),
            subject: subject.to_owned(),
            source: "statememory-scan".to_owned(),
            observation_type: "observed".to_owned(),
            confidence: "direct".to_owned(),
            before_state: None,
            after_state: Some(project(subject, "main")),
            details: None,
        }
    }

    #[test]
    fn renders_metadata_dashboard_category_and_detail_views() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let projects = vec![project("demo", "main"), project("unknown", "dev")];
        let metadata = BTreeMap::from([(
            "demo".to_owned(),
            ProjectMetadata {
                category: "Development / Tools".to_owned(),
                status: "active".to_owned(),
            },
        )]);

        let paths = render_project_metadata_views(
            &generated,
            "2026-09-20T20:20:00-04:00",
            &projects,
            &metadata,
            &[event("demo")],
            &[],
            &[],
        )
        .unwrap();

        assert_eq!(paths.len(), 5);
        let dashboard = fs::read_to_string(generated.join("Projects/Dashboard.md")).unwrap();
        assert!(dashboard.contains("## Development / Tools"));
        assert!(dashboard.contains("## Uncategorized"));
        assert!(dashboard.contains("[[Generated/Projects/Details/demo\\|demo]]"));
        assert!(dashboard.contains("| active | rust | main | 1234567890 | clean |"));

        let category = fs::read_to_string(
            generated.join("Projects/Categories/Development - Tools.md"),
        )
        .unwrap();
        assert!(category.contains("# 🗂 Development / Tools"));

        let detail = fs::read_to_string(generated.join("Projects/Details/demo.md")).unwrap();
        assert!(detail.contains("> Category: **Development / Tools**"));
        assert!(detail.contains("> Status: **active**"));
        assert!(detail.contains("## Environment / Provenance"));
        assert!(detail.contains("`20:15` **Project changed**"));
    }

    #[test]
    fn stale_category_and_detail_markdown_are_pruned() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let categories = generated.join("Projects/Categories");
        let details = generated.join("Projects/Details");
        fs::create_dir_all(&categories).unwrap();
        fs::create_dir_all(&details).unwrap();
        fs::write(categories.join("Old.md"), "old").unwrap();
        fs::write(details.join("old.md"), "old").unwrap();
        fs::write(details.join("keep.txt"), "keep").unwrap();

        render_project_metadata_views(
            &generated,
            "2026-09-20T20:20:00-04:00",
            &[project("demo", "main")],
            &BTreeMap::new(),
            &[],
            &[],
            &[],
        )
        .unwrap();

        assert!(!categories.join("Old.md").exists());
        assert!(!details.join("old.md").exists());
        assert!(details.join("keep.txt").exists());
        assert!(categories.join("Uncategorized.md").exists());
        assert!(details.join("demo.md").exists());
    }

    #[test]
    fn project_detail_includes_descriptor_and_owned_runtime_provenance() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let descriptor = json!({
            "project": "demo",
            "descriptors": [{
                "path": "Cargo.toml",
                "sha256": "abcdef0123456789",
                "requirements": {"rust": ">=1.80"}
            }]
        });
        let runtime = json!({
            "kind": "python",
            "name": "python3",
            "version": "Python 3.13",
            "manager": "venv",
            "scope": "project",
            "source": "project-venv",
            "install_root": "/home/test/Projects/demo/.venv",
            "executable_path": "/home/test/Projects/demo/.venv/bin/python",
            "real_path": "/usr/bin/python3.13",
            "project": "demo",
            "active_on_path": false,
            "provenance_hint": "project-venv"
        });

        render_project_metadata_views(
            &generated,
            "2026-09-20T20:20:00-04:00",
            &[project("demo", "main")],
            &BTreeMap::new(),
            &[],
            &[runtime],
            &[descriptor],
        )
        .unwrap();

        let detail = fs::read_to_string(generated.join("Projects/Details/demo.md")).unwrap();
        assert!(detail.contains("Cargo.toml"));
        assert!(detail.contains("SHA-256 `abcdef012345`"));
        assert!(detail.contains("rust >=1.80"));
        assert!(detail.contains("python3 · venv"));
        assert!(detail.contains("Python 3.13"));
    }
}
