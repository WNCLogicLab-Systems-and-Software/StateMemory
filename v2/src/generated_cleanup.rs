use crate::runtime_identity::runtime_detail_filename;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub fn prune_generated_detail_views(
    generated_root: &Path,
    projects: &[Value],
    runtimes: &[Value],
    prune_projects: bool,
    prune_runtimes: bool,
) -> std::io::Result<Vec<PathBuf>> {
    let root = generated_root;

    let mut duplicate_names = BTreeMap::<String, usize>::new();
    for runtime in runtimes {
        let name = runtime
            .get("name")
            .and_then(Value::as_str)
            .or_else(|| runtime.get("kind").and_then(Value::as_str))
            .unwrap_or("runtime")
            .to_owned();
        *duplicate_names.entry(name).or_insert(0) += 1;
    }

    let expected_projects = projects
        .iter()
        .filter_map(|project| project.get("name").and_then(Value::as_str))
        .map(|name| {
            root.join("Projects")
                .join("Details")
                .join(format!("{name}.md"))
        })
        .collect::<BTreeSet<_>>();

    let expected_runtimes = runtimes
        .iter()
        .map(|runtime| {
            let name = runtime
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| runtime.get("kind").and_then(Value::as_str))
                .unwrap_or("runtime");
            let duplicate_count = duplicate_names.get(name).copied().unwrap_or(1);
            root.join("Systems").join("Runtimes").join(format!(
                "{}.md",
                runtime_detail_filename(runtime, duplicate_count)
            ))
        })
        .collect::<BTreeSet<_>>();

    let mut removed = Vec::new();
    if prune_projects {
        removed.extend(prune_markdown(
            &root.join("Projects").join("Details"),
            &expected_projects,
        )?);
    }
    if prune_runtimes {
        removed.extend(prune_markdown(
            &root.join("Systems").join("Runtimes"),
            &expected_runtimes,
        )?);
    }
    Ok(removed)
}

pub fn prune_disabled_profile_views(
    generated_root: &Path,
    enabled_profiles: &[crate::profile::Profile],
) -> std::io::Result<Vec<PathBuf>> {
    let mut removed = Vec::new();

    if !enabled_profiles.contains(&crate::profile::Profile::Developer) {
        let dev_paths = [
            generated_root.join("Projects").join("Dashboard.md"),
        ];
        for path in dev_paths {
            if path.is_file() {
                fs::remove_file(&path)?;
                removed.push(path);
            }
        }
        for dir in [
            generated_root.join("Projects").join("Categories"),
            generated_root.join("Projects").join("Details"),
            generated_root.join("Systems").join("Runtimes"),
        ] {
            if dir.is_dir() {
                for entry in fs::read_dir(&dir)? {
                    let entry = entry?;
                    let path = entry.path();
                    if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("md") {
                        fs::remove_file(&path)?;
                        removed.push(path);
                    }
                }
            }
        }
    }

    if !enabled_profiles.contains(&crate::profile::Profile::Ai) {
        let ai_path = generated_root.join("Systems").join("AI OS Evidence.md");
        if ai_path.is_file() {
            fs::remove_file(&ai_path)?;
            removed.push(ai_path);
        }
    }

    if !enabled_profiles.contains(&crate::profile::Profile::Gaming) {
        let gaming_path = generated_root.join("Systems").join("Gaming Context.md");
        if gaming_path.is_file() {
            fs::remove_file(&gaming_path)?;
            removed.push(gaming_path);
        }
    }

    removed.sort();
    Ok(removed)
}

fn prune_markdown(
    directory: &Path,
    expected_paths: &BTreeSet<PathBuf>,
) -> std::io::Result<Vec<PathBuf>> {
    if !directory.exists() {
        return Ok(Vec::new());
    }

    let expected = expected_paths
        .iter()
        .map(|path| canonical_or_original(path))
        .collect::<BTreeSet<_>>();

    let mut removed = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("md") {
            continue;
        }
        if expected.contains(&canonical_or_original(&path)) {
            continue;
        }
        fs::remove_file(&path)?;
        removed.push(path);
    }
    removed.sort();
    Ok(removed)
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn project(name: &str) -> Value {
        json!({
            "name": name,
            "path": format!("/home/test/Projects/{name}"),
            "types": ["python"],
            "git": {
                "is_repo": false,
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": false
            }
        })
    }

    fn runtime(project: Option<&str>) -> Value {
        match project {
            None => json!({
                "kind": "python",
                "name": "python3",
                "version": "Python 3.14.4",
                "manager": "system",
                "scope": "system",
                "source": "path",
                "install_root": "/usr",
                "executable_path": "/usr/bin/python3",
                "real_path": "/usr/bin/python3.14",
                "project": null,
                "active_on_path": true,
                "provenance_hint": "system-path"
            }),
            Some(project) => json!({
                "kind": "python",
                "name": "python3",
                "version": "Python 3.14.4",
                "manager": "venv",
                "scope": "project",
                "source": "project-venv",
                "install_root": format!("/home/test/Projects/{project}/.venv"),
                "executable_path": format!("/home/test/Projects/{project}/.venv/bin/python"),
                "real_path": "/usr/bin/python3.14",
                "project": project,
                "active_on_path": false,
                "provenance_hint": "project-venv"
            }),
        }
    }

    #[test]
    fn stale_project_and_runtime_detail_notes_are_pruned() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let project_dir = generated.join("Projects/Details");
        let runtime_dir = generated.join("Systems/Runtimes");
        fs::create_dir_all(&project_dir).unwrap();
        fs::create_dir_all(&runtime_dir).unwrap();

        let old_project = project_dir.join("old-project.md");
        let old_runtime = runtime_dir.join("python3.md");
        fs::write(&old_project, "old").unwrap();
        fs::write(&old_runtime, "old").unwrap();

        let projects = vec![project("new-project")];
        let runtimes = vec![runtime(None), runtime(Some("new-project"))];

        let removed =
            prune_generated_detail_views(&generated, &projects, &runtimes, true, true).unwrap();

        assert_eq!(
            removed
                .iter()
                .filter_map(|path| path.file_name().and_then(|value| value.to_str()))
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(["old-project.md", "python3.md"])
        );
        assert!(!old_project.exists());
        assert!(!old_runtime.exists());
    }

    #[test]
    fn incomplete_coverage_can_preserve_prior_detail_notes() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let project_note = generated.join("Projects/Details/known-project.md");
        let runtime_note = generated.join("Systems/Runtimes/python3.md");
        fs::create_dir_all(project_note.parent().unwrap()).unwrap();
        fs::create_dir_all(runtime_note.parent().unwrap()).unwrap();
        fs::write(&project_note, "project").unwrap();
        fs::write(&runtime_note, "runtime").unwrap();

        let removed = prune_generated_detail_views(&generated, &[], &[], false, false).unwrap();

        assert!(removed.is_empty());
        assert!(project_note.exists());
        assert!(runtime_note.exists());
    }

    #[test]
    fn cleanup_ignores_non_markdown_files() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let detail_dir = generated.join("Projects/Details");
        fs::create_dir_all(&detail_dir).unwrap();
        let note = detail_dir.join("stale.md");
        let other = detail_dir.join("keep.txt");
        fs::write(&note, "stale").unwrap();
        fs::write(&other, "keep").unwrap();

        prune_generated_detail_views(&generated, &[], &[], true, false).unwrap();

        assert!(!note.exists());
        assert!(other.exists());
    }
}
