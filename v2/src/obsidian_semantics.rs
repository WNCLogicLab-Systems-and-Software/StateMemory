use crate::bear_views::build_bear_presentation;
use crate::collectors::context::{
    CONTEXT_COLLECTOR_ID, CONTEXT_STATE_SUBJECT, CONTEXT_STATE_TYPE,
};
use crate::collectors::toolchain::{TOOLCHAIN_COLLECTOR_ID, TOOLCHAIN_STATE_TYPES};
use crate::project_metadata::{metadata_for_project, ProjectMetadata};
use crate::runtime_identity::runtime_detail_filename;
use crate::storage::StorageError;
use crate::v2_storage::{get_v2_state, list_v2_coverage, list_v2_states};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

const OBSIDIAN_SCHEMA: &str = "statememory.obsidian.v1";
const SCHEMA_MARKER: &str = "sm_schema: \"statememory.obsidian.v1\"";
const GENERATED_MARKER: &str = "sm_generated: true";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SemanticType {
    Project,
    ProjectDashboard,
    ProjectCategory,
    Runtime,
    Workstation,
    Provenance,
    SetupHistory,
    Daily,
    AiOsEvidence,
    BearDashboard,
    BearRuntime,
    BearAuthority,
    BearPerformance,
    BearProvenance,
    BearConfiguration,
}

impl SemanticType {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::ProjectDashboard => "project-dashboard",
            Self::ProjectCategory => "project-category",
            Self::Runtime => "runtime",
            Self::Workstation => "workstation",
            Self::Provenance => "provenance",
            Self::SetupHistory => "setup-history",
            Self::Daily => "daily",
            Self::AiOsEvidence => "ai-os-evidence",
            Self::BearDashboard => "bear-dashboard",
            Self::BearRuntime => "bear-runtime",
            Self::BearAuthority => "bear-authority",
            Self::BearPerformance => "bear-performance",
            Self::BearProvenance => "bear-provenance",
            Self::BearConfiguration => "bear-configuration",
        }
    }
}

#[derive(Debug, Default)]
struct Frontmatter<'a> {
    semantic_type: Option<SemanticType>,
    observed_at: &'a str,
    date: Option<&'a str>,
    project: Option<&'a str>,
    category: Option<&'a str>,
    status: Option<&'a str>,
    project_types: Option<Vec<&'a str>>,
    runtime: Option<&'a str>,
    runtime_kind: Option<&'a str>,
    manager: Option<&'a str>,
    scope: Option<&'a str>,
    active_on_path: Option<bool>,
    domain: Option<&'a str>,
    context_coverage: Option<&'a str>,
    toolchain_coverage: Option<&'a str>,
}

