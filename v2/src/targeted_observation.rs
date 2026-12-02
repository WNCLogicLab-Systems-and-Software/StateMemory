use crate::authorization::{AuthorizationError, CollectionAuthorizer, CollectorId};
use crate::collectors::descriptor::collect_project_descriptors_rooted;
use crate::collectors::project::{collect_projects_guarded, ProjectScanResult};
use crate::collectors::runtime::{
    collect_nvm_guarded, collect_project_python_environments_guarded,
    collect_rustup_toolchains_guarded, collect_uv_pythons_guarded, CollectorResult,
};
use crate::config::ObserverConfig;
use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
use crate::lifecycle::reconcile_removals;
use crate::observation::record_observation;
use crate::runtime_identity::runtime_subject;
use crate::snapshot::publish_current_snapshot_with_profiles;
use crate::storage::{
    get_observed_state, initialize_database, list_collector_coverage, put_collector_coverage,
    StorageError,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

pub const LIVE_SOURCE: &str = "statememory-live";

#[derive(Debug)]
pub enum TargetedObservationError {
    Storage(StorageError),
    Snapshot(crate::snapshot::SnapshotError),
    UnsupportedCollector(String),
    Unauthorized(String),
}

impl fmt::Display for TargetedObservationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
            Self::UnsupportedCollector(key) => {
                write!(formatter, "unsupported live collector: {key}")
            }
            Self::Unauthorized(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for TargetedObservationError {}

impl From<AuthorizationError> for TargetedObservationError {
    fn from(value: AuthorizationError) -> Self {
        Self::Unauthorized(value.to_string())
    }
}

impl From<StorageError> for TargetedObservationError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<crate::snapshot::SnapshotError> for TargetedObservationError {
    fn from(value: crate::snapshot::SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

pub fn run_targeted_observation(
    database_path: &Path,
    collector_key: &str,
    config: &ObserverConfig,
    observed_at: &str,
) -> Result<Vec<i64>, TargetedObservationError> {
    let authorizer = CollectionAuthorizer::from_config(config, false)?;
    run_targeted_observation_with_authorizer(
        database_path,
        collector_key,
        config,
        observed_at,
        &authorizer,
    )
}

pub fn run_targeted_observation_with_authorizer(
    database_path: &Path,
    collector_key: &str,
    config: &ObserverConfig,
    observed_at: &str,
    authorizer: &CollectionAuthorizer,
) -> Result<Vec<i64>, TargetedObservationError> {
    let result = run_targeted_observation_deferred_snapshot(
        database_path,
        collector_key,
        config,
        observed_at,
        authorizer,
    );
    crate::reconcile::verify_operation_policy(config, authorizer, observed_at, true)
        .map_err(|e| TargetedObservationError::Unauthorized(e.to_string()))?;
    let event_ids = result?;
    publish_current_snapshot_with_profiles(
        database_path,
        &config.export_root().join("current-v1.json"),
        observed_at,
        Some(&config.profiles),
    )?;
    crate::reconcile::verify_operation_policy(config, authorizer, observed_at, true)
        .map_err(|e| TargetedObservationError::Unauthorized(e.to_string()))?;
    Ok(event_ids)
}

/// Persist bounded observations only; resident caller owns current-policy publication.
pub fn run_targeted_observation_deferred_snapshot(
    database_path: &Path,
    collector_key: &str,
    config: &ObserverConfig,
    observed_at: &str,
    authorizer: &CollectionAuthorizer,
) -> Result<Vec<i64>, TargetedObservationError> {
    let collector_id = CollectorId::from_live_key(collector_key)
        .ok_or_else(|| TargetedObservationError::UnsupportedCollector(collector_key.to_owned()))?;
    authorizer.authorize(collector_id)?;

    initialize_database(database_path)?;

    let (event_ids, complete, status) = match collector_key {
        "projects" => observe_projects(database_path, config, observed_at, authorizer)?,
        "project-descriptors" => {
            if config.provenance.project_descriptors {
                observe_descriptors(database_path, config, observed_at, authorizer)?
            } else {
                (Vec::new(), true, Some("disabled".to_owned()))
            }
        }
        "project-python-environments" => {
            if config.provenance.project_environments_enabled {
                observe_project_environments(database_path, config, observed_at, authorizer)?
            } else {
                (Vec::new(), true, Some("disabled".to_owned()))
            }
        }
        "nvm" | "uv" | "rustup" => observe_managed_runtime(
            database_path,
            collector_key,
            config,
            observed_at,
            authorizer,
        )?,
        other => {
            return Err(TargetedObservationError::UnsupportedCollector(
                other.to_owned(),
            ))
        }
    };

    update_live_coverage(
        database_path,
        collector_key,
        complete,
        status.as_deref(),
        observed_at,
    )?;

    Ok(event_ids)
}

fn observe_projects(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    authorizer: &CollectionAuthorizer,
) -> Result<(Vec<i64>, bool, Option<String>), StorageError> {
    let result = collect_projects_guarded(&config.projects_root, || {
        authorizer.verify_current().is_ok()
    });
    persist_project_result(database_path, result, observed_at)
}

fn persist_project_result(
    database_path: &Path,
    result: ProjectScanResult,
    observed_at: &str,
) -> Result<(Vec<i64>, bool, Option<String>), StorageError> {
    let mut event_ids = Vec::new();
    let mut subjects = HashSet::new();

    for project in &result.projects {
        let subject = project
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if subject.is_empty() {
            continue;
        }
        subjects.insert(subject.clone());

        let mut project_record = project.clone();
        if let Ok(Some(prev)) = get_observed_state(database_path, "project", &subject) {
            crate::collectors::project::merge_last_known_good_git(&mut project_record, &prev);
        }

        let outcome = record_observation(
            database_path,
            "project",
            &subject,
            &project_record,
            observed_at,
            "project",
            "project_discovered",
            "project_state_changed",
            LIVE_SOURCE,
            &[],
        )?;
        if let Some(event_id) = outcome.event_id {
            event_ids.push(event_id);
        }
    }

    let removals = reconcile_removals(
        database_path,
        "project",
        &subjects,
        result.complete,
        observed_at,
        "project",
        "project_removed",
        LIVE_SOURCE,
        None::<fn(&str, &Value) -> bool>,
    )?;
    event_ids.extend(removals.into_iter().filter_map(|result| result.event_id));

    Ok((event_ids, result.complete, result.status))
}

fn observe_descriptors(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    authorizer: &CollectionAuthorizer,
) -> Result<(Vec<i64>, bool, Option<String>), StorageError> {
    let projects = collect_projects_guarded(&config.projects_root, || {
        authorizer.verify_current().is_ok()
    });
    if !projects.complete {
        return Ok((Vec::new(), false, projects.status));
    }

    if authorizer.verify_current().is_err() {
        return Ok((
            Vec::new(),
            false,
            Some("collection-policy-changed".to_owned()),
        ));
    }
    let result = collect_project_descriptors_rooted(&projects.projects, &config.projects_root);
    let mut event_ids = Vec::new();
    let mut subjects = HashSet::new();

    for state in &result.states {
        let subject = state
            .get("project")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if subject.is_empty() {
            continue;
        }
        subjects.insert(subject.clone());

        let outcome = record_observation(
            database_path,
            "project_environment",
            &subject,
            state,
            observed_at,
            "project",
            "project_environment_discovered",
            "project_environment_changed",
            LIVE_SOURCE,
            &[],
        )?;
        if let Some(event_id) = outcome.event_id {
            event_ids.push(event_id);
        }
    }

    let authoritative = result.complete && result.status.as_deref() != Some("disabled");
    let removals = reconcile_removals(
        database_path,
        "project_environment",
        &subjects,
        authoritative,
        observed_at,
        "project",
        "project_environment_removed",
        LIVE_SOURCE,
        None::<fn(&str, &Value) -> bool>,
    )?;
    event_ids.extend(removals.into_iter().filter_map(|result| result.event_id));

    Ok((event_ids, result.complete, result.status))
}

fn observe_project_environments(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    authorizer: &CollectionAuthorizer,
) -> Result<(Vec<i64>, bool, Option<String>), StorageError> {
    let projects = collect_projects_guarded(&config.projects_root, || {
        authorizer.verify_current().is_ok()
    });
    if !projects.complete {
        return Ok((Vec::new(), false, projects.status));
    }

    let result = collect_project_python_environments_guarded(
        &projects.projects,
        &config.provenance.project_environment_names,
        || authorizer.verify_current().is_ok(),
    );
    persist_runtime_result(database_path, result, observed_at)
}

fn observe_managed_runtime(
    database_path: &Path,
    collector_key: &str,
    config: &ObserverConfig,
    observed_at: &str,
    authorizer: &CollectionAuthorizer,
) -> Result<(Vec<i64>, bool, Option<String>), StorageError> {
    let result = match collector_key {
        "nvm" => collect_nvm_guarded(&config.provenance, || authorizer.verify_current().is_ok()),
        "uv" => {
            collect_uv_pythons_guarded(&config.provenance, || authorizer.verify_current().is_ok())
        }
        "rustup" => collect_rustup_toolchains_guarded(&config.provenance, || {
            authorizer.verify_current().is_ok()
        }),
        _ => {
            return Err(StorageError::Invalid(
                "unsupported managed runtime collector",
            ))
        }
    };
    persist_runtime_result(database_path, result, observed_at)
}

fn persist_runtime_result(
    database_path: &Path,
    result: CollectorResult,
    observed_at: &str,
) -> Result<(Vec<i64>, bool, Option<String>), StorageError> {
    let mut event_ids = Vec::new();
    let mut subjects = HashSet::new();

    for state in &result.states {
        let subject = runtime_subject(state);
        subjects.insert(subject.clone());

        let outcome = record_observation(
            database_path,
            "runtime",
            &subject,
            state,
            observed_at,
            "software",
            "runtime_discovered",
            "runtime_state_changed",
            LIVE_SOURCE,
            &["active_on_path"],
        )?;
        if let Some(event_id) = outcome.event_id {
            event_ids.push(event_id);
        }
    }

    let authoritative = result.complete && result.status.as_deref() != Some("disabled");
    let owned_source = if result.collector_id == "project-python-environments" {
        "project-venv".to_owned()
    } else {
        result.collector_id.clone()
    };
    let removals = reconcile_removals(
        database_path,
        "runtime",
        &subjects,
        authoritative,
        observed_at,
        "software",
        "runtime_removed",
        LIVE_SOURCE,
        Some(|_subject: &str, state: &Value| {
            state
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or_default()
                == owned_source.as_str()
        }),
    )?;
    event_ids.extend(removals.into_iter().filter_map(|result| result.event_id));

    Ok((event_ids, result.complete, result.status))
}

fn update_live_coverage(
    database_path: &Path,
    collector_id: &str,
    complete: bool,
    status: Option<&str>,
    observed_at: &str,
) -> Result<(), StorageError> {
    let existing: HashMap<String, CoverageRecord> = list_collector_coverage(database_path)?
        .into_iter()
        .map(|record| (record.collector_id.clone(), record))
        .collect();
    let previous = existing.get(collector_id);

    let coverage_status = if status == Some("disabled") {
        CoverageStatus::Unavailable
    } else if complete {
        CoverageStatus::Healthy
    } else if status
        .map(|value| value.contains("unavailable") || value.contains("not-readable"))
        .unwrap_or(false)
    {
        CoverageStatus::Unavailable
    } else {
        CoverageStatus::Degraded
    };

    let last_success_at = if coverage_status == CoverageStatus::Healthy {
        Some(observed_at.to_owned())
    } else {
        previous.and_then(|record| record.last_success_at.clone())
    };

    let reason_code = if coverage_status == CoverageStatus::Healthy {
        None
    } else {
        Some(
            status
                .unwrap_or("incomplete")
                .chars()
                .take(128)
                .collect::<String>(),
        )
    };

    let record = CoverageRecord::new(
        collector_id,
        DeliveryMode::LiveWatched,
        coverage_status,
        last_success_at,
        reason_code,
    )
    .map_err(|_| StorageError::Invalid("invalid live coverage record"))?;

    put_collector_coverage(database_path, &record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProvenanceConfig;
    use crate::storage::{get_observed_state, initialize_database, list_collector_coverage};
    use std::fs;
    use tempfile::tempdir;

    fn config(root: &Path) -> ObserverConfig {
        ObserverConfig {
            database_path: root.join("state/statememory.db"),
            projects_root: root.join("Projects"),
            generated_root: root.join("Generated"),
            project_metadata_path: root.join("projects.json"),
            provenance: ProvenanceConfig {
                nvm_root: Some(root.join("nvm")),
                uv_root: Some(root.join("uv")),
                rustup_root: Some(root.join("rustup")),
                ..ProvenanceConfig::default()
            },
            profiles: crate::profile::ALL_PROFILES.to_vec(),
            profile_selection: crate::config::ProfileSelection::Explicit(
                crate::profile::ALL_PROFILES.to_vec(),
            ),
            first_run_notice_acknowledged: true,
            consented_profiles: Some(crate::profile::ALL_PROFILES.to_vec()),
            historical_access_enabled: true,
            config_path: None,
            admitted_source_bytes: None,
            policy_revision: 0,
        }
    }

    fn write_executable(path: &Path, output: &str) {
        use std::os::unix::fs::PermissionsExt;

        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("#!/bin/sh\necho {output}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn project_refresh_records_only_meaningful_change_and_healthy_coverage() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(config.projects_root.join("WorkbenchOS")).unwrap();
        fs::write(
            config.projects_root.join("WorkbenchOS/Cargo.toml"),
            "[package]\nname='workbenchos'",
        )
        .unwrap();
        initialize_database(&config.database_path).unwrap();

        let first = run_targeted_observation(
            &config.database_path,
            "projects",
            &config,
            "2026-08-19T19:00:01Z",
        )
        .unwrap();
        let second = run_targeted_observation(
            &config.database_path,
            "projects",
            &config,
            "2026-08-19T19:00:02Z",
        )
        .unwrap();

        assert_eq!(first.len(), 1);
        assert!(second.is_empty());
        assert_eq!(
            get_observed_state(&config.database_path, "project", "WorkbenchOS")
                .unwrap()
                .unwrap()["types"],
            serde_json::json!(["rust"])
        );

        let coverage = list_collector_coverage(&config.database_path)
            .unwrap()
            .into_iter()
            .map(|record| (record.collector_id.clone(), record))
            .collect::<HashMap<_, _>>();
        assert_eq!(
            coverage["projects"].delivery_mode,
            DeliveryMode::LiveWatched
        );
        assert_eq!(
            coverage["projects"].coverage_status,
            CoverageStatus::Healthy
        );
    }

    #[test]
    fn unavailable_project_root_does_not_remove_prior_project() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(config.projects_root.join("KeepMe")).unwrap();

        run_targeted_observation(
            &config.database_path,
            "projects",
            &config,
            "2026-08-19T19:00:01Z",
        )
        .unwrap();
        fs::remove_dir_all(&config.projects_root).unwrap();

        let events = run_targeted_observation(
            &config.database_path,
            "projects",
            &config,
            "2026-08-19T19:01:01Z",
        )
        .unwrap();

        assert!(events.is_empty());
        assert!(
            get_observed_state(&config.database_path, "project", "KeepMe")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn descriptor_refresh_records_bounded_project_environment() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        let project = config.projects_root.join("WorkbenchOS");
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("Cargo.toml"),
            "[package]\nname = \"workbenchos\"\n",
        )
        .unwrap();

        let events = run_targeted_observation(
            &config.database_path,
            "project-descriptors",
            &config,
            "2026-08-19T19:02:01Z",
        )
        .unwrap();

        assert_eq!(events.len(), 1);
        let state = get_observed_state(&config.database_path, "project_environment", "WorkbenchOS")
            .unwrap()
            .unwrap();
        assert_eq!(state["descriptors"][0]["path"], "Cargo.toml");
        assert!(state["descriptors"][0].get("sha256").is_some());
    }

    #[test]
    fn project_environment_refresh_records_venv_runtime() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        let project = config.projects_root.join("WorkbenchOS");
        fs::create_dir_all(&project).unwrap();
        write_executable(&project.join(".venv/bin/python"), "Python 3.13.7");

        let events = run_targeted_observation(
            &config.database_path,
            "project-python-environments",
            &config,
            "2026-08-19T19:03:01Z",
        )
        .unwrap();

        assert_eq!(events.len(), 1);
        let runtimes =
            crate::storage::list_observed_states(&config.database_path, "runtime").unwrap();
        assert_eq!(runtimes.len(), 1);
        assert_eq!(runtimes[0].1["source"], "project-venv");
        assert!(runtimes[0].0.contains("WorkbenchOS"));
    }

    #[test]
    fn managed_runtime_refresh_records_only_manager_owned_source() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        write_executable(
            &config.nvm_root().join("versions/node/v22.24.0/bin/node"),
            "v22.24.0",
        );

        let events = run_targeted_observation(
            &config.database_path,
            "nvm",
            &config,
            "2026-08-19T19:04:01Z",
        )
        .unwrap();

        assert_eq!(events.len(), 1);
        let runtimes =
            crate::storage::list_observed_states(&config.database_path, "runtime").unwrap();
        assert_eq!(runtimes.len(), 1);
        assert_eq!(runtimes[0].1["source"], "nvm");

        let coverage = list_collector_coverage(&config.database_path)
            .unwrap()
            .into_iter()
            .map(|record| (record.collector_id.clone(), record))
            .collect::<HashMap<_, _>>();
        assert_eq!(coverage["nvm"].delivery_mode, DeliveryMode::LiveWatched);
        assert_eq!(coverage["nvm"].coverage_status, CoverageStatus::Healthy);
    }
}
