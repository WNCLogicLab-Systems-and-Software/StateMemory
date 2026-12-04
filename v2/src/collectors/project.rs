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
    OutputLimit,
    Failed {
        code: Option<i32>,
        reason: &'static str,
    },
}

pub fn collect_projects(projects_root: &Path) -> ProjectScanResult {
    collect_projects_guarded(projects_root, || true)
}

pub fn collect_projects_guarded(
    projects_root: &Path,
    guard: impl FnMut() -> bool,
) -> ProjectScanResult {
    collect_projects_configured_guarded(projects_root, true, guard)
}

pub fn collect_projects_configured_guarded(
    projects_root: &Path,
    relationships_enabled: bool,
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
                if let Ok(meta) = if relationships_enabled {
                    fs::metadata(&path)
                } else {
                    entry.metadata()
                } {
                    if meta.file_type().is_symlink() && path.canonicalize().is_err() {
                        had_read_error = true;
                    }
                    if meta.is_dir() {
                        if let Ok(symlink_meta) = entry.path().symlink_metadata() {
                            if symlink_meta.file_type().is_symlink() {
                                // Symlink to directory: verify target containment
                                if let Ok(canonical) = path.canonicalize() {
                                    let approved = if relationships_enabled {
                                        super::git_relationships::approved_path(
                                            &path,
                                            &[projects_root],
                                        )
                                        .is_some()
                                    } else {
                                        canonical.starts_with(projects_root)
                                    };
                                    if !approved {
                                        continue;
                                    }
                                } else {
                                    continue;
                                }
                            }
                        }
                        valid_paths.push(path);
                    }
                } else {
                    had_read_error = true;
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
        let source_path = if relationships_enabled {
            match super::git_relationships::approved_path(path, &[projects_root]) {
                Some(path) => path,
                None if !path
                    .symlink_metadata()
                    .is_ok_and(|m| m.file_type().is_symlink()) =>
                {
                    path.clone()
                }
                None => {
                    had_read_error = true;
                    continue;
                }
            }
        } else {
            path.clone()
        };
        let classification = classify_project_directory(&source_path);
        projects.push(json!({
                "name": path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
                "path": path.to_string_lossy(),
                "classification": classification,
                "types": detect_types(&source_path),
                "git": if relationships_enabled {git_state_authorized_guarded(path, &[projects_root], &mut guard)}else{git_state_base_guarded(path, &[projects_root], &mut guard)},
            }));
    }

    if !guard() {
        had_read_error = true;
    }
    let git_complete = projects.iter().all(git_observation_complete);
    ProjectScanResult {
        complete: !had_read_error && git_complete,
        projects,
        status: if had_read_error {
            Some("partial-read-error".to_owned())
        } else if !git_complete {
            Some("git-probe-incomplete".to_owned())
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
        reason: "source-boundary-invalid",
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

    // These checks reject known indirect metadata before dispatch. They are not
    // a filesystem sandbox: concurrent metadata/config edits remain a boundary.
    for git in [pinned_git.as_ref(), pinned_common.as_ref()]
        .into_iter()
        .flatten()
    {
        if !indirect_metadata_safe(git) {
            return GitProbeOutcome::Failed {
                code: None,
                reason: "git-indirect-metadata-unavailable",
            };
        }
    }
    let mut command = Command::new("git");
    command
        .args([
            "--no-pager",
            "--no-optional-locks",
            // Unknown global options fail before command dispatch on older Git.
            // Keep transport denial independent of advisory lazy-fetch support.
            "--no-lazy-fetch",
            "-c",
            "protocol.allow=never",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "core.attributesFile=/dev/null",
        ])
        .arg("-C")
        .arg(format!(
            "/proc/{}/fd/{}",
            std::process::id(),
            work.as_raw_fd()
        ))
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        // Empty allowlist denies every built-in and external transport, even
        // when repository protocol.<name>.allow is always. Override inheritance.
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_PROTOCOL_FROM_USER", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_SHALLOW_FILE")
        .env_remove("GIT_REPLACE_REF_BASE")
        .env_remove("GIT_NAMESPACE")
        .env_remove("GIT_EXEC_PATH")
        .env_remove("GIT_TRACE")
        .env_remove("GIT_TRACE_SETUP")
        .env_remove("GIT_TRACE_PERFORMANCE")
        .env_remove("GIT_TRACE_PACKET")
        .env_remove("GIT_TRACE_CURL")
        .env_remove("GIT_TRACE2")
        .env_remove("GIT_TRACE2_EVENT")
        .env_remove("GIT_TRACE2_PERF")
        .env_remove("GIT_ATTR_SOURCE")
        .env_remove("GIT_EXTERNAL_DIFF")
        .env_remove("GIT_CONFIG_SYSTEM")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("LC_ALL", "C");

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
            use crate::bounded_process::BoundedCommandStatus;
            match res.status() {
                BoundedCommandStatus::Timeout => GitProbeOutcome::Timeout,
                BoundedCommandStatus::OutputLimit => GitProbeOutcome::OutputLimit,
                BoundedCommandStatus::Success => GitProbeOutcome::Success(res.stdout),
                BoundedCommandStatus::NonzeroExit | BoundedCommandStatus::SignaledExit => {
                    // Private transport text is used only to recognize these
                    // fixed Git diagnostics, never retained in evidence.
                    if res.stderr.contains("not a git repository") {
                        GitProbeOutcome::NotARepository
                    } else if res.stderr.contains("Permission denied")
                        || res.stderr.contains("permission denied")
                    {
                        GitProbeOutcome::PermissionDenied
                    } else {
                        GitProbeOutcome::Failed {
                            code: res.exit_code,
                            reason: if res.exit_code.is_some() {
                                "command-nonzero-exit"
                            } else {
                                "command-signaled"
                            },
                        }
                    }
                }
            }
        }
        Err(err) => {
            use crate::bounded_process::{classify_spawn_error, CommandSpawnFailure};
            match classify_spawn_error(&err) {
                CommandSpawnFailure::Unavailable => GitProbeOutcome::ExecutableNotFound,
                CommandSpawnFailure::PermissionDenied => GitProbeOutcome::PermissionDenied,
                CommandSpawnFailure::Other => GitProbeOutcome::Failed {
                    code: None,
                    reason: "command-execution-failed",
                },
            }
        }
    }
}