pub fn render_obsidian_semantic_views(
    generated_root: &Path,
    observed_at: &str,
    projects: &[Value],
    runtimes: &[Value],
    project_metadata: Option<&BTreeMap<String, ProjectMetadata>>,
) -> std::io::Result<Vec<PathBuf>> {
    let empty_metadata = BTreeMap::new();
    let metadata = project_metadata.unwrap_or(&empty_metadata);
    let mut generated = Vec::new();

    annotate(
        &generated_root.join("Projects").join("Dashboard.md"),
        Frontmatter {
            semantic_type: Some(SemanticType::ProjectDashboard),
            observed_at,
            ..Frontmatter::default()
        },
        &mut generated,
    )?;

    for project in projects {
        let Some(name) = project.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let display = metadata_for_project(name, metadata);
        let project_types = project
            .get("types")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(Value::as_str).collect::<Vec<_>>());

        annotate(
            &generated_root
                .join("Projects")
                .join("Details")
                .join(format!("{name}.md")),
            Frontmatter {
                semantic_type: Some(SemanticType::Project),
                observed_at,
                project: Some(name),
                category: Some(&display.category),
                status: Some(&display.status),
                project_types,
                ..Frontmatter::default()
            },
            &mut generated,
        )?;
    }

    let mut categories = BTreeMap::<String, String>::new();
    for project in projects {
        let Some(name) = project.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let display = metadata_for_project(name, metadata);
        categories
            .entry(category_filename(&display.category))
            .or_insert(display.category);
    }
    for (filename, category) in &categories {
        annotate(
            &generated_root
                .join("Projects")
                .join("Categories")
                .join(format!("{filename}.md")),
            Frontmatter {
                semantic_type: Some(SemanticType::ProjectCategory),
                observed_at,
                category: Some(category.as_str()),
                ..Frontmatter::default()
            },
            &mut generated,
        )?;
    }

    annotate(
        &generated_root
            .join("Systems")
            .join("Kubuntu Workstation.md"),
        Frontmatter {
            semantic_type: Some(SemanticType::Workstation),
            observed_at,
            ..Frontmatter::default()
        },
        &mut generated,
    )?;
    annotate(
        &generated_root.join("Systems").join("System Provenance.md"),
        Frontmatter {
            semantic_type: Some(SemanticType::Provenance),
            observed_at,
            ..Frontmatter::default()
        },
        &mut generated,
    )?;
    annotate(
        &generated_root.join("Systems").join("Setup History.md"),
        Frontmatter {
            semantic_type: Some(SemanticType::SetupHistory),
            observed_at,
            ..Frontmatter::default()
        },
        &mut generated,
    )?;

    let mut duplicate_names = HashMap::<String, usize>::new();
    for runtime in runtimes {
        *duplicate_names.entry(runtime_name(runtime)).or_default() += 1;
    }
    for runtime in runtimes {
        let name = runtime_name(runtime);
        let filename =
            runtime_detail_filename(runtime, duplicate_names.get(&name).copied().unwrap_or(1));
        annotate(
            &generated_root
                .join("Systems")
                .join("Runtimes")
                .join(format!("{filename}.md")),
            Frontmatter {
                semantic_type: Some(SemanticType::Runtime),
                observed_at,
                project: string_field(runtime, "project"),
                runtime: Some(name.as_str()),
                runtime_kind: string_field(runtime, "kind"),
                manager: string_field(runtime, "manager"),
                scope: string_field(runtime, "scope"),
                active_on_path: runtime.get("active_on_path").and_then(Value::as_bool),
                ..Frontmatter::default()
            },
            &mut generated,
        )?;
    }

    let day_key = observed_at.get(..10).unwrap_or(observed_at);
    for path in [
        generated_root.join("Daily").join("Today.md"),
        generated_root.join("Daily").join(format!("{day_key}.md")),
    ] {
        annotate(
            &path,
            Frontmatter {
                semantic_type: Some(SemanticType::Daily),
                observed_at,
                date: Some(day_key),
                ..Frontmatter::default()
            },
            &mut generated,
        )?;
    }

    let base_path = generated_root.join("Views").join("StateMemory.base");
    atomic_write(&base_path, state_memory_base())?;
    generated.push(base_path);

    Ok(generated)
}

fn annotate(
    path: &Path,
    frontmatter: Frontmatter<'_>,
    generated: &mut Vec<PathBuf>,
) -> std::io::Result<()> {
    if !path.is_file() {
        return Ok(());
    }

    let content = fs::read_to_string(path)?;
    let Some(body) = without_owned_frontmatter(&content) else {
        return Ok(());
    };
    let rendered = render_frontmatter(&frontmatter);
    atomic_write(path, &(rendered + body))?;
    generated.push(path.to_path_buf());
    Ok(())
}

fn render_frontmatter(input: &Frontmatter<'_>) -> String {
    let semantic_type = input
        .semantic_type
        .expect("semantic type is required for StateMemory frontmatter");

    let mut lines = vec![
        "---".to_owned(),
        format!("sm_schema: {}", yaml_string(OBSIDIAN_SCHEMA)),
        "sm_source: \"statememory\"".to_owned(),
        "sm_generated: true".to_owned(),
        format!("sm_type: {}", yaml_string(semantic_type.as_str())),
        format!("sm_observed_at: {}", yaml_string(input.observed_at)),
    ];

    push_optional(&mut lines, "sm_date", input.date);
    push_optional(&mut lines, "sm_project", input.project);
    push_optional(&mut lines, "sm_category", input.category);
    push_optional(&mut lines, "sm_status", input.status);

    if let Some(project_types) = &input.project_types {
        lines.push(format!(
            "sm_project_types: {}",
            serde_json::to_string(project_types)
                .expect("serializing string project types cannot fail")
        ));
    }

    push_optional(&mut lines, "sm_runtime", input.runtime);
    push_optional(&mut lines, "sm_runtime_kind", input.runtime_kind);
    push_optional(&mut lines, "sm_manager", input.manager);
    push_optional(&mut lines, "sm_scope", input.scope);
    if let Some(active_on_path) = input.active_on_path {
        lines.push(format!(
            "sm_active_on_path: {}",
            if active_on_path { "true" } else { "false" }
        ));
    }
    push_optional(&mut lines, "sm_domain", input.domain);
    push_optional(&mut lines, "sm_context_coverage", input.context_coverage);
    push_optional(&mut lines, "sm_toolchain_coverage", input.toolchain_coverage);

    lines.push("---".to_owned());
    lines.join("\n") + "\n"
}

