use crate::generated_manifest::{
    safe_purge_generated_root_locked, validate_generated_root, GeneratedManifest, GeneratedSession,
};
use crate::runtime_identity::runtime_detail_filename;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub fn is_statememory_owned_file(
    path: &Path,
    generated_root: &Path,
    manifest: Option<&GeneratedManifest>,
) -> bool {
    let Some(m) = manifest else {
        return false;
    };
    let Ok(rel) = path.strip_prefix(generated_root) else {
        return false;
    };
    m.is_file_owned_and_unmodified(generated_root, rel)
}

pub fn safe_purge_generated_directory(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    safe_purge_generated_root_locked(root).map_err(Into::into)
}

pub fn prune_generated_detail_views(
    generated_root: &Path,
    projects: &[Value],
    runtimes: &[Value],
    prune_projects: bool,
    prune_runtimes: bool,
) -> std::io::Result<Vec<PathBuf>> {
    if !prune_projects && !prune_runtimes {
        return Ok(Vec::new());
    }
    if validate_generated_root(generated_root, false)
        .map_err(std::io::Error::from)?
        .is_none()
    {
        return Ok(Vec::new());
    }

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
        .map(|name| PathBuf::from("Projects/Details").join(format!("{name}.md")))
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
            PathBuf::from("Systems/Runtimes").join(format!(
                "{}.md",
                runtime_detail_filename(runtime, duplicate_count)
            ))
        })
        .collect::<BTreeSet<_>>();

    let mut session = GeneratedSession::open(generated_root).map_err(std::io::Error::from)?;
    let mut removed = Vec::new();
    if prune_projects {
        removed.extend(
            session
                .prune_unlisted_markdown(
                    Path::new("Projects/Details"),
                    &expected_projects,
                    Some("project:"),
                )
                .map_err(std::io::Error::from)?,
        );
    }
    if prune_runtimes {
        removed.extend(
            session
                .prune_unlisted_markdown(
                    Path::new("Systems/Runtimes"),
                    &expected_runtimes,
                    Some("runtime:"),
                )
                .map_err(std::io::Error::from)?,
        );
    }
    session.commit().map_err(std::io::Error::from)?;
    removed.sort();
    Ok(removed)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileCleanupReport {
    pub removed: Vec<PathBuf>,
    pub privacy_conflicts: Vec<crate::generated_manifest::OwnershipConflict>,
}

pub fn prune_disabled_profile_views(
    generated_root: &Path,
    enabled_profiles: &[crate::profile::Profile],
) -> std::io::Result<Vec<PathBuf>> {
    prune_disabled_profile_views_with_report(generated_root, enabled_profiles)
        .map(|report| report.removed)
}

