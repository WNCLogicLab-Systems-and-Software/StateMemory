use crate::config::{default_config_path, expand_user_path};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const ALLOWED_PROJECT_STATUSES: &[&str] =
    &["active", "paused", "maintenance", "cold", "archived"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMetadata {
    pub category: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDisplayMetadata {
    pub category: String,
    pub status: String,
}

#[derive(Debug)]
pub enum ProjectMetadataError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Invalid(String),
}

impl fmt::Display for ProjectMetadataError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ProjectMetadataError {}

impl From<std::io::Error> for ProjectMetadataError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for ProjectMetadataError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

pub fn default_project_metadata_path() -> PathBuf {
    default_config_path().with_file_name("projects.json")
}

pub fn load_project_metadata(
    path: Option<&Path>,
) -> Result<BTreeMap<String, ProjectMetadata>, ProjectMetadataError> {
    let resolved = path
        .map(expand_user_path)
        .unwrap_or_else(default_project_metadata_path);
    if !resolved.exists() {
        return Ok(BTreeMap::new());
    }

    let payload = serde_json::from_slice::<Value>(&fs::read(&resolved)?)?;
    let root = payload.as_object().ok_or_else(|| {
        ProjectMetadataError::Invalid("project metadata root must be a JSON object".to_owned())
    })?;
    if root.get("schema_version").and_then(Value::as_i64) != Some(1) {
        return Err(ProjectMetadataError::Invalid(
            "project metadata schema_version must be 1".to_owned(),
        ));
    }

    let projects = root
        .get("projects")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            ProjectMetadataError::Invalid(
                "project metadata must contain a projects object".to_owned(),
            )
        })?;

    let mut result = BTreeMap::new();
    for (raw_name, raw_metadata) in projects {
        if raw_name.trim().is_empty() {
            return Err(ProjectMetadataError::Invalid(
                "project metadata names must be non-empty strings".to_owned(),
            ));
        }
        let metadata = raw_metadata.as_object().ok_or_else(|| {
            ProjectMetadataError::Invalid(format!(
                "metadata for {raw_name:?} must be an object"
            ))
        })?;

        let category = metadata
            .get("category")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                ProjectMetadataError::Invalid(format!(
                    "project {raw_name:?} requires a non-empty category"
                ))
            })?;
        let status = metadata
            .get("status")
            .and_then(Value::as_str)
            .filter(|status| ALLOWED_PROJECT_STATUSES.contains(status))
            .ok_or_else(|| {
                ProjectMetadataError::Invalid(format!(
                    "project {raw_name:?} has invalid status; expected one of: {}",
                    ALLOWED_PROJECT_STATUSES.join(", ")
                ))
            })?;

        result.insert(
            raw_name.clone(),
            ProjectMetadata {
                category: category.to_owned(),
                status: status.to_owned(),
            },
        );
    }

    Ok(result)
}

pub fn metadata_for_project(
    project_name: &str,
    metadata: &BTreeMap<String, ProjectMetadata>,
) -> ProjectDisplayMetadata {
    match metadata.get(project_name) {
        Some(configured) => ProjectDisplayMetadata {
            category: configured.category.clone(),
            status: configured.status.clone(),
        },
        None => ProjectDisplayMetadata {
            category: "Uncategorized".to_owned(),
            status: "unclassified".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn loads_category_and_status_without_guessing_missing_projects() {
        let root = tempdir().unwrap();
        let path = root.path().join("projects.json");
        fs::write(
            &path,
            serde_json::json!({
                "schema_version": 1,
                "projects": {
                    "WorkbenchOS": {
                        "category": "Core / Systems",
                        "status": "active"
                    },
                    "WNCLogicLab": {
                        "category": "Business",
                        "status": "active"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let metadata = load_project_metadata(Some(&path)).unwrap();

        assert_eq!(
            metadata.get("WorkbenchOS"),
            Some(&ProjectMetadata {
                category: "Core / Systems".to_owned(),
                status: "active".to_owned(),
            })
        );
        assert!(!metadata.contains_key("unknown-project"));
    }

    #[test]
    fn missing_file_is_empty_and_invalid_status_is_rejected() {
        let root = tempdir().unwrap();
        assert!(
            load_project_metadata(Some(&root.path().join("missing.json")))
                .unwrap()
                .is_empty()
        );

        let path = root.path().join("projects.json");
        fs::write(
            &path,
            serde_json::json!({
                "schema_version": 1,
                "projects": {
                    "demo": {
                        "category": "Tools",
                        "status": "whatever"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        assert!(load_project_metadata(Some(&path)).is_err());
    }

    #[test]
    fn missing_project_remains_explicitly_unclassified() {
        let metadata = BTreeMap::from([(
            "demo".to_owned(),
            ProjectMetadata {
                category: "Tools".to_owned(),
                status: "active".to_owned(),
            },
        )]);

        assert_eq!(
            metadata_for_project("missing", &metadata),
            ProjectDisplayMetadata {
                category: "Uncategorized".to_owned(),
                status: "unclassified".to_owned(),
            }
        );
    }

    #[test]
    fn trims_category_but_preserves_exact_allowed_status() {
        let root = tempdir().unwrap();
        let path = root.path().join("projects.json");
        fs::write(
            &path,
            serde_json::json!({
                "schema_version": 1,
                "projects": {
                    "demo": {
                        "category": "  Work  ",
                        "status": "maintenance"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let metadata = load_project_metadata(Some(&path)).unwrap();
        assert_eq!(
            metadata.get("demo"),
            Some(&ProjectMetadata {
                category: "Work".to_owned(),
                status: "maintenance".to_owned(),
            })
        );
    }
}
