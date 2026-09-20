use crate::storage::{list_observed_states, StorageError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_DESCRIPTOR_BYTES: u64 = 8 * 1024 * 1024;
const DEVELOPER_DESCRIPTOR_PATHS: &[(&str, &str)] = &[
    ("Dockerfile", "container-build"),
    ("compose.yaml", "compose"),
    ("compose.yml", "compose"),
    ("docker-compose.yaml", "compose"),
    ("docker-compose.yml", "compose"),
    (".devcontainer/devcontainer.json", "devcontainer"),
    ("Makefile", "build"),
    ("justfile", "build"),
    ("Taskfile.yml", "build"),
    ("Taskfile.yaml", "build"),
    ("CMakeLists.txt", "build"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct DeveloperEvidence {
    pub subject: String,
    pub state: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeveloperCollectorResult {
    pub collector_id: String,
    pub complete: bool,
    pub status: Option<String>,
    pub evidence: Vec<DeveloperEvidence>,
}

pub fn collect_developer_descriptors(
    database_path: &Path,
) -> Result<DeveloperCollectorResult, StorageError> {
    let projects = list_observed_states(database_path, "project")?;
    let mut evidence = Vec::new();
    let mut complete = true;
    let mut status = None;

    for (project_id, project_state) in projects {
        let Some(project_path) = project_state.get("path").and_then(Value::as_str) else {
            complete = false;
            status = Some("project-path-missing".to_owned());
            continue;
        };
        let project_path = PathBuf::from(project_path);
        if !project_path.is_dir() {
            complete = false;
            status = Some("project-path-unavailable".to_owned());
            continue;
        }

        let mut descriptors = Vec::new();
        for (relative_path, kind) in DEVELOPER_DESCRIPTOR_PATHS {
            let path = project_path.join(relative_path);
            let metadata = match fs::metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => {
                    complete = false;
                    status = Some("descriptor-metadata-failed".to_owned());
                    continue;
                }
            };
            if !metadata.is_file() {
                continue;
            }
            if metadata.len() > MAX_DESCRIPTOR_BYTES {
                complete = false;
                status = Some("descriptor-too-large".to_owned());
                continue;
            }

            match fingerprint(&path) {
                Ok(sha256) => descriptors.push(json!({
                    "kind": kind,
                    "relative_path": relative_path,
                    "size": metadata.len(),
                    "sha256": sha256,
                })),
                Err(_) => {
                    complete = false;
                    status = Some("descriptor-read-failed".to_owned());
                }
            }
        }

        descriptors.sort_by_key(|descriptor| {
            descriptor
                .get("relative_path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        });

        if descriptors.is_empty() {
            continue;
        }

        evidence.push(DeveloperEvidence {
            subject: format!("developer-project:{project_id}"),
            state: json!({
                "project_id": project_id,
                "descriptors": descriptors,
            }),
        });
    }

    evidence.sort_by(|left, right| left.subject.cmp(&right.subject));
    Ok(DeveloperCollectorResult {
        collector_id: "developer-descriptors".to_owned(),
        complete,
        status,
        evidence,
    })
}

pub fn developer_preview_to_json(result: &DeveloperCollectorResult) -> Value {
    json!({
        "collector_id": result.collector_id,
        "complete": result.complete,
        "status": result.status,
        "evidence": result
            .evidence
            .iter()
            .map(|item| json!({
                "subject": item.subject,
                "state": item.state,
            }))
            .collect::<Vec<_>>(),
    })
}

fn fingerprint(path: &Path) -> std::io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 65_536];

    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }

    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{initialize_database, put_observed_state};
    use tempfile::tempdir;

    fn seed_project(database: &Path, project_path: &Path) {
        initialize_database(database).unwrap();
        put_observed_state(
            database,
            "project",
            "demo",
            "2026-09-20T20:00:00Z",
            &json!({
                "name": "demo",
                "path": project_path.to_string_lossy(),
                "types": ["rust"]
            }),
        )
        .unwrap();
    }

    #[test]
    fn fingerprints_only_fixed_developer_descriptors_without_contents() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(project.join(".devcontainer")).unwrap();
        fs::write(
            project.join("Dockerfile"),
            "FROM rust:latest\nRUN echo must-not-publish\n",
        )
        .unwrap();
        fs::write(
            project.join("compose.yaml"),
            "services:\n  app:\n    image: secret.example/demo\n",
        )
        .unwrap();
        fs::write(
            project.join(".devcontainer/devcontainer.json"),
            r#"{"name":"private-name"}"#,
        )
        .unwrap();
        fs::write(project.join("notes.txt"), "must never be inspected").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_project(&database, &project);
        let result = collect_developer_descriptors(&database).unwrap();

        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("Dockerfile"));
        assert!(serialized.contains("compose.yaml"));
        assert!(serialized.contains("devcontainer"));
        assert!(!serialized.contains("must-not-publish"));
        assert!(!serialized.contains("secret.example"));
        assert!(!serialized.contains("private-name"));
        assert!(!serialized.contains("notes.txt"));
        assert!(!serialized.contains(project.to_string_lossy().as_ref()));
    }

    #[test]
    fn oversized_descriptor_degrades_coverage_without_reading_it() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        let dockerfile = project.join("Dockerfile");
        let file = fs::File::create(&dockerfile).unwrap();
        file.set_len(MAX_DESCRIPTOR_BYTES + 1).unwrap();

        let database = root.path().join("state/statememory.db");
        seed_project(&database, &project);
        let result = collect_developer_descriptors(&database).unwrap();

        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("descriptor-too-large"));
        assert!(result.evidence.is_empty());
    }

    #[test]
    fn unavailable_project_path_is_degraded_not_authoritative_absence() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_project(&database, &root.path().join("missing"));

        let result = collect_developer_descriptors(&database).unwrap();
        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("project-path-unavailable"));
        assert!(result.evidence.is_empty());
    }
}
