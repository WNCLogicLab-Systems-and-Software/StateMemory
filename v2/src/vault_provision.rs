use crate::generated_manifest::{
    ensure_confined_vault_directory, validate_generated_root, write_new_confined_vault_file,
    GeneratedSession, WriteOutcome,
};
use crate::profile::{Profile, ALL_PROFILES};
use serde::{Deserialize, Serialize};
use serde_json::json;
#[cfg(test)]
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultProvisionResult {
    pub status: String,
    pub vault_root: String,
    pub generated_root: String,
    pub created_files: Vec<String>,
}

pub fn app_json_content() -> String {
    json!({
        "showFrontmatter": true,
        "showInlineTitle": true,
        "livePreview": true,
        "useTab": true,
        "tabSize": 2,
        "promptDelete": false,
        "newFileFolderPath": "Notes",
        "attachmentFolderPath": "Attachments"
    })
    .to_string()
}

pub fn graph_json_content() -> String {
    json!({
        "collapse-filter": false,
        "search": "",
        "threshold": -3,
        "localJumps": 1,
        "localBacklinks": true,
        "localForelinks": true,
        "localInterlinks": false,
        "showTags": true,
        "showAttachments": false,
        "hideUnresolved": false,
        "colorGroups": [
            {
                "query": "path:Generated/Systems/\"Kubuntu Workstation\" OR path:Generated/Systems/\"System Provenance\"",
                "color": {
                    "a": 1,
                    "rgb": 10309341
                }
            },
            {
                "query": "path:Generated/Systems/Runtimes",
                "color": {
                    "a": 1,
                    "rgb": 3835647
                }
            },
            {
                "query": "path:Generated/Projects",
                "color": {
                    "a": 1,
                    "rgb": 3715072
                }
            },
            {
                "query": "path:Generated/Systems/\"AI OS Evidence\"",
                "color": {
                    "a": 1,
                    "rgb": 16711790
                }
            },
            {
                "query": "path:Generated/Systems/\"Gaming Context\"",
                "color": {
                    "a": 1,
                    "rgb": 16760331
                }
            },
            {
                "query": "path:Generated/Daily",
                "color": {
                    "a": 1,
                    "rgb": 16471559
                }
            }
        ],
        "nodeSizeMultiplier": 1.2,
        "lineSizeMultiplier": 1.0,
        "textFadeMultiplier": 0,
        "linkDistance": 250,
        "linkStrength": 1,
        "nodeStrength": -200,
        "centerStrength": 0.51875
    })
    .to_string()
}

pub fn projects_base_content() -> &'static str {
    r#"filters:
  and:
    - 'sm_schema == "statememory.obsidian.v1"'
    - 'sm_generated == true'
    - 'sm_type == "project"'
properties:
  sm_project:
    displayName: "Project"
  sm_category:
    displayName: "Category"
  sm_status:
    displayName: "Status"
  sm_project_types:
    displayName: "Project Types"
  sm_last_verified:
    displayName: "Last Verified"
views:
  - type: table
    name: "All Projects"
    order:
      - file.name
      - sm_project
      - sm_category
      - sm_status
      - sm_project_types
"#
}

pub fn runtimes_base_content() -> &'static str {
    r#"filters:
  and:
    - 'sm_schema == "statememory.obsidian.v1"'
    - 'sm_generated == true'
    - 'sm_type == "runtime"'
properties:
  sm_runtime:
    displayName: "Runtime"
  sm_runtime_kind:
    displayName: "Kind"
  sm_manager:
    displayName: "Manager"
  sm_scope:
    displayName: "Scope"
  sm_active_on_path:
    displayName: "On PATH"
  sm_project:
    displayName: "Project"
views:
  - type: table
    name: "All Runtimes"
    order:
      - file.name
      - sm_runtime
      - sm_runtime_kind
      - sm_manager
      - sm_scope
      - sm_active_on_path
"#
}

pub fn statememory_base_content() -> &'static str {
    r#"filters:
  and:
    - 'sm_schema == "statememory.obsidian.v1"'
    - 'sm_generated == true'
properties:
  sm_id:
    displayName: "ID"
  sm_version:
    displayName: "Version"
  sm_last_verified:
    displayName: "Last verified"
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

