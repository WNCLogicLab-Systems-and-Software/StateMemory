use crate::collectors::runtime::CollectorResult;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io;
use std::path::Path;

const DESCRIPTOR_PATHS: &[&str] = &[
    "package.json",
    "package-lock.json",
    ".nvmrc",
    ".node-version",
    "pyproject.toml",
    "uv.lock",
    "requirements.txt",
    ".python-version",
    ".venv/pyvenv.cfg",
    "venv/pyvenv.cfg",
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "rust-toolchain",
    "project.godot",
];
const MAX_PARSE_BYTES: u64 = 1_000_000;
const MAX_SELECTOR_BYTES: u64 = 4096;
const MAX_REQUIREMENT_CHARS: usize = 240;

pub fn collect_project_descriptors(projects: &[Value]) -> CollectorResult {
    collect_project_descriptors_impl(projects, None)
}

pub fn collect_project_descriptors_rooted(projects: &[Value], root: &Path) -> CollectorResult {
    collect_project_descriptors_impl(projects, Some(root))
}

fn collect_project_descriptors_impl(projects: &[Value], root: Option<&Path>) -> CollectorResult {
    let mut states = Vec::new();
    let mut complete = true;
    let mut status = None;

    for project in projects {
        match fingerprint_project_environment_result(project, root) {
            Ok(Some(state)) => states.push(state),
            Ok(None) => {}
            Err(_) => {
                complete = false;
                status = Some("descriptor-read-failed".to_owned());
            }
        }
    }

    states.sort_by_key(|state| {
        state
            .get("project")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_lowercase()
    });

    CollectorResult {
        collector_id: "project-descriptors".to_owned(),
        complete,
        states,
        status,
    }
}

pub fn fingerprint_project_environment(project: &Value) -> Option<Value> {
    fingerprint_project_environment_result(project, None)
        .ok()
        .flatten()
}

fn fingerprint_project_environment_result(
    project: &Value,
    root: Option<&Path>,
) -> io::Result<Option<Value>> {
    let Some(project_object) = project.as_object() else {
        return Ok(None);
    };
    let Some(project_name) = project_object.get("name").and_then(Value::as_str) else {
        return Ok(None);
    };
    let Some(project_path) = project_object.get("path").and_then(Value::as_str) else {
        return Ok(None);
    };
    let project_path = Path::new(project_path);
    crate::source_capture::validate_directory(
        root.unwrap_or(project_path),
        project_path
            .strip_prefix(root.unwrap_or(project_path))
            .map_err(|_| io::Error::from(io::ErrorKind::PermissionDenied))?,
    )?;
    let mut descriptors = Vec::new();

    for relative_path in DESCRIPTOR_PATHS {
        let root = root.unwrap_or(project_path);
        let relative = project_path
            .strip_prefix(root)
            .map_err(|_| io::Error::from(io::ErrorKind::PermissionDenied))?
            .join(relative_path);
        let bytes = match crate::source_capture::capture(root, &relative, 8 * 1024 * 1024) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let mut descriptor = fingerprint(&bytes, relative_path)?;
        let requirements = requirements(&bytes, relative_path, bytes.len() as u64)?;
        if !requirements.is_empty() {
            descriptor
                .as_object_mut()
                .expect("descriptor is an object")
                .insert("requirements".to_owned(), Value::Object(requirements));
        }
        descriptors.push(descriptor);
    }

    if descriptors.is_empty() {
        return Ok(None);
    }

    Ok(Some(serde_json::json!({
        "project": project_name,
        "project_path": project_path.to_string_lossy(),
        "descriptors": descriptors,
    })))
}

fn fingerprint(bytes: &[u8], relative_path: &str) -> io::Result<Value> {
    let mut digest = Sha256::new();
    digest.update(bytes);
    let size = bytes.len();
    let sha256 = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();

    Ok(serde_json::json!({
        "path": relative_path,
        "size": size,
        "sha256": sha256,
    }))
}

fn requirements(
    bytes: &[u8],
    relative_path: &str,
    size: u64,
) -> io::Result<serde_json::Map<String, Value>> {
    let mut result = serde_json::Map::new();

    if relative_path == "package.json" && size <= MAX_PARSE_BYTES {
        let text =
            std::str::from_utf8(bytes).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        if let Ok(payload) = serde_json::from_str::<Value>(text) {
            if let Some(node) = payload
                .get("engines")
                .and_then(Value::as_object)
                .and_then(|engines| engines.get("node"))
                .and_then(Value::as_str)
                .and_then(bounded_requirement)
            {
                result.insert("node".to_owned(), Value::String(node));
            }
        }
        return Ok(result);
    }

    if relative_path == "pyproject.toml" && size <= MAX_PARSE_BYTES {
        let text =
            std::str::from_utf8(bytes).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        if let Some(value) = toml_string_in_section(text, "project", "requires-python")
            .and_then(|value| bounded_requirement(&value))
        {
            result.insert("python".to_owned(), Value::String(value));
        }
        return Ok(result);
    }

    if relative_path == "rust-toolchain.toml" && size <= MAX_PARSE_BYTES {
        let text =
            std::str::from_utf8(bytes).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        if let Some(value) = toml_string_in_section(text, "toolchain", "channel")
            .and_then(|value| bounded_requirement(&value))
        {
            result.insert("rust".to_owned(), Value::String(value));
        }
        return Ok(result);
    }

    let selector = match relative_path {
        ".nvmrc" | ".node-version" => Some("node"),
        ".python-version" => Some("python"),
        "rust-toolchain" => Some("rust"),
        _ => None,
    };
    if let Some(key) = selector {
        if size <= MAX_SELECTOR_BYTES {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
            if let Some(first_line) = text.lines().next().and_then(bounded_requirement) {
                result.insert(key.to_owned(), Value::String(first_line));
            }
        }
    }

    Ok(result)
}