pub(super) fn indirect_metadata_safe(directory: &std::fs::File) -> bool {
    use std::os::fd::AsRawFd;
    let root = PathBuf::from(format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        directory.as_raw_fd()
    ));
    for relative in ["config", "config.worktree"] {
        match root.join(relative).symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return false,
            Ok(_) => {}
        }
        let Ok(bytes) =
            crate::source_capture::capture_from_directory(directory, Path::new(relative), 65536)
        else {
            return false;
        };
        let Ok(config) = std::str::from_utf8(&bytes) else {
            return false;
        };
        // Git accepts a UTF-8 BOM at byte zero. Inspect the same captured text
        // without that prefix so its first section cannot evade the predicate.
        // This shared path covers config and config.worktree; the capture limit
        // above still applies to all original bytes, including the BOM.
        let config = config.strip_prefix('\u{feff}').unwrap_or(config);
        if config.lines().any(|line| {
            line.trim_start()
                .to_ascii_lowercase()
                .strip_prefix('[')
                .is_some_and(|section| {
                    let section = section.trim_start();
                    // Repository attributes can select executable clean/process
                    // drivers. Reject their local configuration before any Git
                    // subprocess rather than attempting to parse shell commands.
                    section.starts_with("include") || section.starts_with("filter")
                })
        }) {
            return false;
        }
    }
    for relative in ["objects", "objects/info"] {
        match root.join(relative).symlink_metadata() {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return false,
        }
    }
    // Git can read alternate object stores outside the authorized roots.
    for relative in ["objects/info/alternates", "objects/info/http-alternates"] {
        if !matches!(root.join(relative).symlink_metadata(), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        {
            return false;
        }
    }
    true
}