fn push_optional(lines: &mut Vec<String>, key: &str, value: Option<&str>) {
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        lines.push(format!("{key}: {}", yaml_string(value)));
    }
}

fn yaml_string(value: &str) -> String {
    serde_json::to_string(value).expect("serializing a string cannot fail")
}

fn without_owned_frontmatter(content: &str) -> Option<&str> {
    if !content.starts_with("---\n") {
        return Some(content);
    }

    let closing = content[4..].find("\n---\n").map(|offset| offset + 4)?;
    let header = &content[4..closing];
    if !header.lines().any(|line| line == SCHEMA_MARKER)
        || !header.lines().any(|line| line == GENERATED_MARKER)
    {
        return None;
    }
    Some(&content[closing + 5..])
}

fn runtime_name(runtime: &Value) -> String {
    runtime
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| runtime.get("kind").and_then(Value::as_str))
        .unwrap_or("runtime")
        .to_owned()
}

fn string_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

fn category_filename(category: &str) -> String {
    let replaced = category.replace(['/', '\\'], " - ");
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

fn state_memory_base() -> &'static str {
    r#"filters:
  and:
    - 'sm_schema == "statememory.obsidian.v1"'
    - 'sm_generated == true'
properties:
  sm_type:
    displayName: "Type"
  sm_project:
    displayName: "Project"
  sm_category:
    displayName: "Category"
  sm_status:
    displayName: "Status"
  sm_project_types:
    displayName: "Project types"
  sm_runtime:
    displayName: "Runtime"
  sm_runtime_kind:
    displayName: "Runtime kind"
  sm_manager:
    displayName: "Manager"
  sm_scope:
    displayName: "Scope"
  sm_active_on_path:
    displayName: "On PATH"
  sm_date:
    displayName: "Date"
  sm_domain:
    displayName: "Domain"
  sm_context_coverage:
    displayName: "Context coverage"
  sm_toolchain_coverage:
    displayName: "Toolchain coverage"
  sm_observed_at:
    displayName: "Observed"
views:
  - type: table
    name: "Projects"
    filters:
      or:
        - 'sm_type == "project"'
        - 'sm_type == "project-dashboard"'
        - 'sm_type == "project-category"'
    order:
      - file.name
      - sm_project
      - sm_category
      - sm_status
      - sm_project_types
      - sm_observed_at
  - type: table
    name: "Runtimes"
    filters:
      and:
        - 'sm_type == "runtime"'
    order:
      - file.name
      - sm_runtime
      - sm_runtime_kind
      - sm_manager
      - sm_scope
      - sm_active_on_path
      - sm_project
      - sm_observed_at
  - type: table
    name: "Systems"
    filters:
      or:
        - 'sm_type == "workstation"'
        - 'sm_type == "provenance"'
        - 'sm_type == "setup-history"'
    order:
      - file.name
      - sm_type
      - sm_observed_at
  - type: table
    name: "Daily"
    filters:
      and:
        - 'sm_type == "daily"'
    order:
      - file.name
      - sm_date
      - sm_observed_at
  - type: table
    name: "AI OS"
    filters:
      or:
        - 'sm_type == "ai-os-evidence"'
        - 'sm_domain == "bear"'
    order:
      - file.name
      - sm_type
      - sm_domain
      - sm_context_coverage
      - sm_toolchain_coverage
      - sm_observed_at
"#
}

