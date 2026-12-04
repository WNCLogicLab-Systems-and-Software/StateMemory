use crate::authorization::{AuthorizationError, CollectionAuthorizer, CollectorId};
use crate::collectors::descriptor::collect_project_descriptors_rooted;
use crate::collectors::project::collect_projects_configured_guarded;
use crate::collectors::runtime::{
    collect_nvm_guarded, collect_project_python_environments_rooted_guarded,
    collect_rustup_toolchains_guarded, collect_uv_pythons_guarded,
    scan_path_runtime_collection_guarded, CollectorResult, RuntimeSpec, DEFAULT_RUNTIME_SPECS,
};
use crate::config::ObserverConfig;
use crate::daily_views::render_daily_views;
use crate::history::{
    list_events_by_types_with_profiles, list_events_for_date_with_profiles,
    summarize_history_with_profiles,
};
use crate::lifecycle::{reconcile_removals, record_removal};
use crate::observation::record_observation;
use crate::obsidian_semantics::render_obsidian_semantic_views_with_profiles;
use crate::project_metadata::{load_project_metadata, ProjectMetadataError};
use crate::project_views::{render_project_base_views, render_project_metadata_views};
use crate::runtime_identity::{
    preserve_runtime_verification, reconcile_runtime_evidence, record_runtime_observation,
    runtime_subject,
};
use crate::runtime_views::render_runtime_views_with_cleanup;
use crate::setup_history_views::render_setup_history_view;
use crate::snapshot::{
    persist_periodic_scan_coverage, publish_current_snapshot_with_profiles, PeriodicCoverageInput,
    SnapshotError,
};
use crate::storage::{
    delete_observed_state, get_observed_state, initialize_database, list_observed_states,
    list_runtime_observed_state_records, put_observed_state, StorageError,
};
use crate::system_provenance_views::render_system_provenance_view;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::Path;

pub const SCAN_SOURCE: &str = "statememory-scan";

const SETUP_EVENT_TYPES: &[&str] = &[
    "software_installed",
    "software_upgraded",
    "software_removed",
    "software_purged",
];

const PROVENANCE_EVENT_TYPES: &[&str] = &[
    "runtime_discovered",
    "runtime_state_changed",
    "runtime_removed",
    "project_discovered",
    "project_state_changed",
    "project_removed",
    "project_environment_discovered",
    "project_environment_changed",
    "project_environment_removed",
];

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub projects: usize,
    pub runtimes: usize,
    pub changes: usize,
    pub dry_run: bool,
    pub generated_files: usize,
    pub project_environments: usize,
    pub project_descriptors: usize,
    pub coverage: BTreeMap<String, PeriodicCoverageInput>,
}

#[derive(Debug)]
pub enum ScanError {
    Storage(StorageError),
    Snapshot(SnapshotError),
    ProjectMetadata(ProjectMetadataError),
    View(std::io::Error),
    Lock(crate::database_lock::DatabaseLockError),
    Unauthorized(String),
}

