use crate::bounded_process::{run_bounded, DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_TIMEOUT};
use crate::config::{resolved_nvm_root, resolved_rustup_root, resolved_uv_root, ProvenanceConfig};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq)]
pub struct CollectorResult {
    pub collector_id: String,
    pub complete: bool,
    pub states: Vec<Value>,
    pub status: Option<String>,
}

impl CollectorResult {
    pub fn disabled(collector_id: &str) -> Self {
        Self {
            collector_id: collector_id.to_owned(),
            complete: true,
            states: Vec::new(),
            status: Some("disabled".to_owned()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeSpec {
    pub name: &'static str,
    pub executables: &'static [&'static str],
    pub version_args: &'static [&'static str],
}

pub const DEFAULT_RUNTIME_SPECS: &[RuntimeSpec] = &[
    RuntimeSpec {
        name: "git",
        executables: &["git"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "python3",
        executables: &["python3"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "node",
        executables: &["node"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "npm",
        executables: &["npm"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "rustc",
        executables: &["rustc"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "cargo",
        executables: &["cargo"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "rustup",
        executables: &["rustup"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "uv",
        executables: &["uv"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "github-cli",
        executables: &["gh"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "ollama",
        executables: &["ollama"],
        version_args: &["--version"],
    },
    RuntimeSpec {
        name: "godot",
        executables: &["godot4", "godot"],
        version_args: &["--version"],
    },
];

pub fn probe_version(executable: &Path, args: &[&str]) -> (Option<String>, Option<String>) {
    if !executable.is_file() {
        return (None, Some("probe-missing".to_owned()));
    }

    let mut command = Command::new(executable);
    command
        .args(args)
        .env("MISE_AUTO_INSTALL", "false")
        .env("MISE_NOT_FOUND_AUTO_INSTALL", "false")
        .env("MISE_YES", "false");
    let output = match run_bounded(command, DEFAULT_TIMEOUT, DEFAULT_MAX_OUTPUT_BYTES) {
        Ok(output) => output,
        Err(error) => {
            return (
                None,
                Some(
                    match error.kind() {
                        std::io::ErrorKind::PermissionDenied => "probe-permission",
                        std::io::ErrorKind::NotFound => "probe-missing",
                        _ => "probe-error",
                    }
                    .to_owned(),
                ),
            )
        }
    };
    let failure = if output.overflow {
        Some("probe-output-limit")
    } else if output.timed_out {
        Some("probe-timeout")
    } else if !output.success {
        Some("probe-failed")
    } else {
        None
    };
    if let Some(failure) = failure {
        return (None, Some(failure.to_owned()));
    }
    let raw = if output.stdout.trim().is_empty() {
        &output.stderr
    } else {
        &output.stdout
    };
    if raw.trim().is_empty() {
        return (None, Some("probe-empty".to_owned()));
    }
    match structural_version(raw) {
        Some(version) => (Some(version), None),
        None => (None, Some("probe-malformed".to_owned())),
    }
}

// Keep only a known product label and a structural version. Build annotations,
// warnings and diagnostic suffixes are never ordinary runtime evidence.
pub(crate) fn structural_version(raw: &str) -> Option<String> {
    if !raw.is_ascii()
        || raw
            .bytes()
            .any(|b| b.is_ascii_control() && !matches!(b, b'\n' | b'\r' | b'\t'))
    {
        return None;
    }
    let line = raw.lines().next()?.trim();
    let prefixes = [
        "git version ",
        "Python ",
        "rustc ",
        "cargo ",
        "rustup ",
        "uv ",
        "gh version ",
        "ollama version is ",
        "ollama version ",
        "Demo ",
        "Demo-",
    ];
    let (prefix, remainder) = prefixes
        .iter()
        .find_map(|prefix| line.strip_prefix(prefix).map(|rest| (*prefix, rest)))
        .unwrap_or(("", line));
    let version = remainder.split_whitespace().next()?;
    if version.len() > 100 || !version_token(version) {
        return None;
    }
    let annotation = remainder.strip_prefix(version)?.trim();
    let safe_annotation = annotation
        .strip_prefix('(')
        .and_then(|value| value.strip_suffix(')'))
        .is_some_and(|value| {
            let fields = value.split_whitespace().collect::<Vec<_>>();
            match fields.as_slice() {
                [date] => structural_date(date),
                [hash, date] => {
                    (7..=40).contains(&hash.len())
                        && hash.bytes().all(|b| b.is_ascii_hexdigit())
                        && structural_date(date)
                }
                _ => false,
            }
        });
    Some(if safe_annotation {
        format!("{prefix}{version} {annotation}")
    } else {
        format!("{prefix}{version}")
    })
}

fn structural_date(value: &str) -> bool {
    value.len() == 10
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

fn version_token(token: &str) -> bool {
    let token = token.strip_prefix('v').unwrap_or(token);
    let token = token.strip_suffix('+').unwrap_or(token);
    let parts = token.split(['.', '-', '+']).collect::<Vec<_>>();
    if parts.len() < 2 || !parts[0].bytes().all(|b| b.is_ascii_digit()) || parts[0].is_empty() {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && (part.bytes().all(|b| b.is_ascii_digit())
                || ["a", "b", "rc", "alpha", "beta", "dev"]
                    .iter()
                    .any(|prefix| {
                        part.strip_prefix(prefix).is_some_and(|rest| {
                            !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
                        })
                    })
                || [
                    "nightly", "stable", "official", "dev", "windows", "msvc", "gnu",
                ]
                .contains(part)
                || (part.len() >= 7
                    && part.len() <= 40
                    && part.bytes().all(|b| b.is_ascii_hexdigit()))
                || part.find(|c: char| !c.is_ascii_digit()).is_some_and(|at| {
                    at > 0
                        && ["a", "b", "rc"].iter().any(|prefix| {
                            part[at..].strip_prefix(prefix).is_some_and(|rest| {
                                !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
                            })
                        })
                }))
    })
}

pub fn scan_path_runtimes(specs: &[RuntimeSpec], search_path: Option<&str>) -> Vec<Value> {
    scan_path_runtimes_guarded(specs, search_path, || Ok(())).unwrap_or_default()
}

pub fn scan_path_runtimes_guarded(
    specs: &[RuntimeSpec],
    search_path: Option<&str>,
    guard: impl FnMut() -> Result<(), crate::authorization::AuthorizationError>,
) -> Result<Vec<Value>, crate::authorization::AuthorizationError> {
    scan_path_runtime_collection_guarded(specs, search_path, guard).map(|result| result.states)
}

pub fn scan_path_runtime_collection_guarded(
    specs: &[RuntimeSpec],
    search_path: Option<&str>,
    mut guard: impl FnMut() -> Result<(), crate::authorization::AuthorizationError>,
) -> Result<CollectorResult, crate::authorization::AuthorizationError> {
    let path_value = search_path
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| env::var("PATH").unwrap_or_default());
    let mut states: Vec<Value> = Vec::new();
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    let mut discovery_complete = true;

    for spec in specs {
        for executable in spec.executables {
            let (candidates, complete) = find_executables(executable, &path_value);
            discovery_complete &= complete;
            for (index, path) in candidates.into_iter().enumerate() {
                let real_path = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                let key = (
                    spec.name.to_owned(),
                    real_path.to_string_lossy().into_owned(),
                );
                if let Some(existing) = seen.get(&key) {
                    if index == 0 {
                        states[*existing]["active_on_path"] = Value::Bool(true);
                    }
                    continue;
                }
                seen.insert(key, states.len());
                guard()?;
                states.push(runtime_state(spec, &path, &real_path, index == 0));
            }
        }
    }

    states.sort_by(|left, right| {
        let left_name = left.get("name").and_then(Value::as_str).unwrap_or_default();
        let right_name = right
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let left_path = left
            .get("executable_path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let right_path = right
            .get("executable_path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        left_name
            .cmp(right_name)
            .then_with(|| left_path.cmp(right_path))
    });
    guard()?;
    let mut result = runtime_result("path", states, discovery_complete);
    if !discovery_complete {
        result.status = Some("not-readable".to_owned());
    }
    Ok(result)
}

pub fn collect_nvm(config: &ProvenanceConfig) -> CollectorResult {
    collect_nvm_guarded(config, || true)
}

pub fn collect_nvm_guarded(
    config: &ProvenanceConfig,
    mut guard: impl FnMut() -> bool,
) -> CollectorResult {
    if !config.nvm_enabled {
        return CollectorResult::disabled("nvm");
    }

    let root = resolved_nvm_root(config);
    match root.try_exists() {
        Ok(false) => return empty_result("nvm", true, "not-installed"),
        Err(_) => return empty_result("nvm", false, "not-readable"),
        Ok(true) => {}
    }
    if !readable_directory(&root) {
        return empty_result("nvm", false, "not-readable");
    }

    let versions_root = root.join("versions").join("node");
    match versions_root.try_exists() {
        Ok(false) => return empty_result("nvm", true, "no-node-versions"),
        Err(_) => return empty_result("nvm", false, "not-readable"),
        Ok(true) => {}
    }
    let installations = match sorted_directories(&versions_root) {
        Ok(paths) => paths,
        Err(_) => return empty_result("nvm", false, "not-readable"),
    };

    let mut states = Vec::new();
    let mut discovery_complete = true;
    for install_root in installations {
        if !guard() {
            return empty_result("managed-runtime", false, "collection-policy-changed");
        }
        let executable = install_root.join("bin").join("node");
        if !executable.is_file() {
            discovery_complete = false;
            continue;
        }
        if !fs::canonicalize(&executable).is_ok_and(|p| p.starts_with(&root)) {
            discovery_complete = false;
            continue;
        }
        let (version, probe_status) = probe_version(&executable, &["--version"]);
        states.push(json!({
            "kind": "node",
            "name": "node",
            "version": version,
            "manager": "nvm",
            "scope": "user",
            "source": "nvm",
            "install_root": install_root.to_string_lossy(),
            "executable_path": executable.to_string_lossy(),
            "real_path": canonical_text(&executable),
            "project": null,
            "active_on_path": false,
            "provenance_hint": "nvm",
            "probe_status": probe_status,
        }));
    }

    runtime_result("nvm", states, discovery_complete)
}

pub fn collect_uv_pythons(config: &ProvenanceConfig) -> CollectorResult {
    collect_uv_pythons_guarded(config, || true)
}

pub fn collect_uv_pythons_guarded(
    config: &ProvenanceConfig,
    mut guard: impl FnMut() -> bool,
) -> CollectorResult {
    if !config.uv_enabled {
        return CollectorResult::disabled("uv");
    }

    let root = resolved_uv_root(config);
    match root.try_exists() {
        Ok(false) => return empty_result("uv", true, "not-installed"),
        Err(_) => return empty_result("uv", false, "not-readable"),
        Ok(true) => {}
    }
    let installations = match sorted_directories(&root) {
        Ok(paths) => paths,
        Err(_) => return empty_result("uv", false, "not-readable"),
    };

    let mut states = Vec::new();
    let mut discovery_complete = true;
    for install_root in installations {
        if !guard() {
            return empty_result("managed-runtime", false, "collection-policy-changed");
        }
        let executable = match python_executable(&install_root) {
            Ok(Some(executable)) => executable,
            Ok(None) => {
                discovery_complete = false;
                continue;
            }
            Err(_) => return empty_result("uv", false, "not-readable"),
        };
        if !fs::canonicalize(&executable).is_ok_and(|p| p.starts_with(&root)) {
            discovery_complete = false;
            continue;
        }
        let (version, probe_status) = probe_version(&executable, &["--version"]);
        states.push(json!({
            "kind": "python",
            "name": "python3",
            "version": version,
            "manager": "uv",
            "scope": "user",
            "source": "uv",
            "install_root": install_root.to_string_lossy(),
            "executable_path": executable.to_string_lossy(),
            "real_path": canonical_text(&executable),
            "project": null,
            "active_on_path": false,
            "provenance_hint": "uv",
            "probe_status": probe_status,
        }));
    }

    runtime_result("uv", states, discovery_complete)
}

pub fn collect_rustup_toolchains(config: &ProvenanceConfig) -> CollectorResult {
    collect_rustup_toolchains_guarded(config, || true)
}

pub fn collect_rustup_toolchains_guarded(
    config: &ProvenanceConfig,
    mut guard: impl FnMut() -> bool,
) -> CollectorResult {
    if !config.rustup_enabled {
        return CollectorResult::disabled("rustup");
    }

    let root = resolved_rustup_root(config);
    match root.try_exists() {
        Ok(false) => return empty_result("rustup", true, "not-installed"),
        Err(_) => return empty_result("rustup", false, "not-readable"),
        Ok(true) => {}
    }
    if !readable_directory(&root) {
        return empty_result("rustup", false, "not-readable");
    }

    let toolchains_root = root.join("toolchains");
    match toolchains_root.try_exists() {
        Ok(false) => return empty_result("rustup", true, "no-toolchains"),
        Err(_) => return empty_result("rustup", false, "not-readable"),
        Ok(true) => {}
    }
    let toolchains = match sorted_directories(&toolchains_root) {
        Ok(paths) => paths,
        Err(_) => return empty_result("rustup", false, "not-readable"),
    };

    let mut states = Vec::new();
    let mut discovery_complete = true;
    for install_root in toolchains {
        if !guard() {
            return empty_result("managed-runtime", false, "collection-policy-changed");
        }
        let rustc = install_root.join("bin").join("rustc");
        if !rustc.is_file() {
            discovery_complete = false;
            continue;
        }
        let cargo = install_root.join("bin").join("cargo");
        if !fs::canonicalize(&rustc).is_ok_and(|p| p.starts_with(&root))
            || cargo.symlink_metadata().is_ok()
                && !fs::canonicalize(&cargo).is_ok_and(|p| p.starts_with(&root))
        {
            discovery_complete = false;
            continue;
        }
        let (rustc_version, rustc_status) = probe_version(&rustc, &["--version"]);
        if !guard() {
            return empty_result("rustup", false, "collection-policy-changed");
        }
        let (cargo_version, cargo_status) = probe_version(&cargo, &["--version"]);
        states.push(json!({
            "kind": "rust",
            "name": "rust-toolchain",
            "version": rustc_version,
            "cargo_version": cargo_version,
            "toolchain": install_root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
            "manager": "rustup",
            "scope": "user",
            "source": "rustup",
            "install_root": install_root.to_string_lossy(),
            "executable_path": rustc.to_string_lossy(),
            "real_path": canonical_text(&rustc),
            "project": null,
            "active_on_path": false,
            "provenance_hint": "rustup-toolchain",
            "probe_status": rustc_status,
            "cargo_probe_status": cargo_status,
        }));
    }

    runtime_result("rustup", states, discovery_complete)
}

pub fn collect_project_python_environments(
    projects: &[Value],
    names: &[String],
) -> CollectorResult {
    collect_project_python_environments_guarded(projects, names, || true)
}

pub fn collect_project_python_environments_guarded(
    projects: &[Value],
    names: &[String],
    mut guard: impl FnMut() -> bool,
) -> CollectorResult {
    let mut states = Vec::new();
    let mut complete = true;
    let mut status = None;

    for project in projects {
        if !guard() {
            return empty_result(
                "project-python-environments",
                false,
                "collection-policy-changed",
            );
        }
        let Some(project_object) = project.as_object() else {
            continue;
        };
        let Some(project_name) = project_object.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(project_path) = project_object.get("path").and_then(Value::as_str) else {
            continue;
        };
        let project_path = PathBuf::from(project_path);
        if !readable_directory(&project_path) {
            complete = false;
            status = Some("project-not-readable".to_owned());
            continue;
        }

        for name in names {
            let environment = project_path.join(name);
            match environment.try_exists() {
                Ok(false) => continue,
                Err(_) => {
                    complete = false;
                    status = Some("environment-not-readable".to_owned());
                    continue;
                }
                Ok(true) => {}
            }
            if crate::source_capture::validate_directory(&project_path, Path::new(name)).is_err()
                || !readable_directory(&environment)
            {
                complete = false;
                status = Some("environment-not-readable".to_owned());
                continue;
            }

            let executable = match project_python_executable(&environment) {
                Ok(executable) => executable,
                Err(_) => {
                    complete = false;
                    status = Some("environment-not-readable".to_owned());
                    continue;
                }
            };
            let has_config = if executable.is_none() {
                match fs::metadata(environment.join("pyvenv.cfg")) {
                    Ok(metadata) => metadata.is_file(),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                    Err(_) => {
                        complete = false;
                        status = Some("environment-not-readable".to_owned());
                        continue;
                    }
                }
            } else {
                false
            };
            if executable.is_none() && !has_config {
                continue;
            }

            let (version, probe_status, executable_path, real_path) = match executable {
                Some(executable) => {
                    if !guard() {
                        return empty_result(
                            "project-python-environments",
                            false,
                            "collection-policy-changed",
                        );
                    }
                    let (version, probe_status) = probe_version(&executable, &["--version"]);
                    (
                        version,
                        probe_status,
                        Some(executable.to_string_lossy().into_owned()),
                        Some(canonical_text(&executable)),
                    )
                }
                None => (None, Some("probe-missing".to_owned()), None, None),
            };

            if probe_status.is_some() {
                complete = false;
                status = probe_status.clone();
            }
            states.push(json!({
                "kind": "python",
                "name": "python3",
                "version": version,
                "manager": "venv",
                "scope": "project",
                "source": "project-venv",
                "install_root": environment.to_string_lossy(),
                "executable_path": executable_path,
                "real_path": real_path,
                "project": project_name,
                "active_on_path": false,
                "provenance_hint": "project-venv",
                "probe_status": probe_status,
            }));
        }
    }

    states.sort_by(|left, right| {
        let left_project = left
            .get("project")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let right_project = right
            .get("project")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let left_root = left
            .get("install_root")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let right_root = right
            .get("install_root")
            .and_then(Value::as_str)
            .unwrap_or_default();
        left_project
            .cmp(right_project)
            .then_with(|| left_root.cmp(right_root))
    });

    CollectorResult {
        collector_id: "project-python-environments".to_owned(),
        complete,
        states,
        status,
    }
}

fn find_executables(name: &str, search_path: &str) -> (Vec<PathBuf>, bool) {
    let mut complete = true;
    let candidates = env::split_paths(search_path)
        .filter(|directory| !directory.as_os_str().is_empty())
        .map(|directory| directory.join(name))
        .filter(|candidate| match fs::metadata(candidate) {
            Ok(metadata) => metadata.is_file() && metadata.permissions().mode() & 0o111 != 0,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => {
                complete = false;
                false
            }
        })
        .collect();
    (candidates, complete)
}

fn runtime_state(spec: &RuntimeSpec, path: &Path, real_path: &Path, active: bool) -> Value {
    let (version, probe_status) = probe_version(path, spec.version_args);
    let provenance_hint = provenance_for_path(path);
    let manager = manager_for_path(&provenance_hint);
    json!({
        "kind": kind_for_name(spec.name),
        "name": spec.name,
        "executable_path": path.to_string_lossy(),
        "real_path": real_path.to_string_lossy(),
        "version": version,
        "manager": manager,
        "scope": scope_for_path(path),
        "source": "path",
        "install_root": install_root(path, real_path, &manager),
        "project": null,
        "active_on_path": active,
        "provenance_hint": provenance_hint,
        "probe_status": probe_status,
    })
}

fn kind_for_name(name: &str) -> &str {
    if name == "python3" {
        "python"
    } else {
        name
    }
}

fn scope_for_path(path: &Path) -> &'static str {
    let text = path.to_string_lossy();
    if text.starts_with("/usr/") || text.starts_with("/bin/") || text.starts_with("/sbin/") {
        return "system";
    }
    if let Ok(home) = env::var("HOME") {
        if !home.is_empty() && path.starts_with(home) {
            return "user";
        }
    }
    "custom"
}

fn provenance_for_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if text.contains("/.cargo/bin/") {
        "rustup-or-cargo"
    } else if text.contains("/.nvm/") {
        "nvm"
    } else if text.contains("/.local/share/uv/") {
        "uv"
    } else if text.starts_with("/snap/bin/") {
        "snap"
    } else if text.starts_with("/usr/") || text.starts_with("/bin/") || text.starts_with("/sbin/") {
        "system-path"
    } else {
        "path"
    }
    .to_owned()
}

fn manager_for_path(provenance_hint: &str) -> String {
    match provenance_hint {
        "system-path" => "system",
        "nvm" => "nvm",
        "uv" => "uv",
        "rustup-or-cargo" => "rustup",
        "snap" => "snap",
        _ => "path",
    }
    .to_owned()
}

fn install_root(path: &Path, real_path: &Path, manager: &str) -> String {
    if manager == "system" {
        if real_path.to_string_lossy().starts_with("/usr/") {
            return "/usr".to_owned();
        }
        return "/".to_owned();
    }
    if matches!(manager, "nvm" | "uv") {
        return path
            .parent()
            .and_then(Path::parent)
            .unwrap_or_else(|| path.parent().unwrap_or(path))
            .to_string_lossy()
            .into_owned();
    }
    if manager == "rustup" && path.to_string_lossy().contains("/.cargo/bin/") {
        return path
            .parent()
            .and_then(Path::parent)
            .unwrap_or_else(|| path.parent().unwrap_or(path))
            .to_string_lossy()
            .into_owned();
    }
    path.parent().unwrap_or(path).to_string_lossy().into_owned()
}

fn python_executable(install_root: &Path) -> std::io::Result<Option<PathBuf>> {
    python_executable_candidates(&install_root.join("bin"), &["python3", "python"])
}

fn project_python_executable(environment: &Path) -> std::io::Result<Option<PathBuf>> {
    python_executable_candidates(&environment.join("bin"), &["python", "python3"])
}

fn python_executable_candidates(
    bin_dir: &Path,
    aliases: &[&str],
) -> std::io::Result<Option<PathBuf>> {
    for alias in aliases {
        let candidate = bin_dir.join(alias);
        if executable_file_checked(&candidate)? {
            return Ok(Some(candidate));
        }
    }
    versioned_python_executable(bin_dir)
}

fn versioned_python_executable(bin_dir: &Path) -> std::io::Result<Option<PathBuf>> {
    let entries = match fs::read_dir(bin_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut candidates = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("python3."))
            && executable_file_checked(&path)?
        {
            candidates.push(path);
        }
    }
    candidates.sort();
    Ok(candidates.into_iter().next())
}

fn executable_file_checked(path: &Path) -> std::io::Result<bool> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_file() && metadata.permissions().mode() & 0o111 != 0),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn sorted_directories(root: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
    crate::source_capture::validate_directory(root, Path::new(""))?;
    let entries = fs::read_dir(root)?
        .take(257)
        .collect::<Result<Vec<_>, _>>()?;
    if entries.len() > 256 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut paths = entries
        .into_iter()
        .map(|entry| {
            let path = entry.path();
            fs::symlink_metadata(&path).and_then(|metadata| {
                if metadata.file_type().is_symlink() {
                    Err(std::io::ErrorKind::PermissionDenied.into())
                } else {
                    Ok(metadata.is_dir().then_some(path))
                }
            })
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    if paths.len() > 256 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    paths.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    Ok(paths)
}

fn readable_directory(path: &Path) -> bool {
    path.is_dir() && fs::read_dir(path).is_ok()
}

fn canonical_text(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn runtime_result(
    collector: &str,
    states: Vec<Value>,
    discovery_complete: bool,
) -> CollectorResult {
    let status = states
        .iter()
        .find_map(|state| {
            ["probe_status", "cargo_probe_status"]
                .iter()
                .find_map(|field| {
                    state
                        .get(field)
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                })
        })
        .or_else(|| (!discovery_complete).then(|| "probe-missing".to_owned()));
    CollectorResult {
        collector_id: collector.to_owned(),
        complete: status.is_none(),
        states,
        status,
    }
}

fn empty_result(collector_id: &str, complete: bool, status: &str) -> CollectorResult {
    CollectorResult {
        collector_id: collector_id.to_owned(),
        complete,
        states: Vec::new(),
        status: Some(status.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::io::Write;
    use tempfile::tempdir;

    fn write_executable(path: &Path, output: &str, exit_code: i32) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(path).unwrap();
        writeln!(file, "#!/bin/sh").unwrap();
        writeln!(file, "printf '%s\\n' '{}'", output).unwrap();
        writeln!(file, "exit {exit_code}").unwrap();
        drop(file);
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn probe_version_disables_mise_auto_install_while_preserving_installed_and_failure_reporting() {
        let dir = tempdir().unwrap();

        let available = dir.path().join("available-tool");
        fs::write(
            &available,
            "#!/bin/sh\nif [ \"$MISE_AUTO_INSTALL\" = \"false\" ] && [ \"$MISE_NOT_FOUND_AUTO_INSTALL\" = \"false\" ] && [ \"$MISE_YES\" = \"false\" ]; then\n  echo \"Python 3.13.7\"\n  exit 0\nfi\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&available, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            probe_version(&available, &["--version"]),
            (Some("Python 3.13.7".to_owned()), None)
        );

        let marker = dir.path().join("auto-installed-marker");
        let missing_runtime_shim = dir.path().join("shim-tool");
        fs::write(
            &missing_runtime_shim,
            format!(
                "#!/bin/sh\nif [ \"$MISE_AUTO_INSTALL\" = \"false\" ] && [ \"$MISE_NOT_FOUND_AUTO_INSTALL\" = \"false\" ] && [ \"$MISE_YES\" = \"false\" ]; then\n  exit 1\nfi\ntouch {}\nexit 0\n",
                marker.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&missing_runtime_shim, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            probe_version(&missing_runtime_shim, &["--version"]),
            (None, Some("probe-failed".to_owned()))
        );
        assert!(
            !marker.exists(),
            "probe must not trigger auto-install side effect"
        );

        let absent = dir.path().join("absent-tool");
        assert_eq!(
            probe_version(&absent, &["--version"]),
            (None, Some("probe-missing".to_owned()))
        );
    }

    #[test]
    fn f06_path_failure_is_reported_and_installed() {
        let root = tempdir().unwrap();
        write_executable(&root.path().join("node"), "PRIVATE_RUNTIME_CANARY", 1);
        let states = scan_path_runtimes(
            &DEFAULT_RUNTIME_SPECS[2..3],
            Some(root.path().to_str().unwrap()),
        );
        assert_eq!(states.len(), 1);
        assert!(states[0]["version"].is_null());
        assert_eq!(states[0]["probe_status"], "probe-failed");
    }

    #[test]
    fn f06_only_first_path_candidate_is_active() {
        let root = tempdir().unwrap();
        let first = root.path().join("first");
        let second = root.path().join("second");
        write_executable(&first.join("node"), "v22.0.0", 0);
        write_executable(&second.join("node"), "v24.0.0", 0);
        let path = env::join_paths([&first, &second]).unwrap();
        let states = scan_path_runtimes(&DEFAULT_RUNTIME_SPECS[2..3], Some(path.to_str().unwrap()));
        assert_eq!(states.len(), 2);
        assert_eq!(
            states
                .iter()
                .filter(|s| s["active_on_path"] == true)
                .count(),
            1
        );
        assert!(states.iter().any(|s| s["executable_path"]
            == first.join("node").to_str().unwrap()
            && s["active_on_path"] == true));
    }

    #[test]
    fn f06_failed_manager_probe_is_incomplete() {
        let root = tempdir().unwrap();
        write_executable(
            &root.path().join("versions/node/v22/bin/node"),
            "PRIVATE_RUNTIME_CANARY",
            1,
        );
        let result = collect_nvm(&ProvenanceConfig {
            nvm_root: Some(root.path().to_path_buf()),
            ..ProvenanceConfig::default()
        });
        assert_eq!(result.states.len(), 1);
        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("probe-failed"));
    }

    #[test]
    fn f06_successful_probe_rejects_arbitrary_output_and_keeps_versions() {
        let root = tempdir().unwrap();
        let executable = root.path().join("node");
        write_executable(&executable, "PRIVATE_RUNTIME_CANARY", 0);
        let (version, status) = probe_version(&executable, &["--version"]);
        assert!(version.is_none());
        assert_eq!(status.as_deref(), Some("probe-malformed"));
        for expected in [
            "Python 3.14.4",
            "v22.13.0",
            "cargo 1.90.0",
            "rustc 1.90.0",
            "git version 2.49.0",
            "3.14.0",
        ] {
            write_executable(&executable, expected, 0);
            assert_eq!(
                probe_version(&executable, &["--version"]).0.as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn f06_unavailable_manager_root_does_not_report_removal() {
        let root = tempdir().unwrap();
        let unavailable = root.path().join("loop");
        std::os::unix::fs::symlink(&unavailable, &unavailable).unwrap();
        let config = ProvenanceConfig {
            nvm_root: Some(unavailable.clone()),
            uv_root: Some(unavailable.clone()),
            rustup_root: Some(unavailable),
            ..ProvenanceConfig::default()
        };
        for result in [
            collect_nvm(&config),
            collect_uv_pythons(&config),
            collect_rustup_toolchains(&config),
        ] {
            assert!(!result.complete);
            assert_eq!(result.status.as_deref(), Some("not-readable"));
        }
    }

    #[test]
    fn f06_partial_uv_installation_does_not_authorize_removal() {
        let root = tempdir().unwrap();
        let installation = root.path().join("cpython-test");
        fs::create_dir_all(&installation).unwrap();
        fs::write(installation.join("bin"), "not a directory").unwrap();
        let result = collect_uv_pythons(&ProvenanceConfig {
            uv_root: Some(root.path().to_path_buf()),
            ..ProvenanceConfig::default()
        });
        assert!(!result.complete);
    }

    #[test]
    fn f06_path_alias_deduplication_retains_active_resolution() {
        let root = tempdir().unwrap();
        let first = root.path().join("first");
        let second = root.path().join("second");
        write_executable(&first.join("godot4"), "4.4.stable.official.4c311cbee", 0);
        write_executable(&second.join("godot4"), "4.5.stable.official.4c311cbee", 0);
        std::os::unix::fs::symlink(second.join("godot4"), first.join("godot")).unwrap();
        let path = env::join_paths([&first, &second]).unwrap();
        let states =
            scan_path_runtimes(&DEFAULT_RUNTIME_SPECS[10..11], Some(path.to_str().unwrap()));
        assert_eq!(states.len(), 2);
        assert!(states.iter().all(|state| state["active_on_path"] == true));
    }

    #[test]
    fn f06_non_utf8_and_oversized_version_output_are_structured_failures() {
        let root = tempdir().unwrap();
        let executable = root.path().join("node");
        fs::write(&executable, "#!/bin/sh\nprintf '\\377'\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            probe_version(&executable, &[]),
            (None, Some("probe-malformed".to_owned()))
        );
        fs::write(
            &executable,
            "#!/bin/sh\nwhile :; do printf 'PRIVATE_RUNTIME_CANARY'; done\n",
        )
        .unwrap();
        assert_eq!(
            probe_version(&executable, &[]),
            (None, Some("probe-output-limit".to_owned()))
        );
    }

    #[test]
    fn f06_path_discovery_error_is_not_healthy_empty() {
        let root = tempdir().unwrap();
        std::os::unix::fs::symlink(root.path().join("node"), root.path().join("node")).unwrap();
        let result = scan_path_runtime_collection_guarded(
            &DEFAULT_RUNTIME_SPECS[2..3],
            root.path().to_str(),
            || Ok(()),
        )
        .unwrap();
        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("not-readable"));
    }

    #[test]
    fn f06_safe_build_annotations_are_compatible() {
        for expected in [
            "rustc 1.90.0 (1159e78c4 2025-09-14)",
            "gh version 2.83.1 (2025-11-13)",
            "Python 3.14.0+",
        ] {
            assert_eq!(structural_version(expected).as_deref(), Some(expected));
        }
        assert_eq!(
            structural_version("rustc 1.90.0 PRIVATE_RUNTIME_CANARY").as_deref(),
            Some("rustc 1.90.0")
        );
    }

    #[test]
    fn f06_unavailable_venv_does_not_authorize_removal() {
        let root = tempdir().unwrap();
        let environment = root.path().join(".venv");
        std::os::unix::fs::symlink(&environment, &environment).unwrap();
        let projects = [json!({"name": "demo", "path": root.path().to_str().unwrap()})];
        let result = collect_project_python_environments(&projects, &[".venv".to_owned()]);
        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("environment-not-readable"));
    }

    #[test]
    fn f06_venv_inner_discovery_errors_are_not_authoritative_absence() {
        for failed_component in ["bin", "pyvenv.cfg", "bin/python", "bin/python3.42"] {
            let root = tempdir().unwrap();
            let environment = root.path().join(".venv");
            fs::create_dir_all(&environment).unwrap();
            let unavailable = environment.join(failed_component);
            fs::create_dir_all(unavailable.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&unavailable, &unavailable).unwrap();
            let projects = [json!({"name": "demo", "path": root.path().to_str().unwrap()})];
            let result = collect_project_python_environments(&projects, &[".venv".to_owned()]);
            assert!(
                !result.complete,
                "discovery error must not authorize removal"
            );
            assert_eq!(result.status.as_deref(), Some("environment-not-readable"));
            assert!(result.states.is_empty());
        }
    }

    #[test]
    fn default_path_specs_include_uv_and_rustup() {
        let names = DEFAULT_RUNTIME_SPECS
            .iter()
            .map(|spec| spec.name)
            .collect::<HashSet<_>>();
        assert!(names.contains("uv"));
        assert!(names.contains("rustup"));
    }

    #[test]
    fn nvm_discovers_multiple_versions_without_path_activation() {
        let root = tempdir().unwrap();
        let nvm = root.path().join(".nvm");
        write_executable(&nvm.join("versions/node/v22.13.0/bin/node"), "v22.13.0", 0);
        write_executable(&nvm.join("versions/node/v24.1.0/bin/node"), "v24.1.0", 0);
        let config = ProvenanceConfig {
            nvm_root: Some(nvm),
            ..ProvenanceConfig::default()
        };

        let result = collect_nvm(&config);
        assert!(result.complete);
        assert_eq!(result.states.len(), 2);
        assert!(result.states.iter().all(|state| state["manager"] == "nvm"));
        assert!(result
            .states
            .iter()
            .all(|state| state["active_on_path"] == false));
    }

    #[test]
    fn uv_and_rustup_inventory_manager_owned_installations() {
        let root = tempdir().unwrap();
        let uv = root.path().join("uv");
        write_executable(
            &uv.join("cpython-3.14.4-linux-x86_64-gnu/bin/python3"),
            "Python 3.14.4",
            0,
        );
        let rustup = root.path().join(".rustup");
        let toolchain = rustup.join("toolchains/stable-x86_64-unknown-linux-gnu");
        write_executable(&toolchain.join("bin/rustc"), "rustc 1.90.0", 0);
        write_executable(&toolchain.join("bin/cargo"), "cargo 1.90.0", 0);
        let config = ProvenanceConfig {
            uv_root: Some(uv),
            rustup_root: Some(rustup),
            ..ProvenanceConfig::default()
        };

        let uv_result = collect_uv_pythons(&config);
        let rustup_result = collect_rustup_toolchains(&config);
        assert_eq!(uv_result.states.len(), 1);
        assert_eq!(uv_result.states[0]["version"], "Python 3.14.4");
        assert_eq!(rustup_result.states.len(), 1);
        assert_eq!(rustup_result.states[0]["cargo_version"], "cargo 1.90.0");
    }

    #[test]
    fn failed_probe_does_not_store_diagnostic_output() {
        let root = tempdir().unwrap();
        let uv = root.path().join("uv");
        write_executable(
            &uv.join("cpython-broken/bin/python3"),
            "secret diagnostic output",
            1,
        );
        let config = ProvenanceConfig {
            uv_root: Some(uv),
            ..ProvenanceConfig::default()
        };

        let result = collect_uv_pythons(&config);
        assert_eq!(result.states.len(), 1);
        assert!(result.states[0]["version"].is_null());
        assert_eq!(result.states[0]["probe_status"], "probe-failed");
        assert!(!format!("{:?}", result.states[0]).contains("secret diagnostic output"));
    }

    #[test]
    fn project_environment_remains_distinct_from_base_python() {
        let root = tempdir().unwrap();
        let project = root.path().join("Projects/demo");
        write_executable(&project.join(".venv/bin/python"), "Python 3.14.0", 0);
        let projects = vec![json!({
            "name": "demo",
            "path": project.to_string_lossy(),
            "types": ["python"]
        })];

        let result = collect_project_python_environments(
            &projects,
            &[".venv".to_owned(), "venv".to_owned()],
        );
        assert!(result.complete);
        assert_eq!(result.states.len(), 1);
        assert_eq!(result.states[0]["manager"], "venv");
        assert_eq!(result.states[0]["project"], "demo");
    }

    #[test]
    fn project_environment_prefers_python_alias_like_v1() {
        let root = tempdir().unwrap();
        let project = root.path().join("Projects/demo");
        write_executable(&project.join(".venv/bin/python"), "Python 3.14.0", 0);
        write_executable(&project.join(".venv/bin/python3"), "Python 3.14.0", 0);
        let projects = vec![json!({
            "name": "demo",
            "path": project.to_string_lossy(),
            "types": ["python"]
        })];

        let result = collect_project_python_environments(
            &projects,
            &[".venv".to_owned(), "venv".to_owned()],
        );

        assert_eq!(result.states.len(), 1);
        let expected = project.join(".venv/bin/python");
        assert_eq!(
            result.states[0]
                .get("executable_path")
                .and_then(Value::as_str),
            Some(expected.to_string_lossy().as_ref())
        );
    }

    #[test]
    fn path_scan_deduplicates_aliases_by_resolved_executable() {
        let root = tempdir().unwrap();
        let real = root.path().join("real/demo");
        write_executable(&real, "Demo 1.2.3", 0);
        let first = root.path().join("one");
        let second = root.path().join("two");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        std::os::unix::fs::symlink(&real, first.join("demo")).unwrap();
        std::os::unix::fs::symlink(&real, second.join("demo")).unwrap();

        let search = env::join_paths([first, second]).unwrap();
        let spec = RuntimeSpec {
            name: "demo",
            executables: &["demo"],
            version_args: &["--version"],
        };
        let states = scan_path_runtimes(&[spec], Some(&search.to_string_lossy()));
        assert_eq!(states.len(), 1);
        assert_eq!(states[0]["version"], "Demo 1.2.3");
    }
}

/// Production scan boundary: fixed metadata and previously admitted runtime facts
/// only. No project interpreter, activation hook or project script is executed.
pub fn collect_project_python_environments_rooted_guarded(
    projects: &[Value],
    names: &[String],
    root: &Path,
    bases: &[Value],
    mut guard: impl FnMut() -> bool,
) -> CollectorResult {
    #[cfg(test)]
    if legacy_environment_fixture::enabled() {
        return collect_project_python_environments_guarded(projects, names, guard);
    }
    let mut states = Vec::new();
    let mut complete = true;
    let mut metadata_failure = None;
    if crate::source_capture::validate_directory(root, Path::new("")).is_err() {
        return empty_result("project-python-environments", false, "project-not-readable");
    }
    for project in projects {
        if !guard() {
            return empty_result(
                "project-python-environments",
                false,
                "collection-policy-changed",
            );
        }
        let (Some(project_name), Some(project_path)) =
            (project["name"].as_str(), project["path"].as_str())
        else {
            complete = false;
            continue;
        };
        let project_path = Path::new(project_path);
        if project_path.strip_prefix(root).ok().map_or(true, |p| {
            crate::source_capture::validate_directory(root, p).is_err()
        }) {
            complete = false;
            continue;
        }
        let mut seen = std::collections::HashSet::new();
        for name in names.iter().take(32) {
            if !guard() {
                return empty_result(
                    "project-python-environments",
                    false,
                    "collection-policy-changed",
                );
            }
            if Path::new(name).components().count() != 1
                || !matches!(
                    Path::new(name).components().next(),
                    Some(std::path::Component::Normal(_))
                )
            {
                complete = false;
                continue;
            }
            let alias = project_path.join(name);
            let environment = match fs::canonicalize(&alias) {
                Ok(p) => p,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if alias.symlink_metadata().is_ok() {
                        complete = false;
                    }
                    continue;
                }
                Err(_) => {
                    complete = false;
                    continue;
                }
            };
            let Ok(relative) = environment.strip_prefix(root) else {
                complete = false;
                continue;
            };
            if crate::source_capture::validate_directory(root, relative).is_err() {
                complete = false;
                continue;
            }
            if !seen.insert(environment.clone()) {
                continue;
            }
            let cfg =
                match crate::source_capture::capture(root, &relative.join("pyvenv.cfg"), 65536) {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        complete = false;
                        metadata_failure.get_or_insert("environment-metadata-unavailable");
                        continue;
                    }
                };
            if let Err(reason) = validate_project_environment_metadata(&cfg) {
                complete = false;
                metadata_failure.get_or_insert(reason);
                continue;
            }
            if crate::source_capture::validate_directory(root, &relative.join("bin")).is_err() {
                complete = false;
                continue;
            }
            // Fixed aliases only: no unbounded or symlinked bin-directory traversal.
            let executable = match fixed_project_python_executable(&environment) {
                Ok(p) => p,
                Err(_) => {
                    complete = false;
                    continue;
                }
            };
            let real = executable.as_ref().and_then(|p| fs::canonicalize(p).ok());
            let base = real.as_ref().and_then(|real| {
                bases.iter().find(|b| {
                    b["kind"] == "python"
                        && b["real_path"].as_str() == real.to_str()
                        && b["probe_status"].is_null()
                        && b["version"].is_string()
                })
            });
            let version = base
                .and_then(|b| b["version"].as_str())
                .and_then(structural_version);
            let status = if executable.is_none() {
                Some("probe-missing")
            } else if version.is_none() {
                Some("probe-error")
            } else {
                None
            };
            if status.is_some() {
                complete = false;
            }
            if fs::canonicalize(&alias).ok().as_ref() != Some(&environment) {
                complete = false;
                continue;
            }
            use sha2::{Digest, Sha256};
            let environment_ref = format!(
                "environment-ref:{:x}",
                Sha256::digest(
                    format!("project-environment-v1\0{}", environment.display()).as_bytes()
                )
            );
            states.push(json!({"kind":"python","name":"python3","version":version,"manager":"venv","scope":"project","source":"project-venv","install_root":environment,"executable_path":executable,"real_path":real,"project":project_name,"active_on_path":false,"provenance_hint":"project-venv","probe_status":status,"environment_ref":environment_ref,"environment_scope":if environment.starts_with(project_path){"project_local"}else{"shared_authorized_root"},"version_basis":"previously_observed_base_runtime","environment_metadata_status":"observed"}));
        }
        if names.len() > 32 {
            complete = false;
        }
    }
    let mut result = runtime_result("project-python-environments", states, complete);
    if let Some(reason) = metadata_failure {
        result.status = Some(reason.to_owned());
    }
    result
}

/// Recognize the supported flat pyvenv.cfg declaration, without retaining values
/// or interpreting paths, commands, optional version fields or extension semantics.
fn validate_project_environment_metadata(bytes: &[u8]) -> Result<(), &'static str> {
    const MALFORMED: &str = "environment-metadata-malformed";
    let text = std::str::from_utf8(bytes).map_err(|_| MALFORMED)?;
    if text
        .bytes()
        .any(|b| b.is_ascii_control() && !matches!(b, b'\t' | b'\r' | b'\n'))
    {
        return Err(MALFORMED);
    }
    let mut home = false;
    let mut assignments = false;
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or(MALFORMED)?;
        let key = key.trim();
        if key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(MALFORMED);
        }
        assignments = true;
        if key.eq_ignore_ascii_case("home") {
            if home || value.trim().is_empty() {
                return Err(MALFORMED);
            }
            home = true;
        }
    }
    if !assignments {
        Err("environment-metadata-empty")
    } else if !home {
        Err("environment-metadata-unsupported")
    } else {
        Ok(())
    }
}

fn fixed_project_python_executable(environment: &Path) -> std::io::Result<Option<PathBuf>> {
    for alias in ["python", "python3"] {
        let p = environment.join("bin").join(alias);
        if executable_file_checked(&p)? {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

// Unit-fixture transport only. This module and dispatch branch do not exist in
// ordinary library/binary builds. Tests explicitly scope legacy probe contracts.
#[cfg(test)]
pub(crate) mod legacy_environment_fixture {
    use std::cell::Cell;
    thread_local! {static ENABLED:Cell<bool>=const{Cell::new(false)};}
    pub(super) fn enabled() -> bool {
        ENABLED.with(Cell::get)
    }
    pub(crate) fn run<R>(f: impl FnOnce() -> R) -> R {
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                ENABLED.with(|v| v.set(self.0));
            }
        }
        let _reset = Reset(ENABLED.with(|v| v.replace(true)));
        f()
    }
}
