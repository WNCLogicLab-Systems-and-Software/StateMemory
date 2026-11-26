use serde_json::{json, Value};
use std::fs;
use std::path::Path;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitProbeOutcome {
    Success(String),
    NotARepository,
    Timeout,
    PermissionDenied,
    ExecutableNotFound,
    Failed { code: Option<i32>, stderr: String },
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
            };
        }
    };

    let mut had_read_error = false;
    let mut valid_paths = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => {
                let path = entry.path();
                // Safe symlink check: do not follow symlinks pointing outside projects_root
                if let Ok(meta) = entry.metadata() {
                    if meta.is_dir() {
                        if let Ok(symlink_meta) = entry.path().symlink_metadata() {
                            if symlink_meta.file_type().is_symlink() {
                                // Symlink to directory: verify target containment
                                if let Ok(canonical) = path.canonicalize() {
                                    if !canonical.starts_with(projects_root) {
                                        continue; // Scope containment: skip escaping symlinks
                                    }
                                } else {
                                    continue;
                                }
                            }
                        }
                        valid_paths.push(path);
                    }
                }
            }
            Err(_) => {
                had_read_error = true;
            }
        }
    }

    valid_paths.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });

    let projects = valid_paths
        .iter()
        .map(|path| {
            let classification = classify_project_directory(path);
            json!({
                "name": path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
                "path": path.to_string_lossy(),
                "classification": classification,
                "types": detect_types(path),
                "git": git_state(path),
            })
        })
        .collect();

    ProjectScanResult {
        complete: !had_read_error,
        projects,
        status: if had_read_error {
            Some("partial-read-error".to_owned())
        } else {
            None
        },
    }
}

pub fn classify_project_directory(path: &Path) -> &'static str {
    let dot_git = path.join(".git");
    if dot_git.is_file() {
        return "linked_worktree";
    }
    if dot_git.is_dir() {
        return "git_repository";
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.starts_with('.') || name.contains("evidence") || name.contains("audit") {
        return "evidence_directory";
    }
    if path.join("target").is_dir()
        || path.join("node_modules").is_dir()
        || path.join("build").is_dir()
        || path.join("dist").is_dir()
        || name.ends_with(".bundle")
    {
        return "build_artifact";
    }
    if !detect_types(path).is_empty() {
        return "logical_project";
    }
    "unclassified"
}

fn detect_types(path: &Path) -> Vec<String> {
    let mut types = MANIFESTS
        .iter()
        .filter_map(|(filename, project_type)| {
            path.join(filename).exists().then_some(*project_type)
        })
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    types.sort();
    types.dedup();
    types
}

pub fn git_probe(path: &Path, arguments: &[&str]) -> GitProbeOutcome {
    let mut command = Command::new("timeout");
    command
        .arg("4s")
        .arg("git")
        .arg("-C")
        .arg(path)
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");

    match command.output() {
        Ok(output) => {
            let code = output.status.code();
            if code == Some(124) {
                return GitProbeOutcome::Timeout;
            }
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let trimmed = if stdout.len() > 65536 {
                    stdout[..65536].trim().to_owned()
                } else {
                    stdout.trim().to_owned()
                };
                GitProbeOutcome::Success(trimmed)
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                let lower_err = stderr.to_lowercase();
                if lower_err.contains("not a git repository") {
                    GitProbeOutcome::NotARepository
                } else if lower_err.contains("permission denied") {
                    GitProbeOutcome::PermissionDenied
                } else {
                    GitProbeOutcome::Failed { code, stderr }
                }
            }
        }
        Err(err) => match err.kind() {
            std::io::ErrorKind::NotFound => GitProbeOutcome::ExecutableNotFound,
            std::io::ErrorKind::PermissionDenied => GitProbeOutcome::PermissionDenied,
            std::io::ErrorKind::TimedOut => GitProbeOutcome::Timeout,
            _ => GitProbeOutcome::Failed {
                code: None,
                stderr: err.to_string(),
            },
        },
    }
}