impl fmt::Display for ScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
            Self::ProjectMetadata(error) => write!(formatter, "{error}"),
            Self::View(error) => write!(formatter, "{error}"),
            Self::Lock(error) => write!(formatter, "{error}"),
            Self::Unauthorized(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ScanError {}

impl From<AuthorizationError> for ScanError {
    fn from(value: AuthorizationError) -> Self {
        Self::Unauthorized(value.to_string())
    }
}

impl From<StorageError> for ScanError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<SnapshotError> for ScanError {
    fn from(value: SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

impl From<ProjectMetadataError> for ScanError {
    fn from(value: ProjectMetadataError) -> Self {
        Self::ProjectMetadata(value)
    }
}

impl From<std::io::Error> for ScanError {
    fn from(value: std::io::Error) -> Self {
        Self::View(value)
    }
}

impl From<crate::database_lock::DatabaseLockError> for ScanError {
    fn from(value: crate::database_lock::DatabaseLockError) -> Self {
        Self::Lock(value)
    }
}

pub fn preview_scan(config: &ObserverConfig, runtime_search_path: Option<&str>) -> ScanResult {
    preview_scan_with_specs(config, runtime_search_path, DEFAULT_RUNTIME_SPECS)
}

pub fn preview_scan_with_authorizer(
    config: &ObserverConfig,
    runtime_search_path: Option<&str>,
    authorizer: &CollectionAuthorizer,
) -> ScanResult {
    preview_scan_with_specs_authorized(
        config,
        runtime_search_path,
        DEFAULT_RUNTIME_SPECS,
        authorizer,
    )
}

pub fn preview_scan_with_specs(
    config: &ObserverConfig,
    runtime_search_path: Option<&str>,
    runtime_specs: &[RuntimeSpec],
) -> ScanResult {
    let Ok(authorizer) = CollectionAuthorizer::from_config(config, false) else {
        return empty_scan_result(true);
    };
    preview_scan_with_specs_authorized(config, runtime_search_path, runtime_specs, &authorizer)
}

pub fn preview_scan_with_specs_authorized(
    config: &ObserverConfig,
    runtime_search_path: Option<&str>,
    runtime_specs: &[RuntimeSpec],
    authorizer: &CollectionAuthorizer,
) -> ScanResult {
    if authorizer
        .authorize(CollectorId::V1CompatibilityScan)
        .is_err()
    {
        return empty_scan_result(true);
    }

    let project_result = collect_projects_configured_guarded(
        &config.projects_root,
        config.provenance.repository_relationships,
        || authorizer.verify_current().is_ok(),
    );
    let projects = project_result.projects.clone();
    let path_result =
        match scan_path_runtime_collection_guarded(runtime_specs, runtime_search_path, || {
            authorizer.verify_current()
        }) {
            Ok(states) => states,
            Err(_) => return empty_scan_result(true),
        };

    if authorizer.verify_current().is_err() {
        return empty_scan_result(true);
    }
    let manager_results = vec![
        collect_nvm_guarded(&config.provenance, || authorizer.verify_current().is_ok()),
        {
            if authorizer.verify_current().is_err() {
                return empty_scan_result(true);
            }
            collect_uv_pythons_guarded(&config.provenance, || authorizer.verify_current().is_ok())
        },
        {
            if authorizer.verify_current().is_err() {
                return empty_scan_result(true);
            }
            collect_rustup_toolchains_guarded(&config.provenance, || {
                authorizer.verify_current().is_ok()
            })
        },
    ];

    if authorizer.verify_current().is_err() {
        return empty_scan_result(true);
    }
    let project_environment_result = if config.provenance.project_environments_enabled {
        collect_project_python_environments_rooted_guarded(
            &projects,
            &config.provenance.project_environment_names,
            &config.projects_root,
            &path_result
                .states
                .iter()
                .cloned()
                .chain(
                    manager_results
                        .iter()
                        .flat_map(|r| r.states.iter().cloned()),
                )
                .collect::<Vec<_>>(),
            || authorizer.verify_current().is_ok(),
        )
    } else {
        CollectorResult::disabled("project-python-environments")
    };

    if authorizer.verify_current().is_err() {
        return empty_scan_result(true);
    }
    let descriptor_result = if config.provenance.project_descriptors {
        collect_project_descriptors_rooted(&projects, &config.projects_root)
    } else {
        CollectorResult::disabled("project-descriptors")
    };

    if authorizer.verify_current().is_err() {
        return empty_scan_result(true);
    }
    let mut managed_for_reconciliation = manager_results.clone();
    managed_for_reconciliation.push(project_environment_result.clone());
    let runtimes = reconcile_runtime_evidence(&path_result.states, &managed_for_reconciliation);

    let coverage = build_coverage(
        &path_result,
        project_result.complete,
        project_result.status,
        &manager_results,
        &project_environment_result,
        &descriptor_result,
    );

    if authorizer.verify_current().is_err() {
        return empty_scan_result(true);
    }
    ScanResult {
        projects: projects.len(),
        runtimes: runtimes.len(),
        changes: 0,
        dry_run: true,
        generated_files: 0,
        project_environments: project_environment_result.states.len(),
        project_descriptors: descriptor_result.states.len(),
        coverage,
    }
}

fn empty_scan_result(dry_run: bool) -> ScanResult {
    ScanResult {
        projects: 0,
        runtimes: 0,
        changes: 0,
        dry_run,
        generated_files: 0,
        project_environments: 0,
        project_descriptors: 0,
        coverage: BTreeMap::new(),
    }
}

pub fn run_scan(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
) -> Result<ScanResult, ScanError> {
    let authorizer = CollectionAuthorizer::from_config(config, false)?;
    run_scan_with_specs_authorized(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        DEFAULT_RUNTIME_SPECS,
        &authorizer,
    )
}

pub fn run_scan_with_authorizer(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    authorizer: &CollectionAuthorizer,
) -> Result<ScanResult, ScanError> {
    run_scan_with_specs_authorized(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        DEFAULT_RUNTIME_SPECS,
        authorizer,
    )
}

pub fn run_scan_with_specs(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    runtime_specs: &[RuntimeSpec],
) -> Result<ScanResult, ScanError> {
    let authorizer = CollectionAuthorizer::from_config(config, false)?;
    run_scan_with_specs_authorized(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        runtime_specs,
        &authorizer,
    )
}

pub fn run_scan_with_specs_authorized(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    runtime_specs: &[RuntimeSpec],
    authorizer: &CollectionAuthorizer,
) -> Result<ScanResult, ScanError> {
    let result = run_scan_with_specs_inner(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        runtime_specs,
        authorizer,
    );
    crate::reconcile::verify_operation_policy(config, authorizer, observed_at, true)
        .map_err(|e| ScanError::Unauthorized(e.to_string()))?;
    result
}

fn run_scan_with_specs_inner(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    runtime_specs: &[RuntimeSpec],
    authorizer: &CollectionAuthorizer,
) -> Result<ScanResult, ScanError> {
    let _op_lock = crate::database_lock::acquire_operation_lock(database_path)?;
    if authorizer
        .authorize(CollectorId::V1CompatibilityScan)
        .is_err()
    {
        // A policy reduction admitted before invocation still revokes previous
        // ordinary outputs, even though no compatibility collector may run.
        authorizer.verify_current()?;
        let established_database = database_path.is_file();
        initialize_database(database_path)?;
        if established_database {
            crate::reconcile::refresh_visibility_projections(config, observed_at)
                .map_err(|error| ScanError::Unauthorized(error.to_string()))?;
        }
        return Ok(empty_scan_result(false));
    }

    let project_metadata = if config.project_metadata_path.exists() {
        Some(load_project_metadata(Some(&config.project_metadata_path))?)
    } else {
        None
    };

    let project_result = collect_projects_configured_guarded(
        &config.projects_root,
        config.provenance.repository_relationships,
        || authorizer.verify_current().is_ok(),
    );
    let projects = project_result.projects.clone();
    let path_result =
        scan_path_runtime_collection_guarded(runtime_specs, runtime_search_path, || {
            authorizer.verify_current()
        })?;

    authorizer.verify_current()?;
    let manager_results = vec![
        {
            authorizer.verify_current()?;
            collect_nvm_guarded(&config.provenance, || authorizer.verify_current().is_ok())
        },
        {
            authorizer.verify_current()?;
            collect_uv_pythons_guarded(&config.provenance, || authorizer.verify_current().is_ok())
        },
        {
            authorizer.verify_current()?;
            collect_rustup_toolchains_guarded(&config.provenance, || {
                authorizer.verify_current().is_ok()
            })
        },
    ];

    authorizer.verify_current()?;
    let project_environment_result = if config.provenance.project_environments_enabled {
        collect_project_python_environments_rooted_guarded(
            &projects,
            &config.provenance.project_environment_names,
            &config.projects_root,
            &path_result
                .states
                .iter()
                .cloned()
                .chain(
                    manager_results
                        .iter()
                        .flat_map(|r| r.states.iter().cloned()),
                )
                .collect::<Vec<_>>(),
            || authorizer.verify_current().is_ok(),
        )
    } else {
        CollectorResult::disabled("project-python-environments")
    };

    authorizer.verify_current()?;
    let descriptor_result = if config.provenance.project_descriptors {
        collect_project_descriptors_rooted(&projects, &config.projects_root)
    } else {
        CollectorResult::disabled("project-descriptors")
    };
    let descriptor_states = descriptor_result.states.clone();

    authorizer.verify_current()?;
    let mut managed_for_reconciliation = manager_results.clone();
    managed_for_reconciliation.push(project_environment_result.clone());
    let mut runtimes = reconcile_runtime_evidence(&path_result.states, &managed_for_reconciliation);

    let mut coverage = build_coverage(
        &path_result,
        project_result.complete,
        project_result.status.clone(),
        &manager_results,
        &project_environment_result,
        &descriptor_result,
    );

    initialize_database(database_path)?;
    let mut changes = 0_usize;

    for project in &projects {
        let project = project.clone();
        let subject = project
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if subject.is_empty() {
            continue;
        }
        let outcome = crate::project_observation::record_project_observation(
            database_path,
            &subject,
            &project,
            observed_at,
            SCAN_SOURCE,
        )?;
        changes += if outcome.changed { 1 } else { 0 };
    }

    let previous_runtime_records = list_runtime_observed_state_records(database_path)?
        .into_iter()
        .filter(|record| record.state_type == "runtime")
        .map(|record| (record.subject.clone(), record))
        .collect::<HashMap<_, _>>();
    let previous_runtime_times = previous_runtime_records
        .iter()
        .map(|(subject, record)| (subject.clone(), record.observed_at.clone()))
        .collect::<HashMap<_, _>>();
    for runtime in &mut runtimes {
        let subject = runtime_subject(runtime);
        let previous_time =
            preserve_runtime_verification(runtime, previous_runtime_records.get(&subject));
        migrate_legacy_runtime_current_state(database_path, runtime, &subject, observed_at)?;
        let outcome = record_runtime_observation(
            database_path,
            &subject,
            runtime,
            observed_at,
            SCAN_SOURCE,
            previous_time.as_deref(),
        )?;
        changes += if outcome.changed { 1 } else { 0 };
    }

    let mut descriptor_subjects = HashSet::new();
    for state in &descriptor_states {
        let subject = state
            .get("project")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if subject.is_empty() {
            continue;
        }
        descriptor_subjects.insert(subject.to_owned());
        let outcome = record_observation(
            database_path,
            "project_environment",
            subject,
            state,
            observed_at,
            "project",
            "project_environment_discovered",
            "project_environment_changed",
            SCAN_SOURCE,
            &[],
        )?;
        changes += if outcome.changed { 1 } else { 0 };
    }

    let project_subjects = projects
        .iter()
        .filter_map(|project| project.get("name").and_then(Value::as_str))
        .map(ToOwned::to_owned)
        .collect::<HashSet<_>>();
    changes += crate::project_observation::reconcile_project_removals(
        database_path,
        &project_subjects,
        project_result.complete,
        observed_at,
        SCAN_SOURCE,
    )?
    .len();

    let descriptor_removal_complete = config.provenance.project_descriptors
        && project_result.complete
        && descriptor_result.complete
        && descriptor_result.status.as_deref() != Some("disabled");
    changes += reconcile_removals(
        database_path,
        "project_environment",
        &descriptor_subjects,
        descriptor_removal_complete,
        observed_at,
        "project",
        "project_environment_removed",
        SCAN_SOURCE,
        None::<fn(&str, &Value) -> bool>,
    )?
    .len();

    let mut current_by_source = runtime_subjects_by_source(&runtimes);
    let path_subjects = current_by_source.get("path").cloned().unwrap_or_default();
    let (path_removals, retained_path_states, path_absence_complete) =
        reconcile_path_runtime_absence(
            database_path,
            &path_subjects,
            observed_at,
            &previous_runtime_times,
        )?;
    changes += path_removals;
    if !path_absence_complete {
        if let Some(path_coverage) = coverage.get_mut("path") {
            path_coverage.complete = false;
            path_coverage.status = Some("not-readable".to_owned());
        }
    }

    if !retained_path_states.is_empty() {
        let mut existing_subjects = runtimes.iter().map(runtime_subject).collect::<HashSet<_>>();
        for state in retained_path_states {
            let subject = runtime_subject(&state);
            if existing_subjects.insert(subject) {
                runtimes.push(state);
            }
        }
        runtimes.sort_by_key(runtime_subject);
        current_by_source = runtime_subjects_by_source(&runtimes);
    }

    for manager_result in &manager_results {
        let authoritative =
            manager_result.complete && manager_result.status.as_deref() != Some("disabled");
        let subjects = current_by_source
            .get(&manager_result.collector_id)
            .cloned()
            .unwrap_or_default();
        let source = manager_result.collector_id.clone();
        changes += reconcile_removals(
            database_path,
            "runtime",
            &subjects,
            authoritative,
            observed_at,
            "software",
            "runtime_removed",
            SCAN_SOURCE,
            Some(|_subject: &str, state: &Value| runtime_owned_by(state, source.as_str())),
        )?
        .len();
    }

    let project_environment_complete = config.provenance.project_environments_enabled
        && project_result.complete
        && project_environment_result.complete
        && project_environment_result.status.as_deref() != Some("disabled");
    let runtime_view_cleanup_authoritative =
        runtime_view_cleanup_is_authoritative(&manager_results, project_environment_complete);
    let project_venv_subjects = current_by_source
        .get("project-venv")
        .cloned()
        .unwrap_or_default();
    if !project_environment_complete {
        crate::runtime_identity::mark_unobserved_environments(
            database_path,
            &project_venv_subjects,
        )?;
    }
    changes += reconcile_removals(
        database_path,
        "runtime",
        &project_venv_subjects,
        project_environment_complete,
        observed_at,
        "software",
        "runtime_removed",
        SCAN_SOURCE,
        Some(|_subject: &str, state: &Value| runtime_owned_by(state, "project-venv")),
    )?
    .len();

    let local_date = observed_at.get(..10).unwrap_or(observed_at);
    let daily_events =
        list_events_for_date_with_profiles(database_path, local_date, Some(&config.profiles))?;
    let history_summary = summarize_history_with_profiles(database_path, Some(&config.profiles))?;
    let setup_event_types = SETUP_EVENT_TYPES
        .iter()
        .map(|value| (*value).to_owned())
        .collect::<Vec<_>>();
    let provenance_event_types = PROVENANCE_EVENT_TYPES
        .iter()
        .map(|value| (*value).to_owned())
        .collect::<Vec<_>>();
    let recent_setup_events = list_events_by_types_with_profiles(
        database_path,
        &setup_event_types,
        20,
        Some(&config.profiles),
    )?;
    let recent_provenance_events = list_events_by_types_with_profiles(
        database_path,
        &provenance_event_types,
        30,
        Some(&config.profiles),
    )?;

    // Retained canonical rows stay raw; generated views receive only screened
    // ordinary runtime evidence, including inactive PATH installations.
    let runtimes = runtimes
        .into_iter()
        .map(crate::command_failure_projection::project_runtime)
        .collect::<Vec<_>>();
    authorizer.verify_current()?;
    let mut generated_paths = render_runtime_views_with_cleanup(
        &config.generated_root,
        observed_at,
        &runtimes,
        &daily_events,
        runtime_view_cleanup_authoritative,
    )?
    .into_iter()
    .collect::<HashSet<_>>();

    if project_result.complete {
        if let Some(metadata) = project_metadata.as_ref() {
            generated_paths.extend(render_project_metadata_views(
                &config.generated_root,
                observed_at,
                &projects,
                metadata,
                &daily_events,
                &runtimes,
                &descriptor_states,
            )?);
        } else {
            generated_paths.extend(render_project_base_views(
                &config.generated_root,
                observed_at,
                &projects,
                &daily_events,
                &runtimes,
                &descriptor_states,
            )?);
        }
    } else {
        generated_paths.extend(render_project_base_views(
            &config.generated_root,
            observed_at,
            &projects,
            &daily_events,
            &runtimes,
            &descriptor_states,
        )?);
    }
    generated_paths.extend(render_daily_views(
        &config.generated_root,
        observed_at,
        &projects,
        &runtimes,
        &daily_events,
        &history_summary,
    )?);
    generated_paths.extend(render_setup_history_view(
        &config.generated_root,
        observed_at,
        &history_summary,
        &recent_setup_events,
    )?);

    generated_paths.extend(render_system_provenance_view(
        &config.generated_root,
        observed_at,
        &runtimes,
        &projects,
        &descriptor_states,
        &coverage,
        &recent_provenance_events,
    )?);
    generated_paths.extend(render_obsidian_semantic_views_with_profiles(
        &config.generated_root,
        observed_at,
        &projects,
        &runtimes,
        project_metadata.as_ref(),
        &config.profiles,
    )?);
    authorizer.verify_current()?;
    let generated_files = generated_paths.len();

    persist_periodic_scan_coverage(database_path, &coverage, observed_at)?;
    publish_current_snapshot_with_profiles(
        database_path,
        &config.export_root().join("current-v1.json"),
        observed_at,
        Some(&config.profiles),
    )?;

    Ok(ScanResult {
        projects: projects.len(),
        runtimes: runtimes.len(),
        changes,
        dry_run: false,
        generated_files,
        project_environments: project_environment_result.states.len(),
        project_descriptors: descriptor_states.len(),
        coverage,
    })
}

fn build_coverage(
    path_result: &CollectorResult,
    project_complete: bool,
    project_status: Option<String>,
    manager_results: &[CollectorResult],
    project_environment_result: &CollectorResult,
    descriptor_result: &CollectorResult,
) -> BTreeMap<String, PeriodicCoverageInput> {
    let mut result = BTreeMap::new();
    result.insert(
        "projects".to_owned(),
        PeriodicCoverageInput {
            complete: project_complete,
            status: project_status.clone(),
        },
    );
    result.insert(
        "path".to_owned(),
        PeriodicCoverageInput {
            complete: path_result.complete,
            status: path_result.status.clone(),
        },
    );

    for collector in manager_results {
        result.insert(
            collector.collector_id.clone(),
            PeriodicCoverageInput {
                complete: collector.complete,
                status: collector.status.clone(),
            },
        );
    }

    result.insert(
        project_environment_result.collector_id.clone(),
        PeriodicCoverageInput {
            complete: project_environment_result.complete && project_complete,
            status: if project_complete {
                project_environment_result.status.clone()
            } else {
                project_status.clone()
            },
        },
    );

    let descriptor_disabled = descriptor_result.status.as_deref() == Some("disabled");
    result.insert(
        descriptor_result.collector_id.clone(),
        PeriodicCoverageInput {
            complete: if descriptor_disabled {
                true
            } else {
                descriptor_result.complete && project_complete
            },
            status: if descriptor_disabled {
                Some("disabled".to_owned())
            } else if project_complete {
                descriptor_result.status.clone()
            } else {
                project_status
            },
        },
    );

    result
}

fn runtime_view_cleanup_is_authoritative(
    manager_results: &[CollectorResult],
    project_environment_complete: bool,
) -> bool {
    project_environment_complete
        && manager_results
            .iter()
            .all(|result| result.complete && result.status.as_deref() != Some("disabled"))
}

fn runtime_subjects_by_source(runtimes: &[Value]) -> HashMap<String, HashSet<String>> {
    let mut result = HashMap::<String, HashSet<String>>::new();
    for runtime in runtimes {
        let source = runtime
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("path")
            .to_owned();
        result
            .entry(source)
            .or_default()
            .insert(runtime_subject(runtime));
    }
    result
}

fn reconcile_path_runtime_absence(
    database_path: &Path,
    current_subjects: &HashSet<String>,
    observed_at: &str,
    previous_times: &HashMap<String, String>,
) -> Result<(usize, Vec<Value>, bool), StorageError> {
    let mut removals = 0_usize;
    let mut retained = Vec::new();
    let mut complete = true;

    for (subject, state) in list_observed_states(database_path, "runtime")? {
        if !runtime_owned_by(&state, "path") || current_subjects.contains(&subject) {
            continue;
        }

        let presence = runtime_executable_exists(&state);
        if presence.is_none() {
            complete = false;
            retained.push(state);
            continue;
        }
        if presence == Some(true) {
            let mut inactive = state.clone();
            if let Some(object) = inactive.as_object_mut() {
                object.insert("active_on_path".to_owned(), Value::Bool(false));
            }
            let previous_time = previous_times
                .get(&subject)
                .map(String::as_str)
                .unwrap_or(observed_at);
            put_observed_state(database_path, "runtime", &subject, previous_time, &inactive)?;
            retained.push(inactive);
            continue;
        }

        record_removal(
            database_path,
            "runtime",
            &subject,
            &state,
            observed_at,
            "software",
            "runtime_removed",
            SCAN_SOURCE,
        )?;
        removals += 1;
    }

    Ok((removals, retained, complete))
}

fn runtime_executable_exists(state: &Value) -> Option<bool> {
    let path = state
        .get("real_path")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            state
                .get("executable_path")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
        })?;

    match fs::metadata(path) {
        Ok(_) => Some(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

fn runtime_owned_by(state: &Value, source: &str) -> bool {
    if let Some(stored_source) = state.get("source").and_then(Value::as_str) {
        return stored_source == source;
    }

    let legacy_hint = state
        .get("provenance_hint")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match source {
        "path" => matches!(
            legacy_hint,
            "system-path" | "path" | "snap" | "rustup-or-cargo"
        ),
        "nvm" => legacy_hint == "nvm",
        "uv" => legacy_hint == "uv",
        _ => false,
    }
}

fn migrate_legacy_runtime_current_state(
    database_path: &Path,
    runtime: &Value,
    subject: &str,
    observed_at: &str,
) -> Result<(), StorageError> {
    if get_observed_state(database_path, "runtime", subject)?.is_some() {
        return Ok(());
    }
    if runtime.get("source").and_then(Value::as_str) == Some("project-venv") {
        return Ok(());
    }

    let runtime_name = runtime
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let runtime_real_path = runtime
        .get("real_path")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let runtime_source = runtime
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("path");
    let runtime_hint = runtime
        .get("provenance_hint")
        .and_then(Value::as_str)
        .unwrap_or_default();

    let mut matches = Vec::new();
    for (legacy_subject, state) in list_observed_states(database_path, "runtime")? {
        if state.get("manager").is_some_and(|value| !value.is_null()) {
            continue;
        }
        if state
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            != runtime_name
        {
            continue;
        }
        if state
            .get("real_path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            != runtime_real_path
        {
            continue;
        }
        if runtime_source != "path"
            && state
                .get("provenance_hint")
                .and_then(Value::as_str)
                .unwrap_or_default()
                != runtime_hint
        {
            continue;
        }
        matches.push(legacy_subject);
    }

    if matches.is_empty() {
        return Ok(());
    }

    for legacy_subject in matches {
        delete_observed_state(database_path, "runtime", &legacy_subject)?;
    }
    put_observed_state(database_path, "runtime", subject, observed_at, runtime)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProvenanceConfig;
    use crate::storage::{current_revision, list_observed_states};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::tempdir;

    fn config(root: &Path) -> ObserverConfig {
        ObserverConfig {
            database_path: root.join("state/statememory.db"),
            projects_root: root.join("Projects"),
            generated_root: root.join("Generated"),
            project_metadata_path: root.join("projects.json"),
            provenance: ProvenanceConfig {
                nvm_enabled: false,
                uv_enabled: false,
                rustup_enabled: false,
                project_environments_enabled: false,
                project_descriptors: false,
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
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("#!/bin/sh\necho {output}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn preview_scan_does_not_create_database_or_snapshot() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(config.projects_root.join("demo")).unwrap();
        let bin = root.path().join("bin");
        write_executable(&bin.join("demo-runtime"), "Demo-1.2.3");
        let search_path = bin.to_string_lossy();
        let specs = [RuntimeSpec {
            name: "demo",
            executables: &["demo-runtime"],
            version_args: &["--version"],
        }];

        let result = preview_scan_with_specs(&config, Some(&search_path), &specs);

        assert!(result.dry_run);
        assert_eq!(result.projects, 1);
        assert_eq!(result.runtimes, 1);
        assert_eq!(result.changes, 0);
        assert!(!config.database_path.exists());
        assert!(!config.export_root().join("current-v1.json").exists());
    }

    #[test]
    fn full_scan_records_project_and_runtime_and_publishes_snapshot() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(config.projects_root.join("demo")).unwrap();
        let bin = root.path().join("bin");
        write_executable(&bin.join("demo-runtime"), "Demo-1.2.3");
        let search_path = bin.to_string_lossy();
        let specs = [RuntimeSpec {
            name: "demo",
            executables: &["demo-runtime"],
            version_args: &["--version"],
        }];

        let result = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:00:00Z",
            Some(&search_path),
            &specs,
        )
        .unwrap();

        assert_eq!(result.projects, 1);
        assert_eq!(result.runtimes, 1);
        assert_eq!(result.changes, 2);
        assert!(config.export_root().join("current-v1.json").exists());
        assert!(current_revision(&config.database_path).unwrap() >= 2);
    }

    #[test]
    fn f06_failed_probe_preserves_last_good_and_degrades_coverage() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(&config.projects_root).unwrap();
        let bin = root.path().join("bin");
        let executable = bin.join("node");
        write_executable(&executable, "v22.0.0");
        let specs = [RuntimeSpec {
            name: "node",
            executables: &["node"],
            version_args: &["--version"],
        }];
        run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:00:00Z",
            bin.to_str(),
            &specs,
        )
        .unwrap();
        fs::write(&executable, "#!/bin/sh\nexit 1\n").unwrap();
        let result = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:10:00Z",
            bin.to_str(),
            &specs,
        )
        .unwrap();
        assert!(!result.coverage["path"].complete);
        assert_eq!(
            result.coverage["path"].status.as_deref(),
            Some("probe-failed")
        );
        let states = list_observed_states(&config.database_path, "runtime").unwrap();
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].1["version"], "v22.0.0");
        assert_eq!(states[0].1["probe_status"], "probe-failed");
        let records = crate::storage::list_observed_state_records(&config.database_path).unwrap();
        let runtime = records
            .iter()
            .find(|record| record.state_type == "runtime")
            .unwrap();
        assert_eq!(runtime.observed_at, "2026-08-19T19:00:00Z");
    }

    #[test]
    fn f06_uncertain_path_absence_preserves_freshness_then_missing_removes() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(&config.projects_root).unwrap();
        let bin = root.path().join("bin");
        let executable = bin.join("node");
        write_executable(&executable, "v22.0.0");
        let specs = [RuntimeSpec {
            name: "node",
            executables: &["node"],
            version_args: &["--version"],
        }];
        run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:00:00Z",
            bin.to_str(),
            &specs,
        )
        .unwrap();
        fs::remove_file(&executable).unwrap();
        std::os::unix::fs::symlink(&executable, &executable).unwrap();
        let uncertain = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:10:00Z",
            bin.to_str(),
            &specs,
        )
        .unwrap();
        assert!(!uncertain.coverage["path"].complete);
        let records = crate::storage::list_observed_state_records(&config.database_path).unwrap();
        let runtime = records
            .iter()
            .find(|record| record.state_type == "runtime")
            .unwrap();
        assert_eq!(runtime.observed_at, "2026-08-19T19:00:00Z");
        assert_eq!(runtime.state["active_on_path"], true);
        fs::remove_file(&executable).unwrap();
        let absent = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:20:00Z",
            bin.to_str(),
            &specs,
        )
        .unwrap();
        assert!(absent.coverage["path"].complete);
        assert!(list_observed_states(&config.database_path, "runtime")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn f06_review_inactive_retained_runtime_views_screen_legacy_output() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(&config.projects_root).unwrap();
        let bin = root.path().join("bin");
        write_executable(&bin.join("node"), "v22.0.0");
        let specs = [RuntimeSpec {
            name: "node",
            executables: &["node"],
            version_args: &["--version"],
        }];
        run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:00:00Z",
            bin.to_str(),
            &specs,
        )
        .unwrap();
        let (subject, mut state) = list_observed_states(&config.database_path, "runtime")
            .unwrap()
            .remove(0);
        state["version"] = Value::String("LEGACY_RUNTIME_PRIVATE_CANARY".to_owned());
        put_observed_state(
            &config.database_path,
            "runtime",
            &subject,
            "2026-08-19T19:00:00Z",
            &state,
        )
        .unwrap();
        run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:10:00Z",
            Some(""),
            &specs,
        )
        .unwrap();
        let detail =
            fs::read_to_string(config.generated_root.join("Systems/Runtimes/node.md")).unwrap();
        assert!(!detail.contains("LEGACY_RUNTIME_PRIVATE_CANARY"));
        assert_eq!(
            get_observed_state(&config.database_path, "runtime", &subject)
                .unwrap()
                .unwrap()["version"],
            "LEGACY_RUNTIME_PRIVATE_CANARY"
        );
    }

    #[test]
    fn path_deactivation_is_not_runtime_removal_when_executable_still_exists() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(&config.projects_root).unwrap();
        let bin = root.path().join("bin");
        write_executable(&bin.join("demo-runtime"), "Demo-1.2.3");
        let search_path = bin.to_string_lossy();
        let specs = [RuntimeSpec {
            name: "demo",
            executables: &["demo-runtime"],
            version_args: &["--version"],
        }];

        run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:00:00Z",
            Some(&search_path),
            &specs,
        )
        .unwrap();
        let revision = current_revision(&config.database_path).unwrap();

        let second = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-08-19T19:10:00Z",
            Some(""),
            &specs,
        )
        .unwrap();

        assert_eq!(second.changes, 0);
        assert_eq!(current_revision(&config.database_path).unwrap(), revision);
        let runtimes = list_observed_states(&config.database_path, "runtime").unwrap();
        assert_eq!(runtimes.len(), 1);
        assert_eq!(runtimes[0].1["active_on_path"], false);
    }

    #[test]
    fn periodic_scan_renders_project_views_and_preserves_them_when_projects_are_unavailable() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        let project = config.projects_root.join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Cargo.toml"), "[package]\nname='demo'\n").unwrap();
        fs::write(
            &config.project_metadata_path,
            serde_json::json!({
                "schema_version": 1,
                "projects": {
                    "demo": {
                        "category": "Development / Tools",
                        "status": "active"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let first = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-09-20T20:20:00Z",
            None,
            &[],
        )
        .unwrap();

        assert_eq!(first.generated_files, 11);
        let workstation = config.generated_root.join("Systems/Kubuntu Workstation.md");
        let dashboard = config.generated_root.join("Projects/Dashboard.md");
        let category = config
            .generated_root
            .join("Projects/Categories/Development - Tools.md");
        let detail = config.generated_root.join("Projects/Details/demo.md");
        let start_here = config.generated_root.join("Start Here.md");
        let canvas = config.generated_root.join("Computer Map.canvas");
        assert!(workstation.exists());
        assert!(dashboard.exists());
        assert!(category.exists());
        assert!(detail.exists());
        assert!(start_here.exists());
        assert!(canvas.exists());
        let previous_detail = fs::read_to_string(&detail).unwrap();

        fs::rename(&config.projects_root, root.path().join("Projects.offline")).unwrap();

        let degraded = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-09-20T20:30:00Z",
            None,
            &[],
        )
        .unwrap();

        assert_eq!(degraded.generated_files, 9);
        assert_eq!(
            degraded.coverage["projects"].status.as_deref(),
            Some("root-unavailable")
        );
        assert_eq!(fs::read_to_string(&detail).unwrap(), previous_detail);
        assert!(dashboard.exists());
        assert!(category.exists());
    }

    #[test]
    fn periodic_scan_renders_base_project_views_without_metadata() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        let project = config.projects_root.join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Cargo.toml"), "[package]\nname='demo'\n").unwrap();

        let result = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-09-20T20:20:00Z",
            None,
            &[],
        )
        .unwrap();

        assert_eq!(result.generated_files, 10);
        let dashboard = config.generated_root.join("Projects/Dashboard.md");
        let detail = config.generated_root.join("Projects/Details/demo.md");
        let workstation = config.generated_root.join("Systems/Kubuntu Workstation.md");
        assert!(dashboard.exists());
        assert!(detail.exists());
        assert!(workstation.exists());

        let dashboard_text = fs::read_to_string(dashboard).unwrap();
        let detail_text = fs::read_to_string(detail).unwrap();
        assert!(dashboard_text.contains("| Project | Type | Git | Branch | Commit | Worktree |"));
        assert!(detail_text.contains("> [!summary] Current state"));
        assert!(!detail_text.contains("> Category:"));
    }

    #[test]
    fn periodic_scan_renders_runtime_views_and_does_not_prune_stale_details() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(&config.projects_root).unwrap();
        let bin = root.path().join("bin");
        write_executable(&bin.join("demo-runtime"), "Demo-1.2.3");
        let search_path = bin.to_string_lossy();
        let specs = [RuntimeSpec {
            name: "demo",
            executables: &["demo-runtime"],
            version_args: &["--version"],
        }];

        let stale_detail = config
            .generated_root
            .join("Systems/Runtimes/stale-runtime.md");
        fs::create_dir_all(stale_detail.parent().unwrap()).unwrap();
        fs::write(
            &stale_detail,
            "preserve until provenance cleanup is authoritative",
        )
        .unwrap();

        let result = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-09-20T20:20:00Z",
            Some(&search_path),
            &specs,
        )
        .unwrap();

        assert_eq!(result.runtimes, 1);
        assert_eq!(result.generated_files, 10);
        let workstation = config.generated_root.join("Systems/Kubuntu Workstation.md");
        let detail = config.generated_root.join("Systems/Runtimes/demo.md");
        assert!(workstation.exists());
        assert!(detail.exists());
        assert!(stale_detail.exists());

        let workstation_text = fs::read_to_string(workstation).unwrap();
        assert!(workstation_text.contains("Demo-1.2.3"));
        assert!(workstation_text.contains("Generated/Systems/Runtimes/demo"));
    }

    #[test]
    fn degraded_project_runtime_coverage_preserves_existing_runtime_detail() {
        let root = tempdir().unwrap();
        let mut config = config(root.path());
        config.provenance.project_environments_enabled = true;

        let stale_detail = config
            .generated_root
            .join("Systems/Runtimes/project-python.md");
        fs::create_dir_all(stale_detail.parent().unwrap()).unwrap();
        fs::write(&stale_detail, "prior runtime detail").unwrap();

        let result = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-09-20T20:20:00Z",
            None,
            &[],
        )
        .unwrap();

        assert_eq!(
            result.coverage["project-python-environments"]
                .status
                .as_deref(),
            Some("root-unavailable")
        );
        assert!(stale_detail.exists());
        assert_eq!(
            fs::read_to_string(stale_detail).unwrap(),
            "prior runtime detail"
        );
    }

    #[test]
    fn runtime_view_cleanup_requires_all_runtime_sources_to_be_authoritative() {
        let healthy = CollectorResult {
            collector_id: "nvm".to_owned(),
            complete: true,
            states: Vec::new(),
            status: None,
        };
        let incomplete = CollectorResult {
            collector_id: "uv".to_owned(),
            complete: false,
            states: Vec::new(),
            status: Some("root-unavailable".to_owned()),
        };
        let disabled = CollectorResult::disabled("rustup");

        assert!(runtime_view_cleanup_is_authoritative(
            std::slice::from_ref(&healthy),
            true
        ));
        assert!(!runtime_view_cleanup_is_authoritative(
            std::slice::from_ref(&healthy),
            false
        ));
        assert!(!runtime_view_cleanup_is_authoritative(
            &[healthy.clone(), incomplete],
            true
        ));
        assert!(!runtime_view_cleanup_is_authoritative(
            &[healthy, disabled],
            true
        ));
    }

    #[test]
    fn invalid_project_metadata_fails_before_scan_persistence() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(&config.projects_root).unwrap();
        fs::write(
            &config.project_metadata_path,
            r#"{"schema_version":1,"projects":{"demo":{"category":"Tools","status":"invalid"}}}"#,
        )
        .unwrap();

        let result = run_scan_with_specs(
            &config.database_path,
            &config,
            "2026-09-20T20:20:00Z",
            None,
            &[],
        );

        assert!(matches!(result, Err(ScanError::ProjectMetadata(_))));
        assert!(!config.database_path.exists());
        assert!(!config.generated_root.exists());
    }
}
