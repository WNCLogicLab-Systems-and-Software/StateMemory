use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MANIFESTS: &[(&str, &str)] = &[
    ("Cargo.toml", "rust"),
    ("package.json", "node"),
    ("project.godot", "godot"),
    ("pyproject.toml", "python"),
    ("requirements.txt", "python"),
    ("setup.py", "python"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectScanResult {
    pub complete: bool,
    pub projects: Vec<Value>,
    pub status: Option<String>,
}

pub fn collect_projects(projects_root: &Path) -> ProjectScanResult {
    if !projects_root.is_dir() {
        return ProjectScanResult {
            complete: false,
            projects: Vec::new(),
            status: Some("root-unavailable".to_owned()),
        };
    }

    let entries = match fs::read_dir(projects_root) {
        Ok(entries) => entries,
        Err(_) => {
            return ProjectScanResult {
                complete: false,
                projects: Vec::new(),
                status: Some("root-unavailable".to_owned()),
            }
        }
    };

    let mut paths = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    paths.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });

    let projects = paths
        .iter()
        .map(|path| {
            json!({
                "name": path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
                "path": path.to_string_lossy(),
                "types": detect_types(path),
                "git": git_state(path),
            })
        })
        .collect();

    ProjectScanResult {
        complete: true,
        projects,
        status: None,
    }
}

fn detect_types(path: &Path) -> Vec<String> {
    let mut types = MANIFESTS
        .iter()
        .filter_map(|(filename, project_type)| path.join(filename).exists().then_some(*project_type))
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    types.sort();
    types.dedup();
    types
}

fn git_state(path: &Path) -> Value {
    if git(path, &["rev-parse", "--is-inside-work-tree"]) != "true" {
        return json!({
            "is_repo": false,
            "branch": null,
            "head": null,
            "last_commit_at": null,
            "remote": null,
            "dirty": false,
        });
    }

    let branch = optional(git(path, &["symbolic-ref", "--short", "-q", "HEAD"]));
    let head = optional(git(path, &["rev-parse", "HEAD"]));
    let last_commit_at = optional(git(path, &["log", "-1", "--format=%cI"]));
    let remote = sanitize_remote(&git(path, &["remote", "get-url", "origin"]))
        .map(Value::String)
        .unwrap_or(Value::Null);
    let dirty = !git(
        path,
        &["status", "--porcelain", "--untracked-files=normal"],
    )
    .is_empty();

    json!({
        "is_repo": true,
        "branch": branch,
        "head": head,
        "last_commit_at": last_commit_at,
        "remote": remote,
        "dirty": dirty,
    })
}

fn git(path: &Path, arguments: &[&str]) -> String {
    let path = path.to_string_lossy().into_owned();
    let output = Command::new("timeout")
        .arg("4s")
        .arg("git")
        .arg("-C")
        .arg(path)
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output();

    let Ok(output) = output else {
        return String::new();
    };
    if !output.status.success() {
        return String::new();
    }
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn optional(value: String) -> Value {
    if value.is_empty() {
        Value::Null
    } else {
        Value::String(value)
    }
}

fn sanitize_remote(remote: &str) -> Option<String> {
    let remote = remote.trim();
    if remote.is_empty() {
        return None;
    }

    let Some((scheme, remainder)) = remote.split_once("://") else {
        return Some(remote.to_owned());
    };

    let authority_end = remainder
        .find(['/', '?', '#'])
        .unwrap_or(remainder.len());
    let raw_authority = &remainder[..authority_end];
    let authority = raw_authority.rsplit('@').next().unwrap_or(raw_authority);
    let suffix = &remainder[authority_end..];
    let path_end = suffix.find(['?', '#']).unwrap_or(suffix.len());
    let path = &suffix[..path_end];

    Some(format!("{scheme}://{authority}{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn unavailable_root_is_not_authoritative_absence() {
        let root = tempdir().unwrap();
        let result = collect_projects(&root.path().join("missing"));
        assert!(!result.complete);
        assert!(result.projects.is_empty());
        assert_eq!(result.status.as_deref(), Some("root-unavailable"));
    }

    #[test]
    fn detects_only_approved_manifest_types_one_level_down() {
        let root = tempdir().unwrap();
        let alpha = root.path().join("Alpha");
        let beta = root.path().join("beta");
        fs::create_dir_all(&alpha).unwrap();
        fs::create_dir_all(&beta).unwrap();
        fs::write(alpha.join("Cargo.toml"), "[package]\nname='alpha'").unwrap();
        fs::write(alpha.join("pyproject.toml"), "[project]\nname='alpha'").unwrap();
        fs::write(beta.join("notes.txt"), "not a manifest").unwrap();

        let result = collect_projects(root.path());
        assert!(result.complete);
        assert_eq!(result.projects.len(), 2);
        assert_eq!(result.projects[0]["name"], "Alpha");
        assert_eq!(result.projects[0]["types"], json!(["python", "rust"]));
        assert_eq!(result.projects[1]["types"], json!([]));
    }

    #[test]
    fn sanitizes_remote_credentials_query_and_fragment() {
        assert_eq!(
            sanitize_remote("https://user:secret@example.com/org/repo.git?token=x#frag"),
            Some("https://example.com/org/repo.git".to_owned())
        );
        assert_eq!(
            sanitize_remote("git@github.com:owner/repo.git"),
            Some("git@github.com:owner/repo.git".to_owned())
        );
    }
}
