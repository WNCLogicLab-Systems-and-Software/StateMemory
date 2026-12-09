use crate::authorization::{AuthorizationError, CollectionAuthorizer, CollectorId};
use crate::collectors::descriptor::collect_project_descriptors_rooted;
use crate::collectors::project::{collect_projects_configured_guarded, ProjectScanResult};
use crate::collectors::runtime::{
    collect_nvm_guarded, collect_project_python_environments_rooted_guarded,
    collect_rustup_toolchains_guarded, collect_uv_pythons_guarded, CollectorResult,
};
use crate::config::ObserverConfig;
use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
use crate::lifecycle::reconcile_removals;
use crate::observation::record_observation;
use crate::runtime_identity::{
    preserve_runtime_verification, record_runtime_observation, runtime_subject,
};
use crate::snapshot::publish_current_snapshot_with_profiles;
use crate::storage::{
    initialize_database, list_collector_coverage, list_runtime_observed_state_records,
    put_collector_coverage, StorageError,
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
    let result = collect_projects_configured_guarded(
        &config.projects_root,
        config.provenance.repository_relationships,
        || authorizer.verify_current().is_ok(),
    );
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

        let outcome = crate::project_observation::record_project_observation(
            database_path,
            &subject,
            project,
            observed_at,
            LIVE_SOURCE,
        )?;
        if let Some(event_id) = outcome.event_id {
            event_ids.push(event_id);
        }
    }

    let removals = crate::project_observation::reconcile_project_removals(
        database_path,
        &subjects,
        result.complete,
        observed_at,
        LIVE_SOURCE,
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
    let projects = collect_projects_configured_guarded(
        &config.projects_root,
        config.provenance.repository_relationships,
        || authorizer.verify_current().is_ok(),
    );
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
    let projects = collect_projects_configured_guarded(
        &config.projects_root,
        config.provenance.repository_relationships,
        || authorizer.verify_current().is_ok(),
    );
    if !projects.complete {
        return Ok((Vec::new(), false, projects.status));
    }

    let result = collect_project_python_environments_rooted_guarded(
        &projects.projects,
        &config.provenance.project_environment_names,
        &config.projects_root,
        &[], // Targeted refresh has no newly probed base runtime authority.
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

    let previous_records = list_runtime_observed_state_records(database_path)?
        .into_iter()
        .filter(|record| record.state_type == "runtime")
        .map(|record| (record.subject.clone(), record))
        .collect::<HashMap<_, _>>();
    for mut state in result.states.clone() {
        let subject = runtime_subject(&state);
        let previous_time =
            preserve_runtime_verification(&mut state, previous_records.get(&subject));
        subjects.insert(subject.clone());

        let outcome = record_runtime_observation(
            database_path,
            &subject,
            &state,
            observed_at,
            LIVE_SOURCE,
            previous_time.as_deref(),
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
    if result.collector_id == "project-python-environments" && !authoritative {
        crate::runtime_identity::mark_unobserved_environments(database_path, &subjects)?;
    }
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

    #[test]
    fn c1_rooted_metadata_failure_preserves_evidence_clock_and_recovers_without_event() {
        use crate::collectors::runtime::collect_project_python_environments_rooted_guarded;
        for missing_alias in [false, true] {
            let temp = tempdir().unwrap();
            let root = temp.path().join("projects");
            let project = root.join("demo");
            let environment = project.join(".venv");
            fs::create_dir_all(environment.join("bin")).unwrap();
            let base = temp.path().join("python-base");
            write_executable(&base, "must-not-execute");
            let alias = environment.join("bin/python");
            std::os::unix::fs::symlink(&base, &alias).unwrap();
            let cfg = environment.join("pyvenv.cfg");
            fs::write(&cfg, "home = PRIVATE_CFG_CANARY\n").unwrap();
            let projects = [serde_json::json!({"name":"demo", "path":project})];
            let bases = [
                serde_json::json!({"kind":"python", "real_path":base, "version":"Python 3.12.1", "probe_status":null}),
            ];
            let collect = || {
                collect_project_python_environments_rooted_guarded(
                    &projects,
                    &[".venv".into()],
                    &root,
                    &bases,
                    || true,
                )
            };
            let db = temp.path().join("state.db");
            initialize_database(&db).unwrap();
            let initial = collect();
            assert!(initial.complete);
            let subject = runtime_subject(&initial.states[0]);
            let (events, complete, status) =
                persist_runtime_result(&db, initial, "2026-12-04T00:00:00Z").unwrap();
            assert_eq!(events.len(), 1);
            assert!(complete);
            update_live_coverage(
                &db,
                "project-python-environments",
                complete,
                status.as_deref(),
                "2026-12-04T00:00:00Z",
            )
            .unwrap();
            if missing_alias {
                fs::remove_file(&alias).unwrap();
            }
            for invalid in [
                b"PRIVATE_CFG_CANARY".as_slice(),
                b" \n",
                b"version = 3.12.1\n",
                &[255],
            ] {
                fs::write(&cfg, invalid).unwrap();
                let failed = collect();
                assert!(!failed.complete);
                assert!(failed.states.is_empty());
                let (events, complete, status) =
                    persist_runtime_result(&db, failed, "2026-12-04T00:10:00Z").unwrap();
                assert!(events.is_empty());
                assert!(!complete);
                update_live_coverage(
                    &db,
                    "project-python-environments",
                    complete,
                    status.as_deref(),
                    "2026-12-04T00:10:00Z",
                )
                .unwrap();
                let previous = get_observed_state(&db, "runtime", &subject)
                    .unwrap()
                    .unwrap();
                assert_eq!(previous["version"], "Python 3.12.1");
                assert_eq!(previous["environment_metadata_status"], "unavailable");
                let conn = crate::storage::open_database_read_write(&db).unwrap();
                let at: String = conn
                    .query_row(
                        "SELECT observed_at FROM observed_states WHERE state_type='runtime'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(at, "2026-12-04T00:00:00Z");
                let coverage = list_collector_coverage(&db)
                    .unwrap()
                    .into_iter()
                    .find(|c| c.collector_id == "project-python-environments")
                    .unwrap();
                assert_eq!(
                    coverage.last_success_at.as_deref(),
                    Some("2026-12-04T00:00:00Z")
                );
                assert_ne!(coverage.coverage_status, CoverageStatus::Healthy);
                assert!(!previous.to_string().contains("PRIVATE_CFG_CANARY"));
                let mut relation_coverage = ["projects", "project-descriptors"]
                    .map(|id| {
                        CoverageRecord::new(
                            id,
                            DeliveryMode::LiveWatched,
                            CoverageStatus::Healthy,
                            Some("2026-12-04T00:00:00Z".into()),
                            None,
                        )
                        .unwrap()
                    })
                    .to_vec();
                relation_coverage.push(coverage);
                let relation = crate::runtime_relationships::compare(
                    "demo",
                    "python",
                    "3.12.1",
                    ".python-version",
                    &[(subject.clone(), previous)],
                    &relation_coverage,
                );
                assert_eq!(relation["status"], "runtime_unavailable");
                assert_eq!(relation["verified"], false);
            }
            if missing_alias {
                std::os::unix::fs::symlink(&base, &alias).unwrap();
            }
            fs::write(&cfg, "home = PRIVATE_CFG_CANARY\n").unwrap();
            let recovered = collect();
            assert!(recovered.complete);
            let (events, complete, status) =
                persist_runtime_result(&db, recovered, "2026-12-04T00:20:00Z").unwrap();
            assert!(events.is_empty());
            assert!(complete);
            update_live_coverage(
                &db,
                "project-python-environments",
                complete,
                status.as_deref(),
                "2026-12-04T00:20:00Z",
            )
            .unwrap();
            let conn = crate::storage::open_database_read_write(&db).unwrap();
            let count: i64 = conn
                .query_row("SELECT count(*) FROM events", [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 1);
            let at: String = conn
                .query_row(
                    "SELECT observed_at FROM observed_states WHERE state_type='runtime'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(at, "2026-12-04T00:20:00Z");
            assert_eq!(
                get_observed_state(&db, "runtime", &subject)
                    .unwrap()
                    .unwrap()["environment_metadata_status"],
                "observed"
            );
        }
    }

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
        fs::create_dir_all(config.projects_root.join("example-project")).unwrap();
        fs::write(
            config.projects_root.join("example-project/Cargo.toml"),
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
            get_observed_state(&config.database_path, "project", "example-project")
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
        let project = config.projects_root.join("example-project");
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
        let state = get_observed_state(
            &config.database_path,
            "project_environment",
            "example-project",
        )
        .unwrap()
        .unwrap();
        assert_eq!(state["descriptors"][0]["path"], "Cargo.toml");
        assert!(state["descriptors"][0].get("sha256").is_some());
    }

    #[test]
    fn f06_targeted_runtime_failure_retains_last_good_version_and_timestamp() {
        // Preserve original legacy probe/persistence assertions via explicit,
        // scoped unit-fixture transport. Production acquisition is tested apart.
        crate::collectors::runtime::legacy_environment_fixture::run(|| {
            for collector in ["nvm", "project-python-environments"] {
                let root = tempdir().unwrap();
                let config = config(root.path());
                let executable = if collector == "nvm" {
                    config.nvm_root().join("versions/node/v22.24.0/bin/node")
                } else {
                    config
                        .projects_root
                        .join("example-project/.venv/bin/python")
                };
                let version = if collector == "nvm" {
                    "v22.24.0"
                } else {
                    "Python 3.13.7"
                };
                fs::create_dir_all(&config.projects_root).unwrap();
                write_executable(&executable, version);
                run_targeted_observation(
                    &config.database_path,
                    collector,
                    &config,
                    "2026-08-19T19:00:00Z",
                )
                .unwrap();
                fs::write(&executable, "#!/bin/sh\nexit 1\n").unwrap();
                run_targeted_observation(
                    &config.database_path,
                    collector,
                    &config,
                    "2026-08-19T19:10:00Z",
                )
                .unwrap();
                let records =
                    crate::storage::list_observed_state_records(&config.database_path).unwrap();
                let runtime = records
                    .iter()
                    .find(|record| record.state_type == "runtime")
                    .unwrap();
                assert_eq!(runtime.state["version"], version);
                assert_eq!(runtime.state["probe_status"], "probe-failed");
                assert_eq!(runtime.observed_at, "2026-08-19T19:00:00Z");
                let coverage = list_collector_coverage(&config.database_path)
                    .unwrap()
                    .into_iter()
                    .find(|record| record.collector_id == collector)
                    .unwrap();
                assert_eq!(coverage.coverage_status, CoverageStatus::Degraded);
                assert_eq!(coverage.reason_code.as_deref(), Some("probe-failed"));
                assert_eq!(
                    coverage.last_success_at.as_deref(),
                    Some("2026-08-19T19:00:00Z")
                );
            }
        });
    }

    #[test]
    fn f06_uncertain_venv_inner_discovery_preserves_periodic_and_targeted_state() {
        // Preserve original legacy probe/persistence assertions via explicit,
        // scoped unit-fixture transport. Production acquisition is tested apart.
        crate::collectors::runtime::legacy_environment_fixture::run(|| {
            for targeted in [false, true] {
                let root = tempdir().unwrap();
                let config = config(root.path());
                let environment = config.projects_root.join("example-project/.venv");
                write_executable(&environment.join("bin/python"), "Python 3.13.7");
                let observe = |time| {
                    if targeted {
                        run_targeted_observation(
                            &config.database_path,
                            "project-python-environments",
                            &config,
                            time,
                        )
                        .unwrap();
                    } else {
                        crate::scan::run_scan_with_specs(
                            &config.database_path,
                            &config,
                            time,
                            Some(""),
                            &[],
                        )
                        .unwrap();
                    }
                };
                observe("2026-08-19T19:00:00Z");
                fs::remove_dir_all(environment.join("bin")).unwrap();
                let unavailable = environment.join("bin");
                std::os::unix::fs::symlink(&unavailable, &unavailable).unwrap();
                observe("2026-08-19T19:10:00Z");
                let records =
                    crate::storage::list_observed_state_records(&config.database_path).unwrap();
                let runtime = records
                    .iter()
                    .find(|record| record.state_type == "runtime")
                    .expect("uncertain inner discovery must retain prior installation");
                assert_eq!(runtime.state["version"], "Python 3.13.7");
                assert_eq!(runtime.observed_at, "2026-08-19T19:00:00Z");
                let coverage = list_collector_coverage(&config.database_path)
                    .unwrap()
                    .into_iter()
                    .find(|record| record.collector_id == "project-python-environments")
                    .unwrap();
                assert_eq!(coverage.coverage_status, CoverageStatus::Unavailable);
                assert_eq!(
                    coverage.reason_code.as_deref(),
                    Some("environment-not-readable")
                );
                assert_eq!(
                    coverage.last_success_at.as_deref(),
                    Some("2026-08-19T19:00:00Z")
                );
            }
        });
    }

    #[test]
    fn f06_review_runtime_lookup_ignores_hidden_or_unrelated_malformed_json() {
        for (state_type, profile, status) in [
            ("unrelated", "core", "resolved"),
            ("runtime", "core", "resolved"),
            ("runtime", "developer", "unresolved"),
        ] {
            let root = tempdir().unwrap();
            let database = root.path().join("state.db");
            initialize_database(&database).unwrap();
            crate::storage::put_observed_state(
                &database,
                state_type,
                "hidden",
                "2026-08-19T19:00:00Z",
                &serde_json::json!({}),
            )
            .unwrap();
            let connection = crate::storage::open_database_read_write(&database).unwrap();
            connection.execute("UPDATE observed_states SET state_json = '{', attribution_profile = ?, attribution_status = ?", rusqlite::params![profile, status]).unwrap();
            let result = persist_runtime_result(
                &database,
                CollectorResult {
                    collector_id: "nvm".to_owned(),
                    complete: false,
                    states: vec![],
                    status: Some("not-readable".to_owned()),
                },
                "2026-08-19T19:10:00Z",
            );
            assert!(
                result.is_ok(),
                "runtime lookup must not decode hidden or unrelated rows"
            );
            let raw: String = connection
                .query_row("SELECT state_json FROM observed_states", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(raw, "{");
        }
    }

    #[test]
    fn f06_review_runtime_lookup_does_not_promote_misattributed_prior_version() {
        let root = tempdir().unwrap();
        let database = root.path().join("state.db");
        initialize_database(&database).unwrap();
        let old = serde_json::json!({"kind": "node", "manager": "nvm", "source": "nvm", "install_root": "/synthetic/runtime", "version": "v9.9.9"});
        let subject = runtime_subject(&old);
        crate::storage::put_observed_state(
            &database,
            "runtime",
            &subject,
            "2026-08-19T19:00:00Z",
            &old,
        )
        .unwrap();
        let connection = crate::storage::open_database_read_write(&database).unwrap();
        connection
            .execute(
                "UPDATE observed_states SET attribution_profile = 'core'",
                [],
            )
            .unwrap();
        let mut current = old;
        current["version"] = Value::Null;
        current["probe_status"] = Value::String("probe-failed".to_owned());
        persist_runtime_result(
            &database,
            CollectorResult {
                collector_id: "nvm".to_owned(),
                complete: false,
                states: vec![current],
                status: Some("probe-failed".to_owned()),
            },
            "2026-08-19T19:10:00Z",
        )
        .unwrap();
        let current = get_observed_state(&database, "runtime", &subject)
            .unwrap()
            .unwrap();
        assert!(current["version"].is_null());
        let before: Option<String> = connection
            .query_row(
                "SELECT before_state FROM events ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            before.is_none(),
            "misattributed prior state must not enter authorized event evidence"
        );
    }

    #[test]
    fn project_environment_refresh_records_venv_runtime() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        let project = config.projects_root.join("example-project");
        fs::create_dir_all(&project).unwrap();
        write_executable(&project.join(".venv/bin/python"), "Python 3.13.7");

        fs::write(project.join(".venv/pyvenv.cfg"), "home = synthetic-base\n").unwrap();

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
        assert!(runtimes[0].0.contains("example-project"));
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
    #[test]
    fn r06_targeted_environment_refresh_never_executes_project_interpreter() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempdir().unwrap();
        let config = config(root.path());
        let project = config.projects_root.join("example-project");
        fs::create_dir_all(project.join(".venv/bin")).unwrap();
        let marker = root.path().join("executed");
        let executable = project.join(".venv/bin/python");
        fs::write(
            &executable,
            format!(
                "#!/bin/sh\nprintf yes > '{}'\nprintf 'Python 3.12.1\\n'\n",
                marker.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        run_targeted_observation(
            &config.database_path,
            "project-python-environments",
            &config,
            "2026-12-04T00:00:00Z",
        )
        .unwrap();
        assert!(!marker.exists(), "targeted refresh executed project script");
    }
}

#[cfg(test)]
mod git_reliability_04a_tests {
    use super::*;
    use crate::storage::{
        get_observed_state, initialize_database, list_observed_state_records, put_observed_state,
    };
    use serde_json::json;
    use tempfile::tempdir;
    fn project(head: &str, status: &str, dirty: Value) -> Value {
        json!({"name":"fixture", "path":"/synthetic/fixture", "classification":"git_repository", "types":[],
        "git":{"is_repo":true,"branch":"main","head":head,"last_commit_at":"2026-01-01T00:00:00Z","remote":"https://example.invalid/repo","dirty":dirty,"detached":false,"is_worktree":false,"probe_status":status,
        "probe_results":{"head":"verified","branch":"verified","commit_time":"verified","remote":"verified","status": if status=="healthy" {"verified"}else{"failed"}}}})
    }
    fn persist(db: &Path, value: Value, at: &str) -> Vec<i64> {
        persist_project_result(
            db,
            ProjectScanResult {
                complete: false,
                projects: vec![value],
                status: Some("git-probe-incomplete".into()),
            },
            at,
        )
        .unwrap()
        .0
    }
    #[test]
    fn f05_partial_failure_retains_dirty_without_false_event_or_freshness() {
        let root = tempdir().unwrap();
        let db = root.path().join("state.db");
        initialize_database(&db).unwrap();
        persist(
            &db,
            project("first", "healthy", json!(true)),
            "2026-01-01T00:00:00Z",
        );
        assert!(persist(
            &db,
            project("first", "partial_status_failed", Value::Null),
            "2026-01-02T00:00:00Z"
        )
        .is_empty());
        let state = get_observed_state(&db, "project", "fixture")
            .unwrap()
            .unwrap();
        assert_eq!(state["git"]["dirty"], true);
        let records = list_observed_state_records(&db).unwrap();
        assert_eq!(records[0].observed_at, "2026-01-01T00:00:00Z");
        assert!(persist(
            &db,
            project("first", "healthy", json!(true)),
            "2026-01-03T00:00:00Z"
        )
        .is_empty());
        assert_eq!(
            list_observed_state_records(&db).unwrap()[0].observed_at,
            "2026-01-03T00:00:00Z"
        );
    }
    #[test]
    fn f05_partial_success_records_real_head_change_and_preserves_stale_clock() {
        let root = tempdir().unwrap();
        let db = root.path().join("state.db");
        initialize_database(&db).unwrap();
        persist(
            &db,
            project("first", "healthy", json!(true)),
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(
            persist(
                &db,
                project("second", "partial_status_failed", Value::Null),
                "2026-01-02T00:00:00Z"
            )
            .len(),
            1
        );
        assert_eq!(
            get_observed_state(&db, "project", "fixture")
                .unwrap()
                .unwrap()["git"]["head"],
            "second"
        );
        assert_eq!(
            list_observed_state_records(&db).unwrap()[0].observed_at,
            "2026-01-01T00:00:00Z"
        );
    }
    #[test]
    fn f05_hidden_predecessor_does_not_enter_visible_event_or_merge() {
        let root = tempdir().unwrap();
        let db = root.path().join("state.db");
        initialize_database(&db).unwrap();
        let previous = project("hidden-private-canary", "healthy", json!(true));
        put_observed_state(&db, "project", "fixture", "2026-01-01T00:00:00Z", &previous).unwrap();
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute("UPDATE observed_states SET attribution_profile='ai', attribution_status='resolved', state_json='malformed-hidden-private-canary'",[]).unwrap();
        assert_eq!(
            persist(
                &db,
                project("current", "partial_status_failed", Value::Null),
                "2026-01-02T00:00:00Z"
            )
            .len(),
            1
        );
        let text:String=conn.query_row("SELECT COALESCE(before_state,'') || after_state FROM events ORDER BY id DESC LIMIT 1",[],|r|r.get(0)).unwrap();
        assert!(!text.contains("hidden-private-canary"));
    }
    #[test]
    fn f05_remote_retention_and_authoritative_empty_are_distinct() {
        let root = tempdir().unwrap();
        let db = root.path().join("state.db");
        initialize_database(&db).unwrap();
        persist(
            &db,
            project("first", "healthy", json!(true)),
            "2026-01-01T00:00:00Z",
        );
        let mut partial = project("first", "partial_probe_failed", json!(true));
        partial["git"]["remote"] = Value::Null;
        partial["git"]["probe_results"]["remote"] = json!("failed");
        assert!(persist(&db, partial.clone(), "2026-01-02T00:00:00Z").is_empty());
        assert_eq!(
            get_observed_state(&db, "project", "fixture")
                .unwrap()
                .unwrap()["git"]["remote"],
            "https://example.invalid/repo"
        );
        partial["git"]["probe_results"]["remote"] = json!("not_configured");
        assert_eq!(persist(&db, partial, "2026-01-03T00:00:00Z").len(), 1);
        assert!(get_observed_state(&db, "project", "fixture")
            .unwrap()
            .unwrap()["git"]["remote"]
            .is_null());
    }
    #[test]
    fn f05_removal_requires_authoritative_discovery_and_skips_hidden_records() {
        let root = tempdir().unwrap();
        let db = root.path().join("state.db");
        initialize_database(&db).unwrap();
        persist(
            &db,
            project("first", "healthy", json!(false)),
            "2026-01-01T00:00:00Z",
        );
        put_observed_state(&db, "project", "hidden", "2026-01-01T00:00:00Z", &json!({})).unwrap();
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute("UPDATE observed_states SET attribution_profile='ai',state_json='malformed-private-canary' WHERE subject='hidden'",[]).unwrap();
        let empty = |complete| ProjectScanResult {
            complete,
            projects: vec![],
            status: None,
        };
        assert!(
            persist_project_result(&db, empty(false), "2026-01-02T00:00:00Z")
                .unwrap()
                .0
                .is_empty()
        );
        assert!(get_observed_state(&db, "project", "fixture")
            .unwrap()
            .is_some());
        assert_eq!(
            persist_project_result(&db, empty(true), "2026-01-03T00:00:00Z")
                .unwrap()
                .0
                .len(),
            1
        );
        assert!(get_observed_state(&db, "project", "fixture")
            .unwrap()
            .is_none());
        let remaining: i64 = conn
            .query_row(
                "SELECT count(*) FROM observed_states WHERE subject='hidden'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining, 1);
    }
    #[test]
    fn f05_verified_nonrepository_survives_failed_detection_and_recovers_silently() {
        let root = tempdir().unwrap();
        let db = root.path().join("state.db");
        initialize_database(&db).unwrap();
        let plain = json!({"name":"fixture","path":"/synthetic/fixture","classification":"project_directory","types":[],"git":{"is_repo":false,"probe_status":"not_a_repo","branch":null,"head":null,"last_commit_at":null,"remote":null,"dirty":false,"detached":false,"is_worktree":false}});
        persist(&db, plain.clone(), "2026-01-01T00:00:00Z");
        let mut failed = plain.clone();
        failed["git"]["is_repo"] = Value::Null;
        failed["git"]["dirty"] = Value::Null;
        failed["git"]["probe_status"] = json!("missing_executable");
        assert!(persist(&db, failed, "2026-01-02T00:00:00Z").is_empty());
        assert_eq!(
            get_observed_state(&db, "project", "fixture")
                .unwrap()
                .unwrap()["git"]["is_repo"],
            false
        );
        assert!(persist(&db, plain, "2026-01-03T00:00:00Z").is_empty());
        assert_eq!(
            persist(
                &db,
                project("new-head", "partial_status_failed", Value::Null),
                "2026-01-04T00:00:00Z"
            )
            .len(),
            1
        );
        assert_eq!(
            get_observed_state(&db, "project", "fixture")
                .unwrap()
                .unwrap()["git"]["is_repo"],
            true
        );
        let state = get_observed_state(&db, "project", "fixture")
            .unwrap()
            .unwrap();
        assert!(
            state["git"]["dirty"].is_null(),
            "nonrepository clean placeholder is inapplicable"
        );
        assert_ne!(state["git"]["last_known_good_preserved"], true);
        assert!(
            persist(
                &db,
                project("new-head", "healthy", json!(true)),
                "2026-01-05T00:00:00Z"
            )
            .len()
                == 1
        );
        assert_eq!(
            get_observed_state(&db, "project", "fixture")
                .unwrap()
                .unwrap()["git"]["dirty"],
            true
        );
    }

    #[test]
    fn c1_nonrepository_does_not_supply_failed_repository_subprobes() {
        for probe in [
            "branch",
            "head",
            "commit_time",
            "remote",
            "status",
            "metadata",
        ] {
            let root = tempdir().unwrap();
            let db = root.path().join("state.db");
            initialize_database(&db).unwrap();
            // Structural worktree metadata can exist even with negative Git detection.
            let plain = json!({"name":"fixture","path":"/synthetic/fixture","classification":"project_directory","types":[],"git":{"is_repo":false,"probe_status":"not_a_repo","branch":null,"head":null,"last_commit_at":null,"remote":null,"dirty":false,"detached":false,"is_worktree":true,"git_dir":"/synthetic/old-git","common_dir":"/synthetic/old-common"}});
            persist(&db, plain, "2026-01-01T00:00:00Z");
            let mut current = project("new-head", "partial_probe_failed", json!(true));
            current["git"]["probe_results"]["status"] = json!("verified");
            current["git"]["probe_results"][probe] = json!("failed");
            let fields: &[&str] = match probe {
                "branch" => &["branch", "detached"],
                "head" => &["head"],
                "commit_time" => &["last_commit_at"],
                "remote" => &["remote"],
                "status" => &["dirty"],
                "metadata" => &["git_dir", "common_dir"],
                _ => unreachable!(),
            };
            for field in fields {
                current["git"][*field] = Value::Null;
            }
            let expected = current.clone();
            assert_eq!(persist(&db, current, "2026-01-02T00:00:00Z").len(), 1);
            let state = get_observed_state(&db, "project", "fixture")
                .unwrap()
                .unwrap();
            for field in fields {
                assert!(state["git"][*field].is_null(), "{probe}: {field}");
            }
            for field in [
                "branch",
                "head",
                "last_commit_at",
                "remote",
                "dirty",
                "detached",
                "is_worktree",
            ] {
                assert_eq!(
                    state["git"][field], expected["git"][field],
                    "successful or unknown {field}"
                );
            }
            assert_ne!(state["git"]["last_known_good_preserved"], true, "{probe}");
        }
    }

    #[test]
    fn c1_preservation_marker_requires_retained_evidence() {
        let root = tempdir().unwrap();
        let db = root.path().join("state.db");
        initialize_database(&db).unwrap();
        let mut previous = project("first", "healthy", json!(true));
        previous["git"]["remote"] = Value::Null;
        previous["git"]["probe_results"]["remote"] = json!("not_configured");
        persist(&db, previous.clone(), "2026-01-01T00:00:00Z");
        previous["git"]["probe_status"] = json!("partial_probe_failed");
        previous["git"]["probe_results"]["remote"] = json!("failed");
        assert!(persist(&db, previous, "2026-01-02T00:00:00Z").is_empty());
        let state = get_observed_state(&db, "project", "fixture")
            .unwrap()
            .unwrap();
        assert!(state["git"]["remote"].is_null());
        assert_ne!(state["git"]["last_known_good_preserved"], true);
    }
}
