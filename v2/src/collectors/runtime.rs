use crate::config::{resolved_nvm_root, resolved_rustup_root, resolved_uv_root, ProvenanceConfig};
use serde_json::{json, Value};
use std::collections::HashSet;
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

    let output = Command::new("timeout")
        .arg("4s")
        .arg(executable)
        .args(args)
        .output();

    let output = match output {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            return (None, Some("probe-permission".to_owned()));
        }
        Err(_) => return (None, Some("probe-error".to_owned())),
    };

    match output.status.code() {
        Some(124) => return (None, Some("probe-timeout".to_owned())),
        Some(126) => return (None, Some("probe-permission".to_owned())),
        _ if !output.status.success() => return (None, Some("probe-failed".to_owned())),
        _ => {}
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let raw = if stdout.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };
    let Some(first_line) = raw.lines().next() else {
        return (None, Some("probe-empty".to_owned()));
    };
    let bounded = first_line
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(240)
        .collect::<String>();
    if bounded.is_empty() {
        (None, Some("probe-empty".to_owned()))
    } else {
        (Some(bounded), None)
    }
}

pub fn scan_path_runtimes(specs: &[RuntimeSpec], search_path: Option<&str>) -> Vec<Value> {
    scan_path_runtimes_guarded(specs, search_path, || Ok(())).unwrap_or_default()
}

pub fn scan_path_runtimes_guarded(
    specs: &[RuntimeSpec],
    search_path: Option<&str>,
    mut guard: impl FnMut() -> Result<(), crate::authorization::AuthorizationError>,
) -> Result<Vec<Value>, crate::authorization::AuthorizationError> {
    let path_value = search_path
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| env::var("PATH").unwrap_or_default());
    let mut states = Vec::new();
    let mut seen = HashSet::new();

    for spec in specs {
        for executable in spec.executables {
            for path in find_executables(executable, &path_value) {
                let real_path = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                let key = (
                    spec.name.to_owned(),
                    real_path.to_string_lossy().into_owned(),
                );
                if !seen.insert(key) {
                    continue;
                }
                guard()?;
                states.push(runtime_state(spec, &path, &real_path));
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
    Ok(states)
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
    if !root.exists() {
        return empty_result("nvm", true, "not-installed");
    }
    if !readable_directory(&root) {
        return empty_result("nvm", false, "not-readable");
    }

    let versions_root = root.join("versions").join("node");
    if !versions_root.exists() {
        return empty_result("nvm", true, "no-node-versions");
    }
    let installations = match sorted_directories(&versions_root) {
        Ok(paths) => paths,
        Err(_) => return empty_result("nvm", false, "not-readable"),
    };

    let mut states = Vec::new();
    for install_root in installations {
        if !guard() {
            return empty_result("managed-runtime", false, "collection-policy-changed");
        }
        let executable = install_root.join("bin").join("node");
        if !executable.is_file() {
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

    CollectorResult {
        collector_id: "nvm".to_owned(),
        complete: true,
        states,
        status: None,
    }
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
    if !root.exists() {
        return empty_result("uv", true, "not-installed");
    }
    let installations = match sorted_directories(&root) {
        Ok(paths) => paths,
        Err(_) => return empty_result("uv", false, "not-readable"),
    };

    let mut states = Vec::new();
    for install_root in installations {
        if !guard() {
            return empty_result("managed-runtime", false, "collection-policy-changed");
        }
        let Some(executable) = python_executable(&install_root) else {
            continue;
        };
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

    CollectorResult {
        collector_id: "uv".to_owned(),
        complete: true,
        states,
        status: None,
    }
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
    if !root.exists() {
        return empty_result("rustup", true, "not-installed");
    }
    if !readable_directory(&root) {
        return empty_result("rustup", false, "not-readable");
    }

    let toolchains_root = root.join("toolchains");
    if !toolchains_root.exists() {
        return empty_result("rustup", true, "no-toolchains");
    }
    let toolchains = match sorted_directories(&toolchains_root) {
        Ok(paths) => paths,
        Err(_) => return empty_result("rustup", false, "not-readable"),
    };

    let mut states = Vec::new();
    for install_root in toolchains {
        if !guard() {
            return empty_result("managed-runtime", false, "collection-policy-changed");
        }
        let rustc = install_root.join("bin").join("rustc");
        if !rustc.is_file() {
            continue;
        }
        let cargo = install_root.join("bin").join("cargo");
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

    CollectorResult {
        collector_id: "rustup".to_owned(),
        complete: true,
        states,
        status: None,
    }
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
            if !environment.exists() {
                continue;
            }
            if !readable_directory(&environment) {
                complete = false;
                status = Some("environment-not-readable".to_owned());
                continue;
            }

            let executable = project_python_executable(&environment);
            let has_config = environment.join("pyvenv.cfg").is_file();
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

fn find_executables(name: &str, search_path: &str) -> Vec<PathBuf> {
    env::split_paths(search_path)
        .filter(|directory| !directory.as_os_str().is_empty())
        .map(|directory| directory.join(name))
        .filter(|candidate| executable_file(candidate))
        .collect()
}

fn runtime_state(spec: &RuntimeSpec, path: &Path, real_path: &Path) -> Value {
    let (version, _) = probe_version(path, spec.version_args);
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
        "active_on_path": true,
        "provenance_hint": provenance_hint,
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

fn python_executable(install_root: &Path) -> Option<PathBuf> {
    let bin_dir = install_root.join("bin");
    for candidate in [bin_dir.join("python3"), bin_dir.join("python")] {
        if executable_file(&candidate) {
            return Some(candidate);
        }
    }

    versioned_python_executable(&bin_dir)
}

fn project_python_executable(environment: &Path) -> Option<PathBuf> {
    let bin_dir = environment.join("bin");
    for candidate in [bin_dir.join("python"), bin_dir.join("python3")] {
        if executable_file(&candidate) {
            return Some(candidate);
        }
    }

    versioned_python_executable(&bin_dir)
}

fn versioned_python_executable(bin_dir: &Path) -> Option<PathBuf> {
    let mut candidates = fs::read_dir(bin_dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().starts_with("python3."))
                .unwrap_or(false)
                && executable_file(path)
        })
        .collect::<Vec<_>>();
    candidates.sort();
    candidates.into_iter().next()
}

fn sorted_directories(root: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut paths = fs::read_dir(root)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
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

fn executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
}

fn canonical_text(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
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