pub fn git_state(path: &Path) -> Value {
    let probe = git_probe(path, &["rev-parse", "--is-inside-work-tree"]);
    match probe {
        GitProbeOutcome::NotARepository => {
            json!({
                "is_repo": false,
                "probe_status": "not_a_repo",
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": false,
            })
        }
        GitProbeOutcome::Timeout => {
            json!({
                "is_repo": false,
                "probe_status": "timeout",
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": false,
            })
        }
        GitProbeOutcome::PermissionDenied => {
            json!({
                "is_repo": false,
                "probe_status": "permission_denied",
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": false,
            })
        }
        GitProbeOutcome::ExecutableNotFound => {
            json!({
                "is_repo": false,
                "probe_status": "missing_executable",
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": false,
            })
        }
        GitProbeOutcome::Failed { ref stderr, .. } => {
            json!({
                "is_repo": false,
                "probe_status": "failed",
                "probe_error": stderr,
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": false,
            })
        }
        GitProbeOutcome::Success(ref val) if val == "true" => {
            let branch = match git_probe(path, &["symbolic-ref", "--short", "-q", "HEAD"]) {
                GitProbeOutcome::Success(b) if !b.is_empty() => Some(b),
                _ => None,
            };
            let head = match git_probe(path, &["rev-parse", "HEAD"]) {
                GitProbeOutcome::Success(h) if !h.is_empty() => Some(h),
                _ => None,
            };
            let last_commit_at = match git_probe(path, &["log", "-1", "--format=%cI"]) {
                GitProbeOutcome::Success(c) if !c.is_empty() => Some(c),
                _ => None,
            };
            let remote = match git_probe(path, &["remote", "get-url", "origin"]) {
                GitProbeOutcome::Success(r) => sanitize_remote(&r),
                _ => None,
            };
            let (dirty, status_ok) =
                match git_probe(path, &["status", "--porcelain", "--untracked-files=normal"]) {
                    GitProbeOutcome::Success(s) => (!s.is_empty(), true),
                    _ => (false, false),
                };
            let is_worktree = path.join(".git").is_file();
            let mut state = json!({
                "is_repo": true,
                "probe_status": if status_ok { "healthy" } else { "partial_status_failed" },
                "branch": branch,
                "head": head,
                "last_commit_at": last_commit_at,
                "remote": remote,
                "dirty": dirty,
                "is_worktree": is_worktree,
            });
            if is_worktree {
                if let GitProbeOutcome::Success(common) =
                    git_probe(path, &["rev-parse", "--git-common-dir"])
                {
                    state["common_dir"] = json!(common);
                }
            }
            state
        }
        GitProbeOutcome::Success(_) => {
            json!({
                "is_repo": false,
                "probe_status": "not_a_repo",
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": false,
            })
        }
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

    let authority_end = remainder.find(['/', '?', '#']).unwrap_or(remainder.len());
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

    #[test]
    fn classifies_project_directories_accurately() {
        let root = tempdir().unwrap();
        let worktree = root.path().join("my-worktree");
        let repo = root.path().join("my-repo");
        let build = root.path().join("my-build");
        let evidence = root.path().join(".evidence-data");
        let proj = root.path().join("my-project");
        let unclass = root.path().join("notes-dir");

        fs::create_dir_all(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            "gitdir: /path/to/main/.git/worktrees/wt",
        )
        .unwrap();

        fs::create_dir_all(repo.join(".git")).unwrap();

        fs::create_dir_all(build.join("target")).unwrap();

        fs::create_dir_all(&evidence).unwrap();

        fs::create_dir_all(&proj).unwrap();
        fs::write(proj.join("Cargo.toml"), "[package]\nname='p'").unwrap();

        fs::create_dir_all(&unclass).unwrap();

        assert_eq!(classify_project_directory(&worktree), "linked_worktree");
        assert_eq!(classify_project_directory(&repo), "git_repository");
        assert_eq!(classify_project_directory(&build), "build_artifact");
        assert_eq!(classify_project_directory(&evidence), "evidence_directory");
        assert_eq!(classify_project_directory(&proj), "logical_project");
        assert_eq!(classify_project_directory(&unclass), "unclassified");
    }

    #[test]
    fn symlink_escaping_projects_root_is_skipped() {
        use std::os::unix::fs::symlink;

        let root = tempdir().unwrap();
        let projects = root.path().join("Projects");
        let outside = root.path().join("SecretOutsideDir");
        fs::create_dir_all(&projects).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("Cargo.toml"), "[package]\nname='secret'").unwrap();

        // Symlink pointing outside projects root
        symlink(&outside, projects.join("escaped-symlink")).unwrap();

        let result = collect_projects(&projects);
        assert!(result.complete);
        // Escaped symlink must NOT appear in projects
        assert!(result.projects.is_empty());
    }

    #[test]
    fn git_probe_outcome_distinguishes_non_repo() {
        let root = tempdir().unwrap();
        let not_repo = root.path().join("plain-folder");
        fs::create_dir_all(&not_repo).unwrap();

        let probe = git_probe(&not_repo, &["rev-parse", "--is-inside-work-tree"]);
        assert_eq!(probe, GitProbeOutcome::NotARepository);

        let state = git_state(&not_repo);
        assert_eq!(state["is_repo"], false);
        assert_eq!(state["probe_status"], "not_a_repo");
        assert_eq!(state["dirty"], false);
    }
}
