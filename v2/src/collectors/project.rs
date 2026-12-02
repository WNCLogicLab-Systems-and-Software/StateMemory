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
    collect_projects_guarded(projects_root, || true)
}

pub fn collect_projects_guarded(
    projects_root: &Path,
    mut guard: impl FnMut() -> bool,
) -> ProjectScanResult {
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

    let mut projects = Vec::new();
    for path in &valid_paths {
        if !guard() {
            had_read_error = true;
            break;
        }
        let classification = classify_project_directory(path);
        projects.push(json!({
                "name": path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
                "path": path.to_string_lossy(),
                "classification": classification,
                "types": detect_types(path),
                "git": git_state_authorized_guarded(path, &[projects_root], &mut guard),
            }));
    }

    if !guard() {
        had_read_error = true;
    }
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
    git_probe_authorized(path, arguments, &[path])
}
pub fn git_probe_authorized(path: &Path, arguments: &[&str], roots: &[&Path]) -> GitProbeOutcome {
    use std::os::fd::AsRawFd;
    let failure = || GitProbeOutcome::Failed {
        code: None,
        stderr: "source-boundary-invalid".into(),
    };
    let work = match authorized_directory(path, roots) {
        Some(f) => f,
        None => return failure(),
    };
    // Preserve Git ancestor discovery only inside the closest explicit root.
    // Each candidate directory is validated before inspecting its fixed .git entry.
    let boundary = match roots
        .iter()
        .copied()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())
    {
        Some(root) => root,
        None => return failure(),
    };
    let mut repository_path = path;
    for candidate in path
        .ancestors()
        .take_while(|candidate| candidate.starts_with(boundary))
    {
        if authorized_directory(candidate, &[boundary]).is_none() {
            return failure();
        }
        match candidate.join(".git").symlink_metadata() {
            Ok(_) => {
                repository_path = candidate;
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return failure(),
        }
    }
    let repository_work = match authorized_directory(repository_path, &[boundary]) {
        Some(file) => file,
        None => return failure(),
    };
    let dot = repository_path.join(".git");
    let metadata = std::fs::symlink_metadata(&dot);
    let pinned_git;
    let mut pinned_common = None;
    // Still dispatch a bounded probe for absent metadata: dispatch policy guards
    // and synthetic executables must observe the same collection boundary.
    // A pinned regular file makes the fallback Git directory permanently ENOTDIR,
    // even if .git is created or replaced before the command executes.
    let absent_metadata = metadata
        .as_ref()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    let absent_git = if absent_metadata {
        match tempfile::tempfile() {
            Ok(file) => Some(file),
            Err(_) => return failure(),
        }
    } else {
        None
    };
    if absent_metadata {
        pinned_git = None;
    } else if let Ok(meta) = metadata {
        if meta.file_type().is_symlink() {
            return failure();
        }
        let (git, common) = if meta.is_file() {
            match resolve_worktree_pointers_authorized(repository_path, roots) {
                Some(p) => p,
                None => return failure(),
            }
        } else if meta.is_dir() {
            (dot.clone(), None)
        } else {
            return failure();
        };
        pinned_git = authorized_directory(&git, roots);
        if pinned_git.is_none() {
            return failure();
        }
        let common = if common.is_none() && git.join("commondir").symlink_metadata().is_ok() {
            let bytes = match pointer_bytes(&git.join("commondir"), roots) {
                Some(b) => b,
                None => return failure(),
            };
            let text = match std::str::from_utf8(&bytes) {
                Ok(t) => t.trim(),
                Err(_) => return failure(),
            };
            let target = Path::new(text);
            Some(if target.is_absolute() {
                target.to_path_buf()
            } else {
                git.join(target)
            })
        } else {
            common
        };
        if let Some(common) = common {
            pinned_common = authorized_directory(&common, roots);
            if pinned_common.is_none() {
                return failure();
            }
        }
    } else {
        return failure();
    }

    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(format!(
            "/proc/{}/fd/{}",
            std::process::id(),
            work.as_raw_fd()
        ))
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");

    // Pin cwd and Git metadata descriptors across exec; avoid pathname re-resolution.
    // Rust closes descriptors by default, so /proc/<parent>/fd keeps this process as owner.
    let pid = std::process::id();
    command.env(
        "GIT_CEILING_DIRECTORIES",
        format!("/proc/{pid}/fd/{}", work.as_raw_fd()),
    );
    if let Some(ref absent) = absent_git {
        let invalid = format!("/proc/{pid}/fd/{}/.git", absent.as_raw_fd());
        command
            .env("GIT_DIR", &invalid)
            .env("GIT_COMMON_DIR", &invalid);
    }
    if let Some(ref git) = pinned_git {
        command.env(
            "GIT_WORK_TREE",
            format!("/proc/{pid}/fd/{}", repository_work.as_raw_fd()),
        );
        command.env("GIT_DIR", format!("/proc/{pid}/fd/{}", git.as_raw_fd()));
    }
    if pinned_common.is_none() {
        if let Some(ref git) = pinned_git {
            command.env(
                "GIT_COMMON_DIR",
                format!("/proc/{pid}/fd/{}", git.as_raw_fd()),
            );
        }
    }
    if let Some(ref common) = pinned_common {
        command.env(
            "GIT_COMMON_DIR",
            format!("/proc/{pid}/fd/{}", common.as_raw_fd()),
        );
    }
    match crate::bounded_process::run_bounded(
        command,
        crate::bounded_process::DEFAULT_TIMEOUT,
        crate::bounded_process::DEFAULT_MAX_OUTPUT_BYTES,
    ) {
        Ok(res) => {
            if res.timed_out {
                return GitProbeOutcome::Timeout;
            }
            if res.success {
                GitProbeOutcome::Success(res.stdout)
            } else {
                let stderr = res.stderr;
                let lower_err = stderr.to_lowercase();
                if lower_err.contains("not a git repository") {
                    GitProbeOutcome::NotARepository
                } else if lower_err.contains("permission denied") {
                    GitProbeOutcome::PermissionDenied
                } else {
                    GitProbeOutcome::Failed {
                        code: res.exit_code,
                        stderr,
                    }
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

fn normalized(path: &Path) -> Option<PathBuf> {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                if !result.pop() {
                    return None;
                }
            }
            std::path::Component::CurDir => {}
            p => result.push(p.as_os_str()),
        }
    }
    Some(result)
}
fn authorized_directory(path: &Path, roots: &[&Path]) -> Option<std::fs::File> {
    let path = normalized(path)?;
    roots.iter().find_map(|root| {
        path.strip_prefix(root)
            .ok()
            .and_then(|relative| crate::source_capture::open_directory(root, relative).ok())
    })
}
fn pointer_bytes(path: &Path, roots: &[&Path]) -> Option<Vec<u8>> {
    let path = normalized(path)?;
    roots.iter().find_map(|root| {
        path.strip_prefix(root)
            .ok()
            .and_then(|relative| crate::source_capture::capture(root, relative, 4096).ok())
    })
}
pub fn resolve_worktree_pointers(path: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    resolve_worktree_pointers_authorized(path, &[path])
}
pub fn resolve_worktree_pointers_authorized(
    path: &Path,
    roots: &[&Path],
) -> Option<(PathBuf, Option<PathBuf>)> {
    let bytes = pointer_bytes(&path.join(".git"), roots)?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let target = text.trim().strip_prefix("gitdir:")?.trim();
    let target = Path::new(target);
    let git = normalized(&if target.is_absolute() {
        target.to_path_buf()
    } else {
        path.join(target)
    })?;
    authorized_directory(&git, roots)?;
    let common_path = git.join("commondir");
    if common_path.symlink_metadata().is_ok() && pointer_bytes(&common_path, roots).is_none() {
        return None;
    }
    let common = match pointer_bytes(&common_path, roots) {
        Some(bytes) => {
            let text = std::str::from_utf8(&bytes).ok()?.trim();
            let target = Path::new(text);
            let common = normalized(&if target.is_absolute() {
                target.to_path_buf()
            } else {
                git.join(target)
            })?;
            authorized_directory(&common, roots)?;
            Some(common)
        }
        None => None,
    };
    Some((git, common))
}

pub fn git_state(path: &Path) -> Value {
    git_state_authorized_guarded(path, &[path], &mut || true)
}

pub fn git_state_authorized(path: &Path, roots: &[&Path]) -> Value {
    git_state_authorized_guarded(path, roots, &mut || true)
}
fn git_state_authorized_guarded(
    path: &Path,
    roots: &[&Path],
    guard: &mut impl FnMut() -> bool,
) -> Value {
    let mut probe_current = |path: &Path, args: &[&str]| {
        if guard() {
            git_probe_authorized(path, args, roots)
        } else {
            GitProbeOutcome::Failed {
                code: None,
                stderr: "collection_policy_changed".to_owned(),
            }
        }
    };
    let worktree_info = resolve_worktree_pointers_authorized(path, roots);
    let is_worktree = worktree_info.is_some() || path.join(".git").is_file();

    let probe = probe_current(path, &["rev-parse", "--is-inside-work-tree"]);
    match probe {
        GitProbeOutcome::NotARepository => {
            let mut state = json!({
                "is_repo": false,
                "probe_status": "not_a_repo",
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": false,
                "detached": false,
                "is_worktree": is_worktree,
            });
            if let Some((ref gitdir, ref commondir)) = worktree_info {
                state["git_dir"] = json!(gitdir.to_string_lossy());
                if let Some(ref cd) = commondir {
                    state["common_dir"] = json!(cd.to_string_lossy());
                }
            }
            state
        }
        GitProbeOutcome::Timeout => {
            json!({
                "is_repo": null,
                "probe_status": "timeout",
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": null,
                "detached": false,
                "is_worktree": is_worktree,
            })
        }
        GitProbeOutcome::PermissionDenied => {
            json!({
                "is_repo": null,
                "probe_status": "permission_denied",
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": null,
                "detached": false,
                "is_worktree": is_worktree,
            })
        }
        GitProbeOutcome::ExecutableNotFound => {
            json!({
                "is_repo": null,
                "probe_status": "missing_executable",
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": null,
                "detached": false,
                "is_worktree": is_worktree,
            })
        }
        GitProbeOutcome::Failed { ref stderr, .. } => {
            json!({
                "is_repo": null,
                "probe_status": "failed",
                "probe_error": stderr,
                "branch": null,
                "head": null,
                "last_commit_at": null,
                "remote": null,
                "dirty": null,
                "detached": false,
                "is_worktree": is_worktree,
            })
        }
        GitProbeOutcome::Success(ref val) if val == "true" => {
            let head = match probe_current(path, &["rev-parse", "HEAD"]) {
                GitProbeOutcome::Success(h) if !h.is_empty() => Some(h),
                _ => None,
            };
            let (branch, detached) =
                match probe_current(path, &["symbolic-ref", "--short", "-q", "HEAD"]) {
                    GitProbeOutcome::Success(b) if !b.is_empty() => (Some(b), false),
                    _ => {
                        if head.is_some() {
                            (None, true)
                        } else {
                            (None, false)
                        }
                    }
                };
            let last_commit_at = match probe_current(path, &["log", "-1", "--format=%cI"]) {
                GitProbeOutcome::Success(c) if !c.is_empty() => Some(c),
                _ => None,
            };
            let remote = match probe_current(path, &["remote", "get-url", "origin"]) {
                GitProbeOutcome::Success(r) => sanitize_remote(&r),
                _ => None,
            };
            let (dirty, status_ok) =
                match probe_current(path, &["status", "--porcelain", "--untracked-files=normal"]) {
                    GitProbeOutcome::Success(s) => (Some(!s.is_empty()), true),
                    _ => (None, false),
                };
            let mut state = json!({
                "is_repo": true,
                "probe_status": if status_ok { "healthy" } else { "partial_status_failed" },
                "branch": branch,
                "head": head,
                "last_commit_at": last_commit_at,
                "remote": remote,
                "dirty": dirty,
                "detached": detached,
                "is_worktree": is_worktree,
            });
            if let Some((ref gitdir, ref commondir)) = worktree_info {
                state["git_dir"] = json!(gitdir.to_string_lossy());
                if let Some(ref cd) = commondir {
                    state["common_dir"] = json!(cd.to_string_lossy());
                }
            } else if is_worktree {
                if let GitProbeOutcome::Success(common) =
                    probe_current(path, &["rev-parse", "--git-common-dir"])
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
                "detached": false,
                "is_worktree": false,
            })
        }
    }
}

pub fn merge_last_known_good_git(current_project: &mut Value, previous_project: &Value) {
    let Some(current_git) = current_project.get_mut("git") else {
        return;
    };
    let probe_status = current_git
        .get("probe_status")
        .and_then(Value::as_str)
        .unwrap_or("");
    if probe_status == "timeout"
        || probe_status == "permission_denied"
        || probe_status == "failed"
        || probe_status == "missing_executable"
        || probe_status == "partial_status_failed"
    {
        if let Some(prev_git) = previous_project.get("git") {
            if prev_git.get("is_repo") == Some(&Value::Bool(true)) {
                if current_git.get("branch").is_none() || current_git["branch"].is_null() {
                    current_git["branch"] = prev_git["branch"].clone();
                }
                if current_git.get("head").is_none() || current_git["head"].is_null() {
                    current_git["head"] = prev_git["head"].clone();
                }
                if current_git.get("last_commit_at").is_none()
                    || current_git["last_commit_at"].is_null()
                {
                    current_git["last_commit_at"] = prev_git["last_commit_at"].clone();
                }
                if current_git.get("remote").is_none() || current_git["remote"].is_null() {
                    current_git["remote"] = prev_git["remote"].clone();
                }
                if current_git.get("git_dir").is_none() || current_git["git_dir"].is_null() {
                    if let Some(gd) = prev_git.get("git_dir") {
                        current_git["git_dir"] = gd.clone();
                    }
                }
                if current_git.get("common_dir").is_none() || current_git["common_dir"].is_null() {
                    if let Some(cd) = prev_git.get("common_dir") {
                        current_git["common_dir"] = cd.clone();
                    }
                }
                current_git["is_repo"] = json!(true);
                current_git["last_known_good_preserved"] = json!(true);
            }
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

    #[test]
    fn absent_git_metadata_never_discovers_parent_repository() {
        let root = tempdir().unwrap();
        assert!(Command::new("git")
            .arg("-C")
            .arg(root.path())
            .arg("init")
            .status()
            .unwrap()
            .success());
        let child = root.path().join("plain");
        fs::create_dir(&child).unwrap();
        assert_eq!(
            git_probe(&child, &["rev-parse", "--is-inside-work-tree"]),
            GitProbeOutcome::NotARepository
        );
    }

    #[test]
    fn explicit_root_allows_parent_repository_only_inside_authority() {
        let root = tempdir().unwrap();
        assert!(Command::new("git")
            .arg("-C")
            .arg(root.path())
            .arg("init")
            .status()
            .unwrap()
            .success());
        let child = root.path().join("plain");
        fs::create_dir(&child).unwrap();
        assert_eq!(
            git_probe_authorized(
                &child,
                &["rev-parse", "--is-inside-work-tree"],
                &[root.path()]
            ),
            GitProbeOutcome::Success("true".into())
        );
        assert_eq!(
            git_probe_authorized(&child, &["rev-parse", "--show-toplevel"], &[root.path()]),
            GitProbeOutcome::Success(root.path().to_string_lossy().into_owned())
        );
    }

    #[test]
    fn git_state_handles_detached_head() {
        let root = tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir_all(&repo).unwrap();

        let run = |args: &[&str]| {
            let mut cmd = Command::new("git");
            cmd.arg("-C").arg(&repo).args(args);
            cmd.env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com");
            assert!(cmd.status().unwrap().success());
        };

        run(&["init"]);
        fs::write(repo.join("file.txt"), "hello").unwrap();
        run(&["add", "file.txt"]);
        run(&["commit", "-m", "init commit"]);

        // Detach HEAD
        run(&["checkout", "--detach"]);

        let state = git_state(&repo);
        assert_eq!(state["is_repo"], true);
        assert_eq!(state["detached"], true);
        assert!(state["branch"].is_null());
        assert!(state["head"].is_string());
        assert_eq!(state["dirty"], false);
    }

    #[test]
    fn git_state_resolves_linked_worktree_pointers() {
        let root = tempdir().unwrap();
        let main_repo = root.path().join("main-repo");
        let worktree = root.path().join("worktree-repo");

        let run = |dir: &Path, args: &[&str]| {
            let mut cmd = Command::new("git");
            cmd.arg("-C").arg(dir).args(args);
            cmd.env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com");
            assert!(cmd.status().unwrap().success());
        };

        fs::create_dir_all(&main_repo).unwrap();
        run(&main_repo, &["init"]);
        fs::write(main_repo.join("file.txt"), "hello").unwrap();
        run(&main_repo, &["add", "file.txt"]);
        run(&main_repo, &["commit", "-m", "init"]);
        run(
            &main_repo,
            &[
                "worktree",
                "add",
                "-b",
                "wt-branch",
                worktree.to_str().unwrap(),
            ],
        );

        assert!(resolve_worktree_pointers(&worktree).is_none());
        assert_eq!(git_state(&worktree)["probe_status"], "failed");
        let pointers = resolve_worktree_pointers_authorized(&worktree, &[root.path()]);
        assert!(pointers.is_some());
        let (resolved_gitdir, resolved_commondir) = pointers.unwrap();
        assert!(resolved_gitdir.is_dir());
        assert!(resolved_commondir.is_some());

        let state = git_state_authorized(&worktree, &[root.path()]);
        assert_eq!(state["is_repo"], true);
        assert_eq!(state["is_worktree"], true);
        assert_eq!(state["branch"], "wt-branch");
        assert!(state["git_dir"].is_string());
        assert!(state["common_dir"].is_string());
    }
}