fn atomic_write(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_file_name(format!(
        "{}.tmp",
        path.file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("statememory")
    ));
    fs::write(&temporary, content)?;
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn deterministic_frontmatter_is_narrow() {
        let rendered = render_frontmatter(&Frontmatter {
            semantic_type: Some(SemanticType::Runtime),
            observed_at: "2026-09-22T21:26:28-04:00",
            project: Some("WorkbenchOS"),
            runtime: Some("python3"),
            runtime_kind: Some("python"),
            manager: Some("system"),
            scope: Some("system"),
            active_on_path: Some(true),
            ..Frontmatter::default()
        });

        assert_eq!(
            rendered,
            "---\n\
sm_schema: \"statememory.obsidian.v1\"\n\
sm_source: \"statememory\"\n\
sm_generated: true\n\
sm_type: \"runtime\"\n\
sm_observed_at: \"2026-09-22T21:26:28-04:00\"\n\
sm_project: \"WorkbenchOS\"\n\
sm_runtime: \"python3\"\n\
sm_runtime_kind: \"python\"\n\
sm_manager: \"system\"\n\
sm_scope: \"system\"\n\
sm_active_on_path: true\n\
---\n"
        );
    }

    #[test]
    fn semantic_pass_is_idempotent_and_preserves_bodies() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let project = generated.join("Projects/Details/WorkbenchOS.md");
        let dashboard = generated.join("Projects/Dashboard.md");
        let workstation = generated.join("Systems/Kubuntu Workstation.md");
        let provenance = generated.join("Systems/System Provenance.md");
        let setup = generated.join("Systems/Setup History.md");
        let runtime = generated.join("Systems/Runtimes/python3.md");
        let today = generated.join("Daily/Today.md");
        let dated = generated.join("Daily/2026-09-22.md");

        write(&project, "# WorkbenchOS\n\nExisting [[link]] stays.\n");
        write(&dashboard, "# Projects\n");
        write(&workstation, "# Workstation\n");
        write(&provenance, "# Provenance\n");
        write(&setup, "# Setup\n");
        write(&runtime, "# Python\n");
        write(&today, "# Today\n");
        write(&dated, "# Today\n");

        let projects = vec![serde_json::json!({
            "name": "WorkbenchOS",
            "types": ["rust"]
        })];
        let runtimes = vec![serde_json::json!({
            "name": "python3",
            "kind": "python",
            "manager": "system",
            "scope": "system",
            "active_on_path": true
        })];
        let metadata = BTreeMap::from([(
            "WorkbenchOS".to_owned(),
            ProjectMetadata {
                category: "Core / Systems".to_owned(),
                status: "active".to_owned(),
            },
        )]);

        render_obsidian_semantic_views(
            &generated,
            "2026-09-22T21:26:28-04:00",
            &projects,
            &runtimes,
            Some(&metadata),
        )
        .unwrap();
        let first = fs::read_to_string(&project).unwrap();

        render_obsidian_semantic_views(
            &generated,
            "2026-09-22T21:26:28-04:00",
            &projects,
            &runtimes,
            Some(&metadata),
        )
        .unwrap();
        let second = fs::read_to_string(&project).unwrap();

        assert_eq!(first, second);
        assert!(second.contains("sm_type: \"project\""));
        assert!(second.contains("sm_category: \"Core / Systems\""));
        assert!(second.contains("sm_status: \"active\""));
        assert!(second.contains("Existing [[link]] stays."));
        assert!(generated.join("Views/StateMemory.base").is_file());
    }

    #[test]
    fn foreign_frontmatter_is_never_replaced() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let project = generated.join("Projects/Details/demo.md");
        let original = "---\nhuman: true\n---\n# Demo\n";
        write(&project, original);

        let projects = vec![serde_json::json!({"name": "demo", "types": ["rust"]})];
        render_obsidian_semantic_views(
            &generated,
            "2026-09-22T21:26:28-04:00",
            &projects,
            &[],
            None,
        )
        .unwrap();

        assert_eq!(fs::read_to_string(project).unwrap(), original);
    }

    #[test]
    fn pass_never_mutates_human_vault_or_obsidian_config() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let human = root.path().join("Home.md");
        let graph = root.path().join(".obsidian/graph.json");
        write(&human, "human home\n");
        write(&graph, "{\"human\":true}\n");
        write(&generated.join("Projects/Dashboard.md"), "# Projects\n");

        render_obsidian_semantic_views(&generated, "2026-09-22T21:26:28-04:00", &[], &[], None)
            .unwrap();

        assert_eq!(fs::read_to_string(human).unwrap(), "human home\n");
        assert_eq!(fs::read_to_string(graph).unwrap(), "{\"human\":true}\n");
    }

    #[test]
    fn owned_frontmatter_can_be_refreshed_without_duplication() {
        let original = concat!(
            "---\n",
            "sm_schema: \"statememory.obsidian.v1\"\n",
            "sm_generated: true\n",
            "sm_type: \"project\"\n",
            "---\n",
            "# Demo\n"
        );
        assert_eq!(without_owned_frontmatter(original), Some("# Demo\n"));

        let foreign = "---\nsm_generated: true\n---\n# Demo\n";
        assert_eq!(without_owned_frontmatter(foreign), None);
    }
}
