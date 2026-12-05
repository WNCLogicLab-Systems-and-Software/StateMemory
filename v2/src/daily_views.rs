use crate::history::{HistoryEvent, HistorySummary};
use crate::runtime_identity::{runtime_detail_filename, runtime_identity_key, RuntimeIdentityKey};
use chrono::{DateTime, Datelike, FixedOffset};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};

pub fn render_daily_views(
    generated_root: &Path,
    observed_at: &str,
    projects: &[Value],
    runtimes: &[Value],
    events: &[HistoryEvent],
    history_summary: &HistorySummary,
) -> std::io::Result<Vec<PathBuf>> {
    render_daily_views_for_date(
        generated_root,
        observed_at,
        observed_at.get(..10).unwrap_or(observed_at),
        projects,
        runtimes,
        events,
        history_summary,
    )
}

pub fn render_daily_views_for_date(
    generated_root: &Path,
    observed_at: &str,
    day_key: &str,
    projects: &[Value],
    runtimes: &[Value],
    events: &[HistoryEvent],
    history_summary: &HistorySummary,
) -> std::io::Result<Vec<PathBuf>> {
    let today_path = generated_root.join("Daily").join("Today.md");
    let dated_path = generated_root.join("Daily").join(format!("{day_key}.md"));

    let mut markdown = daily_markdown(
        observed_at,
        day_key,
        projects,
        runtimes,
        events,
        history_summary,
    );
    let mut session = crate::generated_manifest::GeneratedSession::open(generated_root)
        .map_err(std::io::Error::from)?;
    if projects.len() > 15 {
        let mut hubs = Vec::new();
        for (path, entry) in &session.manifest().files {
            if path.starts_with("Projects/Categories/")
                && entry.resource_identity.starts_with("project-category:")
                && session
                    .target_exists(Path::new(path))
                    .map_err(std::io::Error::from)?
            {
                let label = Path::new(path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Category");
                hubs.push(wikilink(
                    &format!("Generated/{}", path.trim_end_matches(".md")),
                    Some(label),
                    false,
                ));
                if hubs.len() == 4 {
                    break;
                }
            }
        }
        if !hubs.is_empty() {
            markdown.push_str(&format!(
                "\n## Available category hubs\n\n{}\n",
                hubs.join(" · ")
            ));
        }
    }
    let mut generated = Vec::new();
    if day_key == observed_at.get(..10).unwrap_or(observed_at) {
        let outcome1 = session
            .stage_file(
                Path::new("Daily/Today.md"),
                markdown.as_bytes(),
                "daily:today",
                "core",
                observed_at,
                true,
            )
            .map_err(std::io::Error::from)?;
        if outcome1.is_managed() {
            generated.push(today_path);
        }
    }
    let dated_rel = PathBuf::from("Daily").join(format!("{day_key}.md"));
    let outcome2 = session
        .stage_file(
            &dated_rel,
            markdown.as_bytes(),
            &format!("daily:{day_key}"),
            "core",
            observed_at,
            true,
        )
        .map_err(std::io::Error::from)?;
    if outcome2.is_managed() {
        generated.push(dated_path);
    }
    let conflicts = session.commit().map_err(std::io::Error::from)?;
    crate::generated_manifest::exclude_conflicted_paths(generated_root, &mut generated, &conflicts);
    Ok(generated)
}

fn daily_markdown(
    observed_at: &str,
    day_key: &str,
    projects: &[Value],
    runtimes: &[Value],
    events: &[HistoryEvent],
    history_summary: &HistorySummary,
) -> String {
    let title = chrono::NaiveDate::parse_from_str(day_key, "%Y-%m-%d")
        .map(|stamp| {
            format!(
                "{}, {} {}, {}",
                stamp.format("%A"),
                stamp.format("%B"),
                stamp.day(),
                stamp.year()
            )
        })
        .unwrap_or_else(|_| observed_at.to_owned());

    let duplicate_names = duplicate_runtime_names(runtimes);
    let project_links = projects
        .iter()
        .filter_map(|project| {
            project_name(project).map(|name| {
                (
                    name.to_owned(),
                    wikilink(
                        &format!("Generated/Projects/Details/{name}"),
                        Some(&format!("{name} details")),
                        false,
                    ),
                )
            })
        })
        .collect::<HashMap<_, _>>();

    let mut runtime_links = HashMap::<RuntimeLinkKey, String>::new();
    for runtime in runtimes {
        let name = runtime_name(runtime);
        let duplicate_count = duplicate_names.get(&name).copied().unwrap_or(1);
        let filename = runtime_detail_filename(runtime, duplicate_count);
        let link = wikilink(
            &format!("Generated/Systems/Runtimes/{filename}"),
            Some(&format!("{name} runtime details")),
            false,
        );
        runtime_links.insert(runtime_link_key(runtime), link.clone());
        runtime_links
            .entry(legacy_runtime_link_key(runtime))
            .or_insert(link);
    }

    let observed_events = dedupe_display_events(
        events
            .iter()
            .filter(|event| event.observation_type == "observed")
            .collect(),
    );
    let today_reconstructed = events
        .iter()
        .filter(|event| event.observation_type == "reconstructed")
        .collect::<Vec<_>>();

    let mut today_event_counts = BTreeMap::<String, usize>::new();
    for event in &today_reconstructed {
        *today_event_counts
            .entry(event.event_type.clone())
            .or_insert(0) += 1;
    }

    let mut lines = vec![
        format!("# 🗓 {title}"),
        String::new(),
        "> [!summary] At a glance".to_owned(),
        format!("> Live changes observed: **{}**", observed_events.len()),
        format!(
            "> Active projects: **{}** · Development runtimes: **{}**",
            projects.len(),
            runtimes.len()
        ),
        ">".to_owned(),
        "> [[Generated/Projects/Dashboard|Projects]] · [[Generated/Systems/Kubuntu Workstation|Workstation]] · [[Generated/Systems/System Provenance|Provenance]]".to_owned(),
        String::new(),
        "## Recent activity".to_owned(),
        String::new(),
    ];

    if observed_events.is_empty() {
        lines.push("- No directly observed changes recorded yet today.".to_owned());
    } else {
        for event in observed_events.iter().rev().take(10) {
            lines.push(event_summary(event, &project_links, &runtime_links));
        }
    }

    lines.extend([String::new(), "## Active work".to_owned(), String::new()]);
    if projects.is_empty() {
        lines
            .push("- No projects currently visible under the configured projects root.".to_owned());
    } else {
        let mut active_project_names = HashSet::<&str>::new();
        for event in events {
            if event.event_type.starts_with("project_") {
                active_project_names.insert(event.subject.as_str());
                if let Some(state) = event.after_state.as_ref().or(event.before_state.as_ref()) {
                    if let Some(name) = state.get("name").and_then(Value::as_str) {
                        active_project_names.insert(name);
                    }
                    if let Some(project) = state.get("project").and_then(Value::as_str) {
                        active_project_names.insert(project);
                    }
                }
            }
        }

        let active_projects = projects
            .iter()
            .filter(|project| {
                let name = project_name(project);
                let has_event = name
                    .map(|n| active_project_names.contains(n))
                    .unwrap_or(false);
                let is_dirty = project
                    .get("git")
                    .and_then(Value::as_object)
                    .and_then(|git| git.get("dirty"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                has_event || is_dirty
            })
            .collect::<Vec<_>>();

        if active_projects.is_empty() {
            lines.push(format!(
                "- No projects were modified today. See all {} projects in [[Generated/Projects/Dashboard|Projects Dashboard]].",
                projects.len()
            ));
        } else if active_projects.len() <= 15 {
            for project in active_projects {
                lines.push(project_summary(project));
            }
            lines.push(String::new());
            lines.push(format!(
                "> [[Generated/Projects/Dashboard|View all {} projects in Projects Dashboard →]]",
                projects.len()
            ));
        } else {
            for project in active_projects.iter().take(10) {
                lines.push(project_summary(project));
            }
            lines.push(String::new());
            lines.push(format!(
                "- … and **{}** more active projects across categories:",
                active_projects.len().saturating_sub(10)
            ));
            lines.push("- Use the category hubs in [[Generated/Projects/Dashboard|Projects Dashboard]] or query [[Generated/Views/Projects.base|Projects Base]] for the complete catalog.".to_owned());
            lines.push(String::new());
            lines.push(format!(
                "> [[Generated/Projects/Dashboard|View all {} projects in Projects Dashboard →]]",
                projects.len()
            ));
        }
    }

    let reconstructed_total = history_summary
        .observation_types
        .get("reconstructed")
        .copied()
        .unwrap_or(0);
    let count = |event_type: &str| {
        history_summary
            .event_types
            .get(event_type)
            .copied()
            .or_else(|| today_event_counts.get(event_type).copied())
            .unwrap_or(0)
    };

    lines.extend([
        String::new(),
        "> [!history]- Reconstructed setup activity".to_owned(),
        format!(
            "> Reconstructed events: **{reconstructed_total}** total; **{}** on this date.",
            today_reconstructed.len()
        ),
        ">".to_owned(),
        format!(
            "> Installed **{}** · Upgraded **{}** · Removed **{}** · Purged **{}**",
            count("software_installed"),
            count("software_upgraded"),
            count("software_removed"),
            count("software_purged"),
        ),
        ">".to_owned(),
        "> [[Generated/Systems/Setup History|Open full setup history →]]".to_owned(),
        String::new(),
        format!("Last scan: `{observed_at}`"),
        String::new(),
    ]);
    lines.join("\n")
}

fn project_summary(project: &Value) -> String {
    let name = project_name(project).unwrap_or_default();
    let link = wikilink(
        &format!("Generated/Projects/Details/{name}"),
        Some(name),
        false,
    );
    let types = project_types(project);
    let git = project.get("git").and_then(Value::as_object);
    let is_repo = git
        .and_then(|git| git.get("is_repo"))
        .and_then(Value::as_bool);
    if is_repo == Some(false) {
        return format!("- **{link}** — {types}; not a Git repository");
    }

    if is_repo.is_none() {
        return format!(
            "- {link} — {types}; Git repository status unknown (observation incomplete)"
        );
    }
    let branch = git
        .and_then(|git| git.get("branch"))
        .and_then(Value::as_str)
        .unwrap_or("detached");
    let branch = crate::obsidian_semantics::markdown_text(branch);
    let commit = git
        .and_then(|git| git.get("head"))
        .and_then(Value::as_str)
        .unwrap_or("—");
    let commit = if commit == "—" {
        commit
    } else {
        &commit[..commit
            .char_indices()
            .nth(10)
            .map(|(i, _)| i)
            .unwrap_or(commit.len())]
    };
    let commit = crate::obsidian_semantics::markdown_text(commit);
    let worktree = crate::project_views::git_worktree_label(git);
    format!("- {link} — {types}; `{branch}` @ `{commit}`; {worktree}")
}

fn event_summary(
    event: &HistoryEvent,
    project_links: &HashMap<String, String>,
    runtime_links: &HashMap<RuntimeLinkKey, String>,
) -> String {
    let label = match event.event_type.as_str() {
        "project_discovered" => "Project discovered".to_owned(),
        "project_state_changed" => "Project changed".to_owned(),
        "project_removed" => "Project removed".to_owned(),
        "project_environment_discovered" => "Project environment discovered".to_owned(),
        "project_environment_changed" => "Project environment changed".to_owned(),
        "project_environment_removed" => "Project environment removed".to_owned(),
        "runtime_discovered" => "Runtime discovered".to_owned(),
        "runtime_state_changed" => "Runtime changed".to_owned(),
        "runtime_removed" => "Runtime removed".to_owned(),
        "software_installed" => "Installed".to_owned(),
        "software_upgraded" => "Upgraded".to_owned(),
        "software_removed" => "Removed".to_owned(),
        "software_purged" => "Purged".to_owned(),
        other => title_case_event(other),
    };
    let subject = linked_event_subject(event, project_links, runtime_links);
    let detail = event_detail(event);
    let suffix = if detail.is_empty() {
        String::new()
    } else {
        format!(" — {detail}")
    };
    format!(
        "- `{}` **{label}** — {subject}{suffix}",
        event_time(&event.occurred_at)
    )
}

fn linked_event_subject(
    event: &HistoryEvent,
    project_links: &HashMap<String, String>,
    runtime_links: &HashMap<RuntimeLinkKey, String>,
) -> String {
    if event.event_type.starts_with("project_") {
        return project_links
            .get(&event.subject)
            .cloned()
            .unwrap_or_else(|| event.subject.clone());
    }
    if event.event_type.starts_with("runtime_") {
        if let Some(state) = event.after_state.as_ref().or(event.before_state.as_ref()) {
            if let Some(link) = runtime_links.get(&runtime_link_key(state)) {
                return link.clone();
            }
            if let Some(link) = runtime_links.get(&legacy_runtime_link_key(state)) {
                return link.clone();
            }
        }
    }
    if event.subject.is_empty() {
        "unknown".to_owned()
    } else {
        event.subject.clone()
    }
}

fn event_detail(event: &HistoryEvent) -> String {
    let Some(state) = event.after_state.as_ref().or(event.before_state.as_ref()) else {
        return String::new();
    };
    if event.event_type.starts_with("project_") {
        if let Some(git) = state.get("git").and_then(Value::as_object) {
            if git.get("is_repo").and_then(Value::as_bool).unwrap_or(false) {
                let branch = git
                    .get("branch")
                    .and_then(Value::as_str)
                    .unwrap_or("detached");
                let branch = crate::obsidian_semantics::markdown_text(branch);
                let commit = git.get("head").and_then(Value::as_str).unwrap_or("—");
                let commit = if commit == "—" {
                    commit
                } else {
                    &commit[..commit
                        .char_indices()
                        .nth(10)
                        .map(|(i, _)| i)
                        .unwrap_or(commit.len())]
                };
                let commit = crate::obsidian_semantics::markdown_text(commit);
                let worktree = crate::project_views::git_worktree_label(Some(git));
                return format!("`{branch}` @ `{commit}`, {worktree}");
            }
        }
        if event.event_type.starts_with("project_environment_") {
            return "bounded environment provenance".to_owned();
        }
        return "project metadata observed".to_owned();
    }
    if event.event_type.starts_with("runtime_") {
        return state
            .get("version")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| "runtime metadata observed".to_owned());
    }
    String::new()
}

fn dedupe_display_events(events: Vec<&HistoryEvent>) -> Vec<&HistoryEvent> {
    let mut result = Vec::new();
    let mut seen = HashSet::<DisplayEventKey>::new();
    for event in events {
        if !event.event_type.starts_with("runtime_") {
            result.push(event);
            continue;
        }
        let Some(state) = event.after_state.as_ref() else {
            result.push(event);
            continue;
        };
        let name = raw_runtime_name(state);
        if name.is_empty() {
            result.push(event);
            continue;
        }
        let key = DisplayEventKey {
            event_type: event.event_type.clone(),
            occurred_at: event.occurred_at.clone(),
            identity: if state.get("manager").is_some_and(|value| !value.is_null()) {
                DisplayRuntimeIdentity::Normalized(runtime_identity_key(state))
            } else {
                DisplayRuntimeIdentity::Legacy {
                    name,
                    real_path: state
                        .get("real_path")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                }
            },
            version: state
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        };
        if seen.insert(key) {
            result.push(event);
        }
    }
    result
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum DisplayRuntimeIdentity {
    Normalized(RuntimeIdentityKey),
    Legacy { name: String, real_path: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct DisplayEventKey {
    event_type: String,
    occurred_at: String,
    identity: DisplayRuntimeIdentity,
    version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum RuntimeLinkKey {
    Normalized(RuntimeIdentityKey),
    Legacy { name: String, real_path: String },
}

fn runtime_link_key(runtime: &Value) -> RuntimeLinkKey {
    if runtime.get("manager").is_some_and(|value| !value.is_null()) {
        RuntimeLinkKey::Normalized(runtime_identity_key(runtime))
    } else {
        legacy_runtime_link_key(runtime)
    }
}

fn legacy_runtime_link_key(runtime: &Value) -> RuntimeLinkKey {
    RuntimeLinkKey::Legacy {
        name: raw_runtime_name(runtime),
        real_path: runtime
            .get("real_path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    }
}

fn duplicate_runtime_names(runtimes: &[Value]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for runtime in runtimes {
        *counts.entry(runtime_name(runtime)).or_insert(0) += 1;
    }
    counts
}

fn runtime_name(runtime: &Value) -> String {
    let name = raw_runtime_name(runtime);
    if name.is_empty() {
        "runtime".to_owned()
    } else {
        name
    }
}

fn raw_runtime_name(runtime: &Value) -> String {
    runtime
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| runtime.get("kind").and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned()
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
        .map(|item| {
            item.as_str()
                .map(crate::obsidian_semantics::markdown_text)
                .unwrap_or_else(|| item.to_string())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn wikilink(target: &str, label: Option<&str>, table: bool) -> String {
    crate::obsidian_semantics::safe_wikilink(target, label, table)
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn event(
        id: i64,
        event_type: &str,
        subject: &str,
        observation_type: &str,
        state: Option<Value>,
    ) -> HistoryEvent {
        HistoryEvent {
            id,
            occurred_at: format!("2026-09-20T20:{id:02}:00-04:00"),
            recorded_at: format!("2026-09-20T20:{id:02}:00-04:00"),
            event_type: event_type.to_owned(),
            category: if event_type.starts_with("project") {
                "project"
            } else {
                "software"
            }
            .to_owned(),
            subject: subject.to_owned(),
            source: "statememory-scan".to_owned(),
            observation_type: observation_type.to_owned(),
            confidence: "direct".to_owned(),
            before_state: None,
            after_state: state,
            details: None,
            attribution: crate::attribution::Attribution::default(),
        }
    }

    #[test]
    fn renders_today_and_dated_daily_views_with_links_and_history_counts() {
        let root = tempdir().unwrap();
        let project = json!({
            "name": "demo",
            "types": ["rust"],
            "git": {
                "is_repo": true,
                "branch": "main",
                "head": "1234567890abcdef",
                "dirty": false
            }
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
        let events = vec![
            event(
                1,
                "project_discovered",
                "demo",
                "observed",
                Some(project.clone()),
            ),
            event(
                2,
                "runtime_discovered",
                "python3 [system] @ /usr/bin/python3.13",
                "observed",
                Some(runtime.clone()),
            ),
            event(3, "software_installed", "curl", "reconstructed", None),
        ];
        let summary = HistorySummary {
            total: 3,
            first_occurred_at: Some(events[0].occurred_at.clone()),
            last_occurred_at: Some(events[2].occurred_at.clone()),
            observation_types: BTreeMap::from([
                ("observed".to_owned(), 2),
                ("reconstructed".to_owned(), 1),
            ]),
            categories: BTreeMap::new(),
            event_types: BTreeMap::from([("software_installed".to_owned(), 1)]),
        };

        let paths = render_daily_views(
            root.path(),
            "2026-09-20T20:30:00-04:00",
            &[project],
            &[runtime],
            &events,
            &summary,
        )
        .unwrap();

        assert_eq!(paths.len(), 2);
        let today = fs::read_to_string(root.path().join("Daily/Today.md")).unwrap();
        let dated = fs::read_to_string(root.path().join("Daily/2026-09-20.md")).unwrap();
        assert_eq!(today, dated);
        assert!(today.contains("# 🗓 Sunday, September 20, 2026"));
        assert!(today.contains("Live changes observed: **2**"));
        assert!(today.contains("[[Generated/Projects/Details/demo|demo details]]"));
        assert!(today.contains("Generated/Systems/Runtimes/python3"));
        assert!(today.contains("Installed **1**"));
        assert!(today.contains("View all 1 projects in Projects Dashboard"));
    }

    #[test]
    fn daily_view_filters_out_clean_inactive_projects_and_links_to_dashboard() {
        let root = tempdir().unwrap();
        let dormant_project = json!({
            "name": "dormant",
            "types": ["rust"],
            "git": {
                "is_repo": true,
                "branch": "main",
                "head": "abcdef1234567890",
                "dirty": false
            }
        });
        let dirty_project = json!({
            "name": "dirty-repo",
            "types": ["python"],
            "git": {
                "is_repo": true,
                "branch": "feature",
                "head": "1234567890abcdef",
                "dirty": true
            }
        });
        let summary = HistorySummary {
            total: 0,
            first_occurred_at: None,
            last_occurred_at: None,
            observation_types: BTreeMap::new(),
            categories: BTreeMap::new(),
            event_types: BTreeMap::new(),
        };

        render_daily_views(
            root.path(),
            "2026-09-20T20:30:00-04:00",
            &[dormant_project, dirty_project],
            &[],
            &[],
            &summary,
        )
        .unwrap();

        let today = fs::read_to_string(root.path().join("Daily/Today.md")).unwrap();
        assert!(today.contains("dirty-repo"));
        assert!(!today.contains("Generated/Projects/Details/dormant"));
        assert!(today.contains(
            "> [[Generated/Projects/Dashboard|View all 2 projects in Projects Dashboard →]]"
        ));
    }

    #[test]
    fn daily_view_shows_no_projects_modified_when_all_dormant() {
        let root = tempdir().unwrap();
        let dormant_project = json!({
            "name": "dormant",
            "types": ["rust"],
            "git": {
                "is_repo": true,
                "branch": "main",
                "head": "abcdef1234567890",
                "dirty": false
            }
        });
        let summary = HistorySummary {
            total: 0,
            first_occurred_at: None,
            last_occurred_at: None,
            observation_types: BTreeMap::new(),
            categories: BTreeMap::new(),
            event_types: BTreeMap::new(),
        };

        render_daily_views(
            root.path(),
            "2026-09-20T20:30:00-04:00",
            &[dormant_project],
            &[],
            &[],
            &summary,
        )
        .unwrap();

        let today = fs::read_to_string(root.path().join("Daily/Today.md")).unwrap();
        assert!(today.contains("- No projects were modified today. See all 1 projects in [[Generated/Projects/Dashboard|Projects Dashboard]]."));
        assert!(!today.contains("Generated/Projects/Details/dormant"));
    }

    #[test]
    fn daily_view_bounds_high_volume_active_projects() {
        let root = tempdir().unwrap();
        let projects: Vec<Value> = (0..50)
            .map(|i| {
                json!({
                    "name": format!("proj-{i:03}"),
                    "types": ["rust"],
                    "git": {
                        "is_repo": true,
                        "branch": "main",
                        "head": "abcdef1234567890",
                        "dirty": true
                    }
                })
            })
            .collect();

        let summary = HistorySummary {
            total: 0,
            first_occurred_at: None,
            last_occurred_at: None,
            observation_types: BTreeMap::new(),
            categories: BTreeMap::new(),
            event_types: BTreeMap::new(),
        };

        let metadata = projects
            .iter()
            .map(|p| {
                (
                    p["name"].as_str().unwrap().to_owned(),
                    crate::project_metadata::ProjectMetadata {
                        category: "Rust".into(),
                        status: "active".into(),
                    },
                )
            })
            .collect();
        crate::project_views::render_project_metadata_views(
            root.path(),
            "2026-09-20T20:30:00-04:00",
            &projects,
            &metadata,
            &[],
            &[],
            &[],
        )
        .unwrap();
        render_daily_views(
            root.path(),
            "2026-09-20T20:30:00-04:00",
            &projects,
            &[],
            &[],
            &summary,
        )
        .unwrap();

        let today = fs::read_to_string(root.path().join("Daily/Today.md")).unwrap();
        // Should contain top 10
        assert!(today.contains("proj-000"));
        assert!(today.contains("proj-009"));
        // Should NOT contain project 20 (bounded to 10)
        assert!(!today.contains("proj-020"));
        // Should contain rollup message
        assert!(today.contains("and **40** more active projects across categories:"));
        assert!(today.contains("Generated/Projects/Categories/Rust"));
    }
}