pub(super) fn normalized(path: &Path) -> Option<PathBuf> {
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
pub(super) fn authorized_directory(path: &Path, roots: &[&Path]) -> Option<std::fs::File> {
    let path = normalized(path)?;
    roots.iter().find_map(|root| {
        path.strip_prefix(root)
            .ok()
            .and_then(|relative| crate::source_capture::open_directory(root, relative).ok())
    })
}
pub(super) fn pointer_bytes(path: &Path, roots: &[&Path]) -> Option<Vec<u8>> {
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
    let cwd = std::env::current_dir().unwrap_or_default();
    let absolute_roots: Vec<_> = roots
        .iter()
        .filter_map(|r| {
            normalized(&if r.is_absolute() {
                r.to_path_buf()
            } else {
                cwd.join(r)
            })
        })
        .collect();
    let roots: Vec<_> = absolute_roots.iter().map(PathBuf::as_path).collect();
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let Some(source_path) = super::git_relationships::approved_path(&path, &roots) else {
        return json!({"is_repo":null,"probe_status":"failed","branch":null,"head":null,"remote":null,"dirty":null,"detached":null});
    };
    let mut state = git_state_base_guarded(&source_path, &roots, guard);
    let relationships =
        super::git_relationships::observe(&source_path, &roots, &state, &mut |path, args| {
            if guard() {
                git_probe_authorized(path, args, &roots)
            } else {
                GitProbeOutcome::Failed {
                    code: None,
                    reason: "collection-policy-changed",
                }
            }
        });
    if state["is_repo"] == true
        && (relationships["identity_status"] != "verified"
            || relationships["upstream"]["probe_status"] != "verified")
        && state["probe_status"] == "healthy"
    {
        state["probe_status"] = json!("partial_probe_failed");
    }
    if state["is_repo"] != false {
        state["relationships"] = relationships;
    }
    state
}

fn git_state_base_guarded(path: &Path, roots: &[&Path], guard: &mut impl FnMut() -> bool) -> Value {
    let mut probe_current = |path: &Path, args: &[&str]| {
        if guard() {
            git_probe_authorized(path, args, roots)
        } else {
            GitProbeOutcome::Failed {
                code: None,
                reason: "collection-policy-changed",
            }
        }
    };
    let worktree_info = resolve_worktree_pointers_authorized(path, roots);
    let is_worktree = worktree_info.is_some() || path.join(".git").is_file();

    let probe = probe_current(path, &["rev-parse", "--is-inside-work-tree"]);
    match probe {
        GitProbeOutcome::NotARepository if !metadata_absent(path, roots) => {
            json!({"is_repo":null,"probe_status":"failed","probe_error":"git-indirect-metadata-unavailable","branch":null,"head":null,"last_commit_at":null,"remote":null,"dirty":null,"detached":null,"is_worktree":is_worktree})
        }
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
        GitProbeOutcome::OutputLimit => {
            let status = "output_limit";
            json!({"is_repo":null,"probe_status":status,"branch":null,"head":null,"last_commit_at":null,"remote":null,"dirty":null,"detached":false,"is_worktree":is_worktree})
        }
        GitProbeOutcome::Failed { reason, .. } => {
            json!({
                "is_repo": null,
                "probe_status": "failed",
                "probe_error": reason,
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
            let head_probe = probe_current(path, &["rev-parse", "--verify", "HEAD"]);
            let branch_probe = probe_current(path, &["symbolic-ref", "--short", "-q", "HEAD"]);
            let mut results = serde_json::Map::new();
            let mut head = verified_text(&head_probe, valid_head, "head", &mut results);
            let branch = verified_text(&branch_probe, valid_branch, "branch", &mut results);
            let mut detached = branch.as_ref().map(|_| false);
            if matches!(branch_probe, GitProbeOutcome::Failed { code: Some(1), .. })
                && head.is_some()
            {
                detached = Some(true);
                results.insert("branch".into(), json!("detached"));
            }
            // A missing branch ref is authoritative unborn evidence only after
            // symbolic HEAD succeeded; arbitrary HEAD errors never mean unborn.
            let mut unborn = false;
            if head.is_none() {
                if let Some(branch) = &branch {
                    if matches!(
                        head_probe,
                        GitProbeOutcome::Failed {
                            code: Some(128),
                            ..
                        }
                    ) && matches!(
                        probe_current(
                            path,
                            &[
                                "show-ref",
                                "--verify",
                                "--quiet",
                                &format!("refs/heads/{branch}")
                            ]
                        ),
                        GitProbeOutcome::Failed { code: Some(1), .. }
                    ) {
                        unborn = true;
                        head = None;
                        results.insert("head".into(), json!("unborn"));
                    }
                }
            }
            let last_commit_at = if unborn {
                results.insert("commit_time".into(), json!("not_applicable"));
                None
            } else {
                verified_text(
                    &probe_current(path, &["log", "--no-show-signature", "-1", "--format=%cI"]),
                    |value| chrono::DateTime::parse_from_rfc3339(value).is_ok(),
                    "commit_time",
                    &mut results,
                )
            };
            // config --get has a documented distinct exit1 for a missing key.
            // remote get-url's failure cannot establish absence of origin.
            let remote_probe = probe_current(path, &["config", "--get", "remote.origin.url"]);
            let remote = if matches!(remote_probe, GitProbeOutcome::Failed { code: Some(1), .. }) {
                results.insert("remote".into(), json!("not_configured"));
                None
            } else {
                let value = verified_text(
                    &remote_probe,
                    |v| sanitize_remote(v).is_some(),
                    "remote",
                    &mut results,
                );
                value.as_deref().and_then(sanitize_remote)
            };
            let status_probe =
                probe_current(path, &["status", "--porcelain", "--untracked-files=normal"]);
            let dirty = verified_text(&status_probe, valid_porcelain, "status", &mut results)
                .map(|s| !s.is_empty());
            let complete = results.values().all(|value| {
                matches!(
                    value.as_str(),
                    Some("verified" | "detached" | "unborn" | "not_applicable" | "not_configured")
                )
            });
            let mut state = json!({
                "is_repo": true,
                "probe_status": if complete { "healthy" } else if dirty.is_none() { "partial_status_failed" } else { "partial_probe_failed" },
                "probe_results": results,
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
            }
            state
        }
        GitProbeOutcome::Success(_) => {
            json!({"is_repo":null,"probe_status":"malformed_output","branch":null,"head":null,"last_commit_at":null,"remote":null,"dirty":null,"detached":false,"is_worktree":is_worktree})
        }
    }
}

fn metadata_absent(path: &Path, roots: &[&Path]) -> bool {
    let Some(root) = roots
        .iter()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())
    else {
        return false;
    };
    path.ancestors().take_while(|p| p.starts_with(root)).all(|p| matches!(p.join(".git").symlink_metadata(), Err(e) if e.kind()==std::io::ErrorKind::NotFound))
}

fn verified_text(
    probe: &GitProbeOutcome,
    valid: impl Fn(&str) -> bool,
    name: &str,
    results: &mut serde_json::Map<String, Value>,
) -> Option<String> {
    let status = match probe {
        GitProbeOutcome::Success(value) if valid(value) => {
            results.insert(name.into(), json!("verified"));
            return Some(value.clone());
        }
        GitProbeOutcome::Success(_) => "malformed_output",
        GitProbeOutcome::Timeout => "timeout",
        GitProbeOutcome::OutputLimit => "output_limit",
        GitProbeOutcome::PermissionDenied => "permission_denied",
        GitProbeOutcome::ExecutableNotFound => "missing_executable",
        GitProbeOutcome::NotARepository | GitProbeOutcome::Failed { .. } => "failed",
    };
    results.insert(name.into(), json!(status));
    None
}

pub fn git_observation_complete(project: &Value) -> bool {
    matches!(
        project["git"]["probe_status"].as_str(),
        Some("healthy" | "not_a_repo")
    )
}

pub fn merge_last_known_good_git(current_project: &mut Value, previous_project: &Value) {
    if git_observation_complete(current_project) {
        return;
    }
    let Some(current_git) = current_project.get_mut("git") else {
        return;
    };
    let Some(previous) = previous_project
        .get("git")
        .filter(|git| git["is_repo"].is_boolean())
    else {
        return;
    };
    // Negative repository evidence applies to failed detection, but its field
    // placeholders are not evidence about a newly detected repository.
    if current_git["is_repo"] == true && previous["is_repo"] != true {
        return;
    }
    let current_rel = &current_git["relationships"];
    let previous_rel = &previous["relationships"];
    if current_rel["identity_status"] == "verified"
        && previous_rel["identity_status"] == "verified"
        && !super::git_relationships::same_identity(current_rel, previous_rel)
    {
        return;
    }
    let mut preserved = false;
    let results = current_git
        .get("probe_results")
        .cloned()
        .unwrap_or(Value::Null);
    let fields = [
        ("branch", "branch"),
        ("detached", "branch"),
        ("head", "head"),
        ("last_commit_at", "commit_time"),
        ("remote", "remote"),
        ("dirty", "status"),
        ("git_dir", "metadata"),
        ("common_dir", "metadata"),
    ];
    for (field, probe) in fields {
        let verified = matches!(
            results[probe].as_str(),
            Some("verified" | "detached" | "unborn" | "not_applicable" | "not_configured")
        );
        if !verified
            && (current_git.get(field).map_or(true, Value::is_null)
                || (field == "detached" && results.is_null()))
        {
            if let Some(value) = previous.get(field).filter(|value| !value.is_null()) {
                current_git[field] = value.clone();
                preserved = true;
            }
        }
    }
    if current_git["is_repo"].is_null() {
        current_git["is_repo"] = previous["is_repo"].clone();
        preserved = true;
    }
    // Base HEAD retention must precede relationship comparison retention. The
    // relationship marker and failed probe status expose the stale comparison.
    if current_git["head"] == previous["head"] {
        if let Some(current) = current_git.get_mut("relationships") {
            preserved |= super::git_relationships::retain(current, previous_rel);
        }
    }
    current_git["last_known_good_preserved"] = json!(preserved);
    if current_git["probe_results"].is_null() {
        if let Some(classification) = previous_project.get("classification") {
            current_project["classification"] = classification.clone();
        }
    }
}

fn valid_head(head: &str) -> bool {
    matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit())
}
fn valid_branch(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 1024
        && !branch.chars().any(|c| c.is_control() || c.is_whitespace())
        && !branch.contains("..")
        && !branch.contains(['~', '^', ':', '?', '*', '[', '\\'])
        && !branch.starts_with('/')
        && !branch.ends_with('/')
        && !branch.ends_with('.')
        && !branch.contains("@{")
}
fn valid_porcelain(status: &str) -> bool {
    status.is_empty()
        || status.lines().enumerate().all(|(index, line)| {
            let valid = |b: u8| b" MADRCU?!T".contains(&b);
            let bytes = line.as_bytes();
            (bytes.len() >= 4 && valid(bytes[0]) && valid(bytes[1]) && bytes[2] == b' ')
                || (index == 0 && bytes.len() >= 3 && valid(bytes[0]) && bytes[1] == b' ')
        })
}
fn sanitize_remote(remote: &str) -> Option<String> {
    let remote = remote.trim();
    if remote.is_empty()
        || remote.len() > 4096
        || remote.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let valid_host = |host: &str| {
        !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
    };
    if let Some((scheme, remainder)) = remote.split_once("://") {
        if !["https", "http", "ssh", "git"].contains(&scheme) {
            return None;
        }
        let end = remainder.find(['/', '?', '#']).unwrap_or(remainder.len());
        let authority = remainder[..end].rsplit('@').next()?;
        if !valid_host(authority) {
            return None;
        }
        let suffix = &remainder[end..];
        let path_end = suffix.find(['?', '#']).unwrap_or(suffix.len());
        return Some(format!("{scheme}://{authority}{}", &suffix[..path_end]));
    }
    // Preserve the standard scp-style remote; arbitrary local paths/output are private.
    let (authority, path) = remote.split_once(':')?;
    let (user, host) = authority.split_once('@')?;
    if user != "git" || !valid_host(host) || path.is_empty() || path.contains(['?', '#']) {
        return None;
    }
    Some(format!("git@{host}:{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn f03b03_git_failure_never_discloses_raw_diagnostic() {
        let root = tempdir().unwrap();
        assert!(Command::new("git")
            .arg("init")
            .arg("--quiet")
            .arg(root.path())
            .status()
            .unwrap()
            .success());
        fs::write(root.path().join(".git/config"), "[f03b03-private-canary\n").unwrap();
        let state = git_state(root.path());
        assert_eq!(state["probe_status"], "failed");
        assert!(!state.to_string().contains("f03b03-private-canary"));
        assert_eq!(state["probe_error"], "command-nonzero-exit");
    }

    #[test]
    fn f03b03_git_local_config_include_is_not_followed() {
        let root = tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        assert!(Command::new("git")
            .arg("init")
            .arg("--quiet")
            .arg(&repo)
            .status()
            .unwrap()
            .success());
        fs::write(
            root.path().join("outside-config"),
            "[remote \"origin\"]\nurl=https://f03b03-outside.example/repo\n",
        )
        .unwrap();
        fs::write(
            repo.join(".git/config"),
            "[include]\npath=../../outside-config\n",
        )
        .unwrap();
        let state = git_state(&repo);
        assert_eq!(state["probe_error"], "git-indirect-metadata-unavailable");
        assert!(!state.to_string().contains("f03b03-outside"));
    }

    #[test]
    fn f03b03_contained_submodule_dirty_status_is_preserved() {
        let root = tempdir().unwrap();
        let repo = root.path().join("repo");
        let sub = repo.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let run = |dir: &Path, args: &[&str]| {
            assert!(Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.test")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.test")
                .status()
                .unwrap()
                .success());
        };
        run(&repo, &["init", "--quiet"]);
        run(&sub, &["init", "--quiet"]);
        fs::write(sub.join("file"), "first").unwrap();
        run(&sub, &["add", "file"]);
        run(&sub, &["commit", "--quiet", "-m", "fixture"]);
        let hash = Command::new("git")
            .arg("-C")
            .arg(&sub)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let hash = String::from_utf8(hash.stdout).unwrap();
        run(
            &repo,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{},sub", hash.trim()),
            ],
        );
        run(&repo, &["commit", "--quiet", "-m", "fixture"]);
        fs::write(sub.join("file"), "changed").unwrap();
        let state = git_state(&repo);
        assert_eq!(state["probe_status"], "healthy");
        assert_eq!(state["dirty"], true);
    }

    #[test]
    fn review03b03_git_status_cannot_execute_local_clean_or_process_filters() {
        use std::os::unix::fs::PermissionsExt;
        let mut executed = Vec::new();
        let mut outcomes = Vec::new();
        for driver in ["clean", "process"] {
            let root = tempdir().unwrap();
            let run = |args: &[&str]| {
                assert!(Command::new("git")
                    .arg("-C")
                    .arg(root.path())
                    .args(args)
                    .env("GIT_AUTHOR_NAME", "Fixture")
                    .env("GIT_AUTHOR_EMAIL", "fixture@example.test")
                    .env("GIT_COMMITTER_NAME", "Fixture")
                    .env("GIT_COMMITTER_EMAIL", "fixture@example.test")
                    .status()
                    .unwrap()
                    .success());
            };
            run(&["init", "--quiet"]);
            fs::write(root.path().join("tracked"), "first").unwrap();
            fs::write(
                root.path().join(".gitattributes"),
                "tracked filter=fixture\n",
            )
            .unwrap();
            run(&["add", "tracked", ".gitattributes"]);
            run(&["commit", "--quiet", "-m", "fixture"]);
            let marker = root.path().join("executed");
            let filter = root.path().join("filter");
            fs::write(
                &filter,
                format!("#!/bin/sh\nprintf x >> '{}'\nexit 1\n", marker.display()),
            )
            .unwrap();
            fs::set_permissions(&filter, fs::Permissions::from_mode(0o700)).unwrap();
            run(&[
                "config",
                &format!("filter.fixture.{driver}"),
                filter.to_str().unwrap(),
            ]);
            fs::write(root.path().join("tracked"), "other").unwrap();
            fs::File::open(root.path().join("tracked"))
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(2))
                .unwrap();
            let state = git_state(root.path());
            if marker.exists() {
                executed.push(driver);
            }
            outcomes.push(state);
        }
        assert!(
            executed.is_empty(),
            "Git status executed configured filters: {executed:?}"
        );
        for state in outcomes {
            assert_eq!(state["probe_error"], "git-indirect-metadata-unavailable");
        }
    }

    #[test]
    fn review03b03_log_signature_configuration_cannot_execute_gpg() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        use std::process::Stdio;
        let root = tempdir().unwrap();
        let run = |args: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(root.path())
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        run(&["init", "--quiet"]);
        let tree = Command::new("git")
            .arg("-C")
            .arg(root.path())
            .arg("mktree")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(tree.status.success());
        let tree = String::from_utf8(tree.stdout).unwrap();
        let commit = format!("tree {}\nauthor Fixture <fixture@example.test> 1 +0000\ncommitter Fixture <fixture@example.test> 1 +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n synthetic\n -----END PGP SIGNATURE-----\n\nfixture\n",tree.trim());
        let mut writer = Command::new("git")
            .arg("-C")
            .arg(root.path())
            .args(["hash-object", "-t", "commit", "--stdin", "-w"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writer
            .stdin
            .take()
            .unwrap()
            .write_all(commit.as_bytes())
            .unwrap();
        let output = writer.wait_with_output().unwrap();
        assert!(output.status.success());
        let hash = String::from_utf8(output.stdout).unwrap();
        run(&["update-ref", "HEAD", hash.trim()]);
        let marker = root.path().join("signature-executed");
        let gpg = root.path().join("synthetic-gpg");
        fs::write(
            &gpg,
            format!("#!/bin/sh\nprintf x >> '{}'\nexit 1\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&gpg, fs::Permissions::from_mode(0o700)).unwrap();
        run(&["config", "gpg.program", gpg.to_str().unwrap()]);
        run(&["config", "log.showSignature", "true"]);
        let _ = Command::new("git")
            .arg("-C")
            .arg(root.path())
            .args(["log", "-1", "--format=%cI"])
            .output()
            .unwrap();
        assert!(
            marker.exists(),
            "positive control must exercise configured gpg executable"
        );
        fs::remove_file(&marker).unwrap();
        let state = git_state(root.path());
        assert!(
            !marker.exists(),
            "metadata-only log must not execute signature helper"
        );
        assert!(state["last_commit_at"].is_string());
    }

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