pub fn statememory_base_content_with_profiles(profiles: Option<&[Profile]>) -> String {
    let dev_enabled = profiles
        .map(|p| p.contains(&Profile::Developer))
        .unwrap_or(true);
    let core_enabled = profiles.map(|p| p.contains(&Profile::Core)).unwrap_or(true);
    let ai_enabled = profiles.map(|p| p.contains(&Profile::Ai)).unwrap_or(true);

    let mut out = String::from(
        r#"filters:
  and:
    - 'sm_schema == "statememory.obsidian.v1"'
    - 'sm_generated == true'
properties:
  sm_id:
    displayName: "ID"
  sm_version:
    displayName: "Version"
  sm_last_verified:
    displayName: "Last verified"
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
"#,
    );

    if dev_enabled {
        out.push_str(
            r#"  - type: table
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
"#,
        );
    }

    if core_enabled {
        out.push_str(
            r#"  - type: table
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
"#,
        );
    }

    if ai_enabled {
        out.push_str(
            r#"  - type: table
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
"#,
        );
    }

    if !dev_enabled && !core_enabled && !ai_enabled {
        out.push_str("  []\n");
    }

    out
}

pub fn provision_vault(
    vault_root: &Path,
    profiles: Option<&[Profile]>,
    no_obsidian: bool,
) -> std::io::Result<VaultProvisionResult> {
    if let Err(err) = crate::config::assert_dev_isolation(vault_root) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("isolation protection: {err}"),
        ));
    }

    validate_generated_root(vault_root, true).map_err(std::io::Error::from)?;

    let active_profiles = profiles.unwrap_or(ALL_PROFILES);
    let mut created_files = Vec::new();

    // User content directories outside Generated
    let _ = ensure_confined_vault_directory(vault_root, Path::new("Notes"))
        .map_err(std::io::Error::from)?;
    let _ = ensure_confined_vault_directory(vault_root, Path::new("Attachments"))
        .map_err(std::io::Error::from)?;

    if !no_obsidian {
        // 1. .obsidian configuration directory
        let obsidian_dir = ensure_confined_vault_directory(vault_root, Path::new(".obsidian"))
            .map_err(std::io::Error::from)?;

        let app_json_rel = Path::new(".obsidian/app.json");
        if write_new_confined_vault_file(vault_root, app_json_rel, app_json_content().as_bytes())
            .map_err(std::io::Error::from)?
        {
            created_files.push(obsidian_dir.join("app.json").to_string_lossy().into_owned());
        }

        let graph_json_rel = Path::new(".obsidian/graph.json");
        if write_new_confined_vault_file(
            vault_root,
            graph_json_rel,
            graph_json_content().as_bytes(),
        )
        .map_err(std::io::Error::from)?
        {
            created_files.push(
                obsidian_dir
                    .join("graph.json")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }

    // 2. Generated root and subdirectories
    let generated_root = if vault_root.ends_with("Generated") {
        vault_root.to_path_buf()
    } else {
        vault_root.join("Generated")
    };

    validate_generated_root(&generated_root, true).map_err(std::io::Error::from)?;
    for sub in ["Views", "Systems", "Projects", "Daily"] {
        let _ = ensure_confined_vault_directory(&generated_root, Path::new(sub))
            .map_err(std::io::Error::from)?;
    }

    // 3. Native Obsidian Bases, Orientation, Gaming Context, and Canvas via authoritative session
    let mut session = GeneratedSession::open(&generated_root).map_err(std::io::Error::from)?;
    let now = crate::generated_manifest::utc_now();

    let mut stage_initial =
        |rel: &str, content: &[u8], identity: &str, profile: &str| -> std::io::Result<()> {
            let outcome = session
                .stage_create_only(Path::new(rel), content, identity, profile, &now)
                .map_err(std::io::Error::from)?;
            if outcome == WriteOutcome::Written {
                created_files.push(generated_root.join(rel).to_string_lossy().into_owned());
            }
            Ok(())
        };

    stage_initial(
        "Views/StateMemory.base",
        statememory_base_content_with_profiles(Some(active_profiles)).as_bytes(),
        "base:statememory",
        "core",
    )?;
    if active_profiles.contains(&Profile::Developer) {
        stage_initial(
            "Views/Projects.base",
            projects_base_content().as_bytes(),
            "base:projects",
            "developer",
        )?;
        stage_initial(
            "Views/Runtimes.base",
            runtimes_base_content().as_bytes(),
            "base:runtimes",
            "developer",
        )?;
    }
    let start_here_content = orientation_content(
        &now,
        active_profiles,
        &std::collections::BTreeSet::from([
            "Computer Map.canvas".to_owned(),
            "Views/StateMemory.base".to_owned(),
        ]),
    );
    stage_initial(
        "Start Here.md",
        start_here_content.as_bytes(),
        "orientation:start-here",
        "core",
    )?;

    if active_profiles.contains(&Profile::Gaming) {
        let gaming_content = format!(
            r#"---
sm_schema: "statememory.obsidian.v1"
sm_source: "statememory"
sm_type: "gaming-context"
sm_id: "systems:gaming-context"
sm_version: "2.0.0-preview"
sm_status: "healthy"
sm_generated: true
sm_observed_at: "{now}"
sm_last_verified: "{now}"
---

# 🎮 Gaming Context

Hardware acceleration, Proton compatibility runtimes, and local gaming platform evidence observed on this workstation.

## Observed Platforms & Runtimes
- Steam & Proton compatibility runtimes
- Wine subsystem environments
- Vulkan and OpenGL hardware acceleration layers

## Navigation
- [[Generated/Computer Map.canvas|Computer Map Canvas]]
- [[Generated/Systems/Kubuntu Workstation|Kubuntu Workstation]]
"#
        );
        stage_initial(
            "Systems/Gaming Context.md",
            gaming_content.as_bytes(),
            "systems:gaming-context",
            "gaming",
        )?;
    }

    let conflicts = session.commit().map_err(std::io::Error::from)?;
    let conflict_full_paths: std::collections::BTreeSet<String> = conflicts
        .iter()
        .map(|c| c.full_path.to_string_lossy().into_owned())
        .collect();
    created_files.retain(|p| !conflict_full_paths.contains(p));
    let canvas_missing = !generated_root.join("Computer Map.canvas").exists();
    crate::obsidian_semantics::render_navigation_views(&generated_root, &now, active_profiles)?;
    if canvas_missing {
        created_files.push(
            generated_root
                .join("Computer Map.canvas")
                .to_string_lossy()
                .into_owned(),
        );
    }

    Ok(VaultProvisionResult {
        status: "success".to_string(),
        vault_root: vault_root.to_string_lossy().into_owned(),
        generated_root: generated_root.to_string_lossy().into_owned(),
        created_files,
    })
}

/// Shared orientation: only a fixed destination inventory can become navigation.
pub(crate) fn orientation_content(
    stamp: &str,
    profiles: &[Profile],
    available: &std::collections::BTreeSet<String>,
) -> String {
    let mut text=format!("---\nsm_schema: \"statememory.obsidian.v1\"\nsm_source: \"statememory\"\nsm_type: \"orientation\"\nsm_id: \"orientation:start-here\"\nsm_version: \"2.0.0-preview\"\nsm_generated: true\nsm_observed_at: {}\nsm_last_verified: {}\n---\n\n# 🧭 StateMemory Knowledge Orientation\n\nYour computer. Remembered.\n\nObservation-only, local and provider-independent. SQLite is canonical; these are rebuildable views.\n\n## Quick Navigation\n\n",serde_json::to_string(stamp).unwrap(),serde_json::to_string(stamp).unwrap());
    for (path, label, profile) in NAVIGATION_DESTINATIONS {
        if profile.is_some_and(|p| !profiles.contains(&p)) {
            text.push_str(&format!("- {label}: profile disabled.\n"));
        } else if available.contains(*path) {
            text.push_str(&format!("- [[Generated/{path}|{label}]]\n"));
        } else {
            text.push_str(&format!("- {label}: evidence/view not available.\n"));
        }
    }
    text.push_str("\n## Evidence authority\n\nReconstruction is bounded to32project/runtime/environment records per type; larger catalogs may be partial. Missing evidence is not observed absence. Stored clocks are not proof of current verification. Investigative suggestions are not causal conclusions. Human-authored and human-modified files are preserved.\n");
    text
}
pub(crate) const NAVIGATION_DESTINATIONS: &[(&str, &str, Option<Profile>)] = &[
    ("Computer Map.canvas", "Interactive Computer Map", None),
    ("Views/StateMemory.base", "StateMemory Base", None),
    (
        "Systems/Kubuntu Workstation.md",
        "Workstation",
        Some(Profile::Core),
    ),
    (
        "Systems/System Provenance.md",
        "System Provenance",
        Some(Profile::Core),
    ),
    (
        "Systems/Setup History.md",
        "Setup History",
        Some(Profile::Core),
    ),
    ("Systems/Hardware.md", "Hardware", Some(Profile::Core)),
    ("Daily/Today.md", "Today", Some(Profile::Core)),
    (
        "Projects/Dashboard.md",
        "Projects Dashboard",
        Some(Profile::Developer),
    ),
    (
        "Systems/Runtime Relationships.md",
        "Runtime Relationships",
        Some(Profile::Developer),
    ),
    (
        "Views/Projects.base",
        "Projects Base",
        Some(Profile::Developer),
    ),
    (
        "Views/Runtimes.base",
        "Runtimes Base",
        Some(Profile::Developer),
    ),
    (
        "Systems/AI OS Evidence.md",
        "AI OS Evidence",
        Some(Profile::Ai),
    ),
    (
        "Systems/Gaming Context.md",
        "Gaming Context",
        Some(Profile::Gaming),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use tempfile::tempdir;

    #[test]
    fn provision_vault_creates_all_expected_files() {
        let root = tempdir().unwrap();
        let vault_root = root.path().join("TestVault");

        let res = provision_vault(&vault_root, None, false).unwrap();
        assert_eq!(res.status, "success");

        assert!(vault_root.join(".obsidian/app.json").is_file());
        assert!(vault_root.join(".obsidian/graph.json").is_file());
        assert!(vault_root.join("Notes").is_dir());
        assert!(vault_root.join("Attachments").is_dir());
        assert!(vault_root.join("Generated/Start Here.md").is_file());
        assert!(vault_root.join("Generated/Computer Map.canvas").is_file());
        assert!(vault_root
            .join("Generated/Views/StateMemory.base")
            .is_file());
        assert!(vault_root.join("Generated/Views/Projects.base").is_file());
        assert!(vault_root.join("Generated/Views/Runtimes.base").is_file());

        // Verify graph color groups
        let graph_raw = fs::read_to_string(vault_root.join(".obsidian/graph.json")).unwrap();
        let graph_val: Value = serde_json::from_str(&graph_raw).unwrap();
        let groups = graph_val["colorGroups"].as_array().unwrap();
        assert_eq!(groups.len(), 6);

        // Verify app.json
        let app_raw = fs::read_to_string(vault_root.join(".obsidian/app.json")).unwrap();
        let app_val: Value = serde_json::from_str(&app_raw).unwrap();
        assert_eq!(app_val["showFrontmatter"], true);
        assert_eq!(app_val["newFileFolderPath"], "Notes");
        assert_eq!(app_val["attachmentFolderPath"], "Attachments");
    }

    #[test]
    fn provision_vault_no_obsidian_mode() {
        let root = tempdir().unwrap();
        let vault_root = root.path().join("PlainVault");

        let res = provision_vault(&vault_root, None, true).unwrap();
        assert_eq!(res.status, "success");

        // .obsidian directory must NOT exist in plain markdown mode
        assert!(!vault_root.join(".obsidian").exists());
        // Generated markdown and views must still exist
        assert!(vault_root.join("Generated/Start Here.md").is_file());
        assert!(vault_root.join("Generated/Computer Map.canvas").is_file());
        assert!(vault_root
            .join("Generated/Views/StateMemory.base")
            .is_file());
    }

    #[test]
    fn provision_vault_never_overwrites_existing_files() {
        let root = tempdir().unwrap();
        let vault_root = root.path().join("ExistingVault");
        let gen = vault_root.join("Generated");
        fs::create_dir_all(&gen).unwrap();
        let custom_start = gen.join("Start Here.md");
        fs::write(&custom_start, "# Custom User Content").unwrap();

        let res = provision_vault(&vault_root, None, false).unwrap();
        assert_eq!(res.status, "success");
        assert!(!res
            .created_files
            .contains(&custom_start.to_string_lossy().into_owned()));
        assert_eq!(
            fs::read_to_string(&custom_start).unwrap(),
            "# Custom User Content"
        );
    }

    #[test]
    fn provision_vault_is_idempotent() {
        let root = tempdir().unwrap();
        let vault_root = root.path().join("TestVault");

        let res1 = provision_vault(&vault_root, None, false).unwrap();
        assert!(!res1.created_files.is_empty());

        let res2 = provision_vault(&vault_root, None, false).unwrap();
        assert!(res2.created_files.is_empty());
    }

    #[test]
    fn projects_base_uses_valid_obsidian_filter_for_projects_only() {
        let bases = [
            ("Projects.base", projects_base_content().to_owned()),
            ("Runtimes.base", runtimes_base_content().to_owned()),
            ("StateMemory.base", statememory_base_content().to_owned()),
            (
                "StateMemory.base(all)",
                statememory_base_content_with_profiles(None),
            ),
        ];
        for (name, content) in bases {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("- '") {
                    assert!(
                        !trimmed.contains(" or ") && !trimmed.contains(" and "),
                        "{name} contains invalid bare boolean keyword in filter expression: {trimmed}"
                    );
                }
            }
        }
        let projects = projects_base_content();
        assert!(
            projects.contains("- 'sm_type == \"project\"'\n"),
            "Projects.base must filter directly on sm_type == \"project\":\n{projects}"
        );
        assert!(
            !projects.contains("project-dashboard"),
            "Projects.base must list projects only without project-dashboard:\n{projects}"
        );
    }
}
