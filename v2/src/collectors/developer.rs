use crate::coverage::CoverageStatus;
use crate::storage::{list_collector_coverage, list_observed_states, StorageError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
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
    collect_developer_descriptors_impl(database_path, None, &mut || true)
}
pub fn collect_developer_descriptors_rooted(
    database_path: &Path,
    root: &Path,
) -> Result<DeveloperCollectorResult, StorageError> {
    collect_developer_descriptors_impl(database_path, Some(root), &mut || true)
}
pub fn collect_developer_descriptors_rooted_guarded(
    database_path: &Path,
    root: &Path,
    mut guard: impl FnMut() -> bool,
) -> Result<DeveloperCollectorResult, StorageError> {
    collect_developer_descriptors_impl(database_path, Some(root), &mut guard)
}
fn collect_developer_descriptors_impl(
    database_path: &Path,
    root: Option<&Path>,
    guard: &mut impl FnMut() -> bool,
) -> Result<DeveloperCollectorResult, StorageError> {
    let projects = list_observed_states(database_path, "project")?;
    let project_coverage = list_collector_coverage(database_path)?
        .into_iter()
        .find(|record| record.collector_id == "projects");
    let mut evidence = Vec::new();
    let mut complete = project_coverage
        .as_ref()
        .is_some_and(|record| record.coverage_status == CoverageStatus::Healthy);
    let mut status = match project_coverage.as_ref() {
        Some(record) if record.coverage_status == CoverageStatus::Healthy => None,
        Some(record) => {
            Some(
                record
                    .reason_code
                    .clone()
                    .unwrap_or_else(|| match record.coverage_status {
                        CoverageStatus::Degraded => "project-coverage-degraded".to_owned(),
                        CoverageStatus::Unavailable => "project-coverage-unavailable".to_owned(),
                        CoverageStatus::Healthy => unreachable!(),
                    }),
            )
        }
        None => Some("project-coverage-missing".to_owned()),
    };

    'projects: for (project_id, project_state) in projects {
        if !guard() {
            complete = false;
            status = Some("collection_policy_changed".into());
            break;
        }
        let Some(project_path) = project_state.get("path").and_then(Value::as_str) else {
            complete = false;
            if status.is_none() {
                status = Some("project-path-missing".to_owned());
            }
            continue;
        };
        let project_path = PathBuf::from(project_path);
        if !project_path.is_dir() {
            complete = false;
            if status.is_none() {
                status = Some("project-path-unavailable".to_owned());
            }
            continue;
        }

        let mut descriptors = Vec::new();
        let mut project_complete = true;
        for (relative_path, kind) in DEVELOPER_DESCRIPTOR_PATHS {
            if !guard() {
                complete = false;
                status = Some("collection_policy_changed".into());
                break 'projects;
            }
            let authorized_root = root.unwrap_or(&project_path);
            let captured = project_path
                .strip_prefix(authorized_root)
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::PermissionDenied))
                .and_then(|relative| {
                    crate::source_capture::capture(
                        authorized_root,
                        &relative.join(relative_path),
                        MAX_DESCRIPTOR_BYTES,
                    )
                });
            match captured {
                Ok(bytes) => descriptors.push(json!({
                    "kind": kind,
                    "relative_path": relative_path,
                    "size": bytes.len(),
                    "sha256": format!("{:x}", Sha256::digest(&bytes)),
                })),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    project_complete = false;
                    complete = false;
                    if status.is_none() {
                        status = Some(
                            if e.kind() == std::io::ErrorKind::InvalidData {
                                "descriptor-too-large"
                            } else {
                                "descriptor-read-failed"
                            }
                            .to_owned(),
                        );
                    }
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

        if !project_complete || descriptors.is_empty() {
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

    evidence.sort_by_key(|item| item.subject.clone());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::{CoverageRecord, DeliveryMode};
    use crate::storage::{initialize_database, put_collector_coverage, put_observed_state};
    use std::fs;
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
        put_collector_coverage(
            database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-09-20T20:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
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
    fn missing_project_coverage_is_not_authoritative_empty() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();

        let result = collect_developer_descriptors(&database).unwrap();

        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("project-coverage-missing"));
        assert!(result.evidence.is_empty());
    }

    #[test]
    fn degraded_project_coverage_preserves_non_authoritative_semantics() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:latest\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_project(&database, &project);
        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Degraded,
                Some("2026-09-20T20:00:00Z".to_owned()),
                Some("projects-root-partial".to_owned()),
            )
            .unwrap(),
        )
        .unwrap();

        let result = collect_developer_descriptors(&database).unwrap();

        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("projects-root-partial"));
        assert_eq!(result.evidence.len(), 1);
    }

    #[test]
    fn healthy_empty_project_coverage_is_authoritative_empty() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-09-20T20:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();

        let result = collect_developer_descriptors(&database).unwrap();

        assert!(result.complete);
        assert!(result.status.is_none());
        assert!(result.evidence.is_empty());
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
