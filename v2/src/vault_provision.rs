use crate::computer_map::computer_map_canvas_content_with_profiles;
use crate::profile::{Profile, ALL_PROFILES};
use serde::{Deserialize, Serialize};
use serde_json::json;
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
    - 'sm_type == "project" or sm_type == "project-dashboard"'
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

    let active_profiles = profiles.unwrap_or(ALL_PROFILES);
    let mut created_files = Vec::new();

    // User content directories outside Generated
    let notes_dir = vault_root.join("Notes");
    if !notes_dir.exists() {
        fs::create_dir_all(&notes_dir)?;
    }
    let attachments_dir = vault_root.join("Attachments");
    if !attachments_dir.exists() {
        fs::create_dir_all(&attachments_dir)?;
    }

    if !no_obsidian {
        // 1. .obsidian configuration directory
        let obsidian_dir = vault_root.join(".obsidian");
        fs::create_dir_all(&obsidian_dir)?;

        let app_json = obsidian_dir.join("app.json");
        if !app_json.exists() {
            fs::write(&app_json, app_json_content())?;
            created_files.push(app_json.to_string_lossy().into_owned());
        }

        let graph_json = obsidian_dir.join("graph.json");
        if !graph_json.exists() {
            fs::write(&graph_json, graph_json_content())?;
            created_files.push(graph_json.to_string_lossy().into_owned());
        }
    }

    // 2. Generated root and subdirectories
    let generated_root = if vault_root.ends_with("Generated") {
        vault_root.to_path_buf()
    } else {
        vault_root.join("Generated")
    };

    let views_dir = generated_root.join("Views");
    fs::create_dir_all(&views_dir)?;

    let systems_dir = generated_root.join("Systems");
    fs::create_dir_all(&systems_dir)?;

    let projects_dir = generated_root.join("Projects");
    fs::create_dir_all(&projects_dir)?;

    let daily_dir = generated_root.join("Daily");
    fs::create_dir_all(&daily_dir)?;

    // 3. Native Obsidian Bases (.base)
    let mut manifest = crate::generated_manifest::GeneratedManifest::load(&generated_root);
    let now = crate::generated_manifest::utc_now();

    let sm_base = views_dir.join("StateMemory.base");
    if !sm_base.exists() {
        let content = statememory_base_content();
        fs::write(&sm_base, content)?;
        manifest.record_file(
            Path::new("Views/StateMemory.base"),
            content.as_bytes(),
            "base:statememory",
            "core",
            &now,
        );
        created_files.push(sm_base.to_string_lossy().into_owned());
    }

    let proj_base = views_dir.join("Projects.base");
    if !proj_base.exists() {
        let content = projects_base_content();
        fs::write(&proj_base, content)?;
        manifest.record_file(
            Path::new("Views/Projects.base"),
            content.as_bytes(),
            "base:projects",
            "developer",
            &now,
        );
        created_files.push(proj_base.to_string_lossy().into_owned());
    }

    let run_base = views_dir.join("Runtimes.base");
    if !run_base.exists() {
        let content = runtimes_base_content();
        fs::write(&run_base, content)?;
        manifest.record_file(
            Path::new("Views/Runtimes.base"),
            content.as_bytes(),
            "base:runtimes",
            "developer",
            &now,
        );
        created_files.push(run_base.to_string_lossy().into_owned());
    }

    // 4. Start Here.md
    let start_here = generated_root.join("Start Here.md");
    if !start_here.exists() {
        let content = format!(
            r#"---
sm_schema: "statememory.obsidian.v1"
sm_source: "statememory"
sm_type: "orientation"
sm_id: "orientation:start-here"
sm_version: "2.0.0-preview"
sm_status: "healthy"
sm_generated: true
sm_observed_at: "{now}"
sm_last_verified: "{now}"
---

# 🧭 StateMemory Knowledge Base

Welcome to your local-first computer diagnostics, developer intelligence, and visual knowledge system.

## 🗺 Interactive Visual Map
- Open [[Generated/Computer Map.canvas|Computer Map Canvas]] for the 2D visual layout of your entire workstation.

## 📊 Core Projections
- [[Generated/Systems/Kubuntu Workstation|Kubuntu Workstation]]: Hardware, OS, CPU, memory, and displays.
- [[Generated/Systems/System Provenance|System Provenance]]: Native package changes, upgrades, and system logs.
- [[Generated/Projects/Dashboard|Project Dashboard]]: Tracked projects, Git repositories, and workspace health.
- [[Generated/Daily/Today|Today's Daily Note]]: Active work and recent event log.

## 📁 Native Tabular Bases
- [[Generated/Views/StateMemory.base|Unified StateMemory Base]]
- [[Generated/Views/Projects.base|Projects Base]]
- [[Generated/Views/Runtimes.base|Runtimes Base]]
"#
        );
        fs::write(&start_here, &content)?;
        manifest.record_file(
            Path::new("Start Here.md"),
            content.as_bytes(),
            "orientation:start-here",
            "core",
            &now,
        );
        created_files.push(start_here.to_string_lossy().into_owned());
    }

    // 5. Systems/Gaming Context.md (when Gaming profile enabled)
    if active_profiles.contains(&Profile::Gaming) {
        let gaming_context = systems_dir.join("Gaming Context.md");
        if !gaming_context.exists() {
            let content = format!(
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
            fs::write(&gaming_context, &content)?;
            manifest.record_file(
                Path::new("Systems/Gaming Context.md"),
                content.as_bytes(),
                "systems:gaming-context",
                "gaming",
                &now,
            );
            created_files.push(gaming_context.to_string_lossy().into_owned());
        }
    }

    // 5. Computer Map.canvas
    let canvas_path = generated_root.join("Computer Map.canvas");
    if !canvas_path.exists() {
        let canvas_content = computer_map_canvas_content_with_profiles(active_profiles);
        fs::write(&canvas_path, &canvas_content)?;
        manifest.record_file(
            Path::new("Computer Map.canvas"),
            canvas_content.as_bytes(),
            "canvas:computer-map",
            "core",
            &now,
        );
        created_files.push(canvas_path.to_string_lossy().into_owned());
    }

    let _ = manifest.save(&generated_root);

    Ok(VaultProvisionResult {
        status: "success".to_string(),
        vault_root: vault_root.to_string_lossy().into_owned(),
        generated_root: generated_root.to_string_lossy().into_owned(),
        created_files,
    })
}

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
}