fn toml_string_in_section(text: &str, section: &str, key: &str) -> Option<String> {
    let mut current_section = "";
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            current_section = line.trim_start_matches('[').trim_end_matches(']').trim();
            continue;
        }
        if current_section != section {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            continue;
        };
        if raw_key.trim() != key {
            continue;
        }
        let raw_value = raw_value.trim();
        if raw_value.len() < 2 {
            return None;
        }
        let bytes = raw_value.as_bytes();
        let quoted = (bytes.first() == Some(&34) && bytes.last() == Some(&34))
            || (bytes.first() == Some(&39) && bytes.last() == Some(&39));
        if !quoted {
            return None;
        }
        return Some(raw_value[1..raw_value.len() - 1].to_owned());
    }
    None
}

fn bounded_requirement(value: &str) -> Option<String> {
    let first_line = value.lines().next()?.trim();
    if first_line.is_empty() {
        return None;
    }
    let bounded = first_line
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_REQUIREMENT_CHARS)
        .collect::<String>();
    let bounded = bounded.trim();
    if bounded.is_empty() {
        None
    } else {
        Some(bounded.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn fingerprints_only_approved_descriptors_and_extracts_bounded_requirements() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("package.json"),
            r#"{"engines":{"node":">=22"}} "#,
        )
        .unwrap();
        fs::write(
            project.join("pyproject.toml"),
            "[project]\nrequires-python = \">=3.13\"\n",
        )
        .unwrap();
        fs::write(project.join("notes.txt"), "must not be fingerprinted").unwrap();

        let result = collect_project_descriptors(&[serde_json::json!({
            "name": "demo",
            "path": project.to_string_lossy()
        })]);

        assert!(result.complete);
        assert_eq!(result.states.len(), 1);
        let descriptors = result.states[0]["descriptors"].as_array().unwrap();
        assert_eq!(descriptors.len(), 2);
        assert!(descriptors.iter().all(|item| item.get("sha256").is_some()));
        assert!(descriptors.iter().all(|item| item["path"] != "notes.txt"));
    }

    #[test]
    fn selector_reads_only_first_bounded_line() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join(".nvmrc"),
            format!("{}\nsecret second line", "v".repeat(300)),
        )
        .unwrap();

        let state = fingerprint_project_environment(&serde_json::json!({
            "name": "demo",
            "path": project.to_string_lossy()
        }))
        .unwrap();
        let requirement = state["descriptors"][0]["requirements"]["node"]
            .as_str()
            .unwrap();
        assert_eq!(requirement.chars().count(), MAX_REQUIREMENT_CHARS);
        assert!(!requirement.contains("secret"));
    }
}

#[cfg(test)]
mod f02_regression {
    #[test]
    fn hash_and_requirements_share_captured_bytes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("package.json");
        std::fs::write(&path, br#"{"engines":{"node":"old"}}"#).unwrap();
        let bytes =
            crate::source_capture::capture(root.path(), Path::new("package.json"), 8 * 1024 * 1024)
                .unwrap();
        std::fs::write(&path, br#"{"engines":{"node":"new"}}"#).unwrap();
        let fingerprint = fingerprint(&bytes, "package.json").unwrap();
        let parsed = requirements(&bytes, "package.json", bytes.len() as u64).unwrap();
        assert_eq!(parsed["node"], "old");
        assert_eq!(
            fingerprint["sha256"],
            format!("{:x}", Sha256::digest(&bytes))
        );
    }
    #[test]
    fn configured_root_rejects_database_project_outside_authority() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("Cargo.toml"), "secret").unwrap();
        let result = collect_project_descriptors_rooted(
            &[serde_json::json!({"name":"p","path":outside.path()})],
            root.path(),
        );
        assert!(!result.complete);
        assert!(result.states.is_empty());
    }
    use super::*;
    #[test]
    fn descriptor_symlink_escape_is_incomplete() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("package.json"), "{}").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("package.json"),
            root.path().join("package.json"),
        )
        .unwrap();
        let result =
            collect_project_descriptors(&[serde_json::json!({"name":"p","path":root.path()})]);
        assert!(!result.complete);
        assert!(result.states.is_empty());
    }
    #[test]
    fn descriptor_size_is_bounded() {
        let root = tempfile::tempdir().unwrap();
        std::fs::File::create(root.path().join("Cargo.lock"))
            .unwrap()
            .set_len(8 * 1024 * 1024 + 1)
            .unwrap();
        let result =
            collect_project_descriptors(&[serde_json::json!({"name":"p","path":root.path()})]);
        assert!(!result.complete);
        assert!(result.states.is_empty());
    }
}