pub fn prune_disabled_profile_views_with_report(
    generated_root: &Path,
    enabled_profiles: &[crate::profile::Profile],
) -> std::io::Result<ProfileCleanupReport> {
    if validate_generated_root(generated_root, false)
        .map_err(std::io::Error::from)?
        .is_none()
    {
        return Ok(ProfileCleanupReport::default());
    }

    let mut session = GeneratedSession::open(generated_root).map_err(std::io::Error::from)?;
    let mut removed = Vec::new();

    if !enabled_profiles.contains(&crate::profile::Profile::Developer) {
        for rel in [
            "Projects/Dashboard.md",
            "Views/Projects.base",
            "Views/Runtimes.base",
            "Systems/Runtime Relationships.md",
            "Systems/runtime-relationships.json",
        ] {
            if let Some(p) = session
                .remove_owned_relative_file_for_disabled_profile(
                    Path::new(rel),
                    None,
                    crate::profile::Profile::Developer.as_str(),
                )
                .map_err(std::io::Error::from)?
            {
                removed.push(p);
            }
        }
        for dir in [
            "Projects/Categories",
            "Projects/Details",
            "Systems/Runtimes",
        ] {
            removed.extend(
                session
                    .remove_owned_dir_markdown_for_disabled_profile(
                        Path::new(dir),
                        None,
                        crate::profile::Profile::Developer.as_str(),
                    )
                    .map_err(std::io::Error::from)?,
            );
        }
    }

    if !enabled_profiles.contains(&crate::profile::Profile::Ai) {
        for rel in [
            "Systems/AI OS Evidence.md",
            "Dashboard.md",
            "Systems/BEAR Runtime.md",
            "Systems/Resource Authority.md",
            "Systems/Performance Baselines.md",
            "Provenance/Timeline.md",
            "Provenance/Recent Changes.md",
            "Provenance/BEAR Events.md",
            "Provenance/Configuration Changes.md",
        ] {
            if let Some(p) = session
                .remove_owned_relative_file_for_disabled_profile(
                    Path::new(rel),
                    None,
                    crate::profile::Profile::Ai.as_str(),
                )
                .map_err(std::io::Error::from)?
            {
                removed.push(p);
            }
        }
    }

    if !enabled_profiles.contains(&crate::profile::Profile::Gaming) {
        if let Some(p) = session
            .remove_owned_relative_file_for_disabled_profile(
                Path::new("Systems/Gaming Context.md"),
                None,
                crate::profile::Profile::Gaming.as_str(),
            )
            .map_err(std::io::Error::from)?
        {
            removed.push(p);
        }
    }

    if !enabled_profiles.contains(&crate::profile::Profile::Core) {
        for rel in [
            "Systems/Kubuntu Workstation.md",
            "Systems/Hardware.md",
            "Systems/hardware.json",
            "Systems/System Provenance.md",
            "Systems/Setup History.md",
            "Start Here.md",
            "Views/StateMemory.base",
            "Computer Map.canvas",
        ] {
            if let Some(p) = session
                .remove_owned_relative_file_for_disabled_profile(
                    Path::new(rel),
                    None,
                    crate::profile::Profile::Core.as_str(),
                )
                .map_err(std::io::Error::from)?
            {
                removed.push(p);
            }
        }
        removed.extend(
            session
                .remove_owned_dir_markdown_for_disabled_profile(
                    Path::new("Daily"),
                    None,
                    crate::profile::Profile::Core.as_str(),
                )
                .map_err(std::io::Error::from)?,
        );
    }

    let privacy_conflicts = session.commit().map_err(std::io::Error::from)?;
    removed.sort();
    Ok(ProfileCleanupReport {
        removed,
        privacy_conflicts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated_manifest::publish_manifest_file;
    use serde_json::json;
    use std::fs;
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

        let valid_frontmatter = b"---\nsm_schema: \"statememory.obsidian.v1\"\nsm_source: \"statememory\"\nsm_generated: true\n---\n# Stale\n";
        publish_manifest_file(
            &generated,
            Path::new("Projects/Details/old-project.md"),
            valid_frontmatter,
            "project:old-project",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();
        publish_manifest_file(
            &generated,
            Path::new("Systems/Runtimes/python3.md"),
            valid_frontmatter,
            "runtime:python3",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();

        let forged_unmanifested = generated.join("Projects/Details/forged.md");
        fs::write(&forged_unmanifested, valid_frontmatter).unwrap();

        let old_project = generated.join("Projects/Details/old-project.md");
        let old_runtime = generated.join("Systems/Runtimes/python3.md");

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
        assert!(forged_unmanifested.exists());
    }

    #[test]
    fn incomplete_coverage_can_preserve_prior_detail_notes() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let valid_frontmatter = b"---\nsm_schema: \"statememory.obsidian.v1\"\nsm_source: \"statememory\"\nsm_generated: true\n---\n# Note\n";
        publish_manifest_file(
            &generated,
            Path::new("Projects/Details/known-project.md"),
            valid_frontmatter,
            "project:known-project",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();
        publish_manifest_file(
            &generated,
            Path::new("Systems/Runtimes/python3.md"),
            valid_frontmatter,
            "runtime:python3",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();
        let project_note = generated.join("Projects/Details/known-project.md");
        let runtime_note = generated.join("Systems/Runtimes/python3.md");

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
        let valid_frontmatter = b"---\nsm_schema: \"statememory.obsidian.v1\"\nsm_source: \"statememory\"\nsm_generated: true\n---\n# Stale\n";
        publish_manifest_file(
            &generated,
            Path::new("Projects/Details/stale.md"),
            valid_frontmatter,
            "project:stale",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();
        let note = detail_dir.join("stale.md");
        let other = detail_dir.join("keep.txt");
        fs::write(&other, "keep").unwrap();

        prune_generated_detail_views(&generated, &[], &[], true, false).unwrap();

        assert!(!note.exists());
        assert!(other.exists());
    }

    #[test]
    fn cleanup_preserves_foreign_and_user_notes() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let detail_dir = generated.join("Projects/Details");
        fs::create_dir_all(&detail_dir).unwrap();
        let user_note = detail_dir.join("personal.md");
        fs::write(
            &user_note,
            "# My Personal Notes\nNot generated by StateMemory.",
        )
        .unwrap();

        let removed = prune_generated_detail_views(&generated, &[], &[], true, false).unwrap();
        assert!(removed.is_empty());
        assert!(user_note.exists());
    }
}
