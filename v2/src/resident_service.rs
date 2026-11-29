use crate::authorization::{AuthorizationError, CollectorId, SharedPolicyState};
use crate::bear_ingest::{BearIngestError, BearProvenanceServer};
use crate::bear_views::{latest_bear_event_id, render_bear_views_safely};
use crate::config::ObserverConfig;
use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
use crate::ipc::{current_uid, secure_runtime_directory, IpcSecurityError};
use crate::live_server::{LiveEventServer, LiveServerError};
use crate::resident_observer::{ResidentObserver, ResidentObserverError};
use crate::snapshot::SnapshotError;
use crate::storage::{
    initialize_database, list_collector_coverage, put_collector_coverage, StorageError,
};
use crate::targeted_observation::{
    run_targeted_observation_deferred_snapshot, TargetedObservationError,
};
use chrono::{DateTime, SecondsFormat, Utc};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime};

#[derive(Debug)]
pub enum ResidentServiceError {
    Storage(StorageError),
    Snapshot(SnapshotError),
    Ipc(IpcSecurityError),
    Live(LiveServerError),
    Bear(BearIngestError),
    Observer(ResidentObserverError),
    Lock(crate::database_lock::DatabaseLockError),
    Control(crate::control_server::ControlServerError),
    Unauthorized(String),
}

impl fmt::Display for ResidentServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
            Self::Ipc(error) => write!(formatter, "{error}"),
            Self::Live(error) => write!(formatter, "{error}"),
            Self::Bear(error) => write!(formatter, "{error}"),
            Self::Observer(error) => write!(formatter, "{error}"),
            Self::Lock(error) => write!(formatter, "{error}"),
            Self::Control(error) => write!(formatter, "{error}"),
            Self::Unauthorized(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ResidentServiceError {}

impl From<AuthorizationError> for ResidentServiceError {
    fn from(value: AuthorizationError) -> Self {
        Self::Unauthorized(value.to_string())
    }
}

impl From<StorageError> for ResidentServiceError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<SnapshotError> for ResidentServiceError {
    fn from(value: SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

impl From<IpcSecurityError> for ResidentServiceError {
    fn from(value: IpcSecurityError) -> Self {
        Self::Ipc(value)
    }
}

impl From<LiveServerError> for ResidentServiceError {
    fn from(value: LiveServerError) -> Self {
        Self::Live(value)
    }
}

impl From<BearIngestError> for ResidentServiceError {
    fn from(value: BearIngestError) -> Self {
        Self::Bear(value)
    }
}

impl From<ResidentObserverError> for ResidentServiceError {
    fn from(value: ResidentObserverError) -> Self {
        Self::Observer(value)
    }
}

impl From<crate::database_lock::DatabaseLockError> for ResidentServiceError {
    fn from(value: crate::database_lock::DatabaseLockError) -> Self {
        Self::Lock(value)
    }
}

impl From<crate::control_server::ControlServerError> for ResidentServiceError {
    fn from(value: crate::control_server::ControlServerError) -> Self {
        Self::Control(value)
    }
}

pub fn run_resident_service(
    config: ObserverConfig,
    stop: &AtomicBool,
    runtime_dir: Option<&Path>,
) -> Result<(), ResidentServiceError> {
    run_resident_service_with_pause(config, stop, None, runtime_dir)
}

pub fn run_resident_service_with_pause(
    config: ObserverConfig,
    stop: &AtomicBool,
    paused: Option<&AtomicBool>,
    runtime_dir: Option<&Path>,
) -> Result<(), ResidentServiceError> {
    let policy = Arc::new(SharedPolicyState::new(config, false, None, None, None)?);
    run_resident_service_with_policy(policy, stop, paused, runtime_dir)
}

pub fn run_resident_service_with_policy(
    policy: Arc<SharedPolicyState>,
    stop: &AtomicBool,
    paused: Option<&AtomicBool>,
    runtime_dir: Option<&Path>,
) -> Result<(), ResidentServiceError> {
    policy.reload_if_changed();
    let config = policy.current_config();
    let authorizer = match policy.authorizer() {
        Ok(auth) => auth,
        Err(error) => {
            let mut denied = config.clone();
            denied.profiles.clear();
            denied.profile_selection = crate::config::ProfileSelection::Explicit(Vec::new());
            crate::reconcile::refresh_visibility_projections(&denied, &utc_now()).map_err(
                |_| {
                    ResidentServiceError::Unauthorized(
                        "policy_projection_refresh_failed".to_owned(),
                    )
                },
            )?;
            return Err(error.into());
        }
    };

    let _resident_lock = crate::database_lock::acquire_resident_lock(&config.database_path)?;
    initialize_database(&config.database_path)?;

    let resolved_runtime_dir = match runtime_dir {
        Some(path) => path.to_path_buf(),
        None => match secure_runtime_directory(None) {
            Ok(path) => path,
            Err(error) if error.code == "xdg_runtime_dir_unavailable" => {
                PathBuf::from(format!("/run/user/{}/logiclab/statememory", current_uid()))
            }
            Err(error) => return Err(error.into()),
        },
    };
    let live_socket_path = resolved_runtime_dir.join("live.sock");
    let bear_socket_path = resolved_runtime_dir.join("bear-provenance.sock");
    let control_socket_path = resolved_runtime_dir.join("control.sock");

    let startup_observed_at = utc_now();
    for collector_key in startup_collectors(&config) {
        policy.reload_if_changed();
        if authorizer.verify_current().is_err()
            || policy.policy_revision() != authorizer.policy_revision()
        {
            break;
        }
        match run_targeted_observation_deferred_snapshot(
            &config.database_path,
            collector_key,
            &config,
            &startup_observed_at,
            &authorizer,
        ) {
            Ok(_) => {}
            Err(TargetedObservationError::Unauthorized(_)) => {}
            Err(_) => {
                mark_startup_reconciliation_failed(&config.database_path, collector_key)?;
            }
        }
    }

    // Re-admit policy after startup collection, before any snapshot or IPC admission.
    policy.reload_if_changed();
    let mut config = policy.current_config();
    let current_authorizer = policy.authorizer();
    if current_authorizer.is_err() {
        config.profiles.clear();
        config.profile_selection = crate::config::ProfileSelection::Explicit(Vec::new());
    }
    // Invalidate prior exports before admitting resident IPC consumers.
    let refresh = crate::reconcile::refresh_visibility_projections(&config, &startup_observed_at)
        .map_err(|_| {
        ResidentServiceError::Unauthorized("policy_projection_refresh_failed".to_owned())
    })?;
    if !refresh.privacy_conflicts.is_empty() {
        eprintln!("statememoryd: privacy_conflict_preserved; inspect managed files locally");
    }
    let authorizer = current_authorizer?;
    crate::reconcile::verify_operation_policy(&config, &authorizer, &startup_observed_at, true)
        .map_err(|e| ResidentServiceError::Unauthorized(e.to_string()))?;
    if authorizer
        .authorize(CollectorId::BearProvenanceIngest)
        .is_ok()
    {
        render_bear_views_safely(&config.generated_root, &config.database_path, &utc_now());
    }
    crate::reconcile::verify_operation_policy(&config, &authorizer, &startup_observed_at, true)
        .map_err(|e| ResidentServiceError::Unauthorized(e.to_string()))?;

    let mut live_server = LiveEventServer::with_policy(live_socket_path, Arc::clone(&policy));
    let mut bear_server = BearProvenanceServer::with_policy(
        config.database_path.clone(),
        bear_socket_path,
        Arc::clone(&policy),
    );
    let paused_state = std::sync::Arc::new(AtomicBool::new(
        paused.map(|p| p.load(Ordering::Acquire)).unwrap_or(false),
    ));
    let mut control_server = crate::control_server::ControlServer::new(
        control_socket_path,
        std::sync::Arc::clone(&paused_state),
    );
    let mut observer = ResidentObserver::new_with_policy(Arc::clone(&policy), 250);

    live_server.start()?;
    if let Err(error) = bear_server.start() {
        live_server.close();
        return Err(error.into());
    }
    if let Err(error) = control_server.start() {
        bear_server.close();
        live_server.close();
        return Err(error.into());
    }

    let render_stop = AtomicBool::new(false);
    let paused_clone = Arc::clone(&paused_state);
    let render_policy = Arc::clone(&policy);
    let result = thread::scope(|scope| {
        let render_thread = scope.spawn(|| {
            render_bear_changes(&render_policy, stop, &render_stop, &paused_clone);
        });
        let observer_result =
            observer.run_with_pause(stop, Some(&paused_state), Some(&live_server));
        render_stop.store(true, Ordering::Release);
        let _ = render_thread.join();
        observer_result
    });

    control_server.close();
    bear_server.close();
    live_server.close();
    observer.close();
    result.map_err(ResidentServiceError::from)
}

fn render_bear_changes(
    policy: &SharedPolicyState,
    stop: &AtomicBool,
    render_stop: &AtomicBool,
    paused: &AtomicBool,
) {
    let initial_cfg = policy.current_config();
    let mut rendered_event_id = latest_bear_event_id(&initial_cfg.database_path).unwrap_or(0);

    while !stop.load(Ordering::Acquire) && !render_stop.load(Ordering::Acquire) {
        thread::sleep(Duration::from_secs(1));
        if stop.load(Ordering::Acquire) || render_stop.load(Ordering::Acquire) {
            break;
        }

        if paused.load(Ordering::Acquire) {
            continue;
        }

        policy.reload_if_changed();
        let Ok(auth) = policy.authorizer() else {
            continue;
        };
        if auth.authorize(CollectorId::BearProvenanceIngest).is_err() {
            continue;
        }
        let config = policy.current_config();

        let Ok(current_event_id) = latest_bear_event_id(&config.database_path) else {
            continue;
        };
        if current_event_id == rendered_event_id {
            continue;
        }

        let rendered =
            render_bear_views_safely(&config.generated_root, &config.database_path, &utc_now());
        if crate::reconcile::verify_operation_policy(&config, &auth, &utc_now(), true).is_err() {
            continue;
        }
        if !rendered.is_empty() {
            rendered_event_id = current_event_id;
        }
    }
}

fn startup_collectors(config: &ObserverConfig) -> Vec<&'static str> {
    if !config.is_profile_enabled(crate::profile::Profile::Developer) {
        return Vec::new();
    }
    let mut collectors = vec!["projects"];
    if config.provenance.project_descriptors {
        collectors.push("project-descriptors");
    }
    if config.provenance.project_environments_enabled {
        collectors.push("project-python-environments");
    }
    if config.provenance.nvm_enabled {
        collectors.push("nvm");
    }
    if config.provenance.uv_enabled {
        collectors.push("uv");
    }
    if config.provenance.rustup_enabled {
        collectors.push("rustup");
    }
    collectors
}

fn mark_startup_reconciliation_failed(
    database_path: &Path,
    collector_key: &str,
) -> Result<(), StorageError> {
    let previous = list_collector_coverage(database_path)?
        .into_iter()
        .find(|record| record.collector_id == collector_key);

    let record = CoverageRecord::new(
        collector_key,
        DeliveryMode::LiveWatched,
        CoverageStatus::Degraded,
        previous.and_then(|record| record.last_success_at),
        Some("startup-reconciliation-failed".to_owned()),
    )
    .map_err(|_| StorageError::Invalid("invalid startup coverage record"))?;

    put_collector_coverage(database_path, &record)
}

fn utc_now() -> String {
    let now: DateTime<Utc> = SystemTime::now().into();
    now.to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProvenanceConfig;
    use crate::storage::{initialize_database, list_collector_coverage};
    use std::fs;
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

    #[test]
    fn startup_collector_set_is_bounded_by_enabled_sources() {
        let root = tempdir().unwrap();
        let mut config = config(root.path());
        assert_eq!(startup_collectors(&config), vec!["projects"]);

        config.provenance.nvm_enabled = true;
        config.provenance.project_descriptors = true;
        assert_eq!(
            startup_collectors(&config),
            vec!["projects", "project-descriptors", "nvm"]
        );
    }

    #[test]
    fn failed_startup_reconciliation_preserves_last_success() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        initialize_database(&database).unwrap();
        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "nvm",
                DeliveryMode::LiveWatched,
                CoverageStatus::Healthy,
                Some("2026-08-19T19:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();

        mark_startup_reconciliation_failed(&database, "nvm").unwrap();

        let record = list_collector_coverage(&database)
            .unwrap()
            .into_iter()
            .find(|record| record.collector_id == "nvm")
            .unwrap();
        assert_eq!(record.coverage_status, CoverageStatus::Degraded);
        assert_eq!(
            record.last_success_at.as_deref(),
            Some("2026-08-19T19:00:00Z")
        );
        assert_eq!(
            record.reason_code.as_deref(),
            Some("startup-reconciliation-failed")
        );
    }

    #[test]
    fn explicit_runtime_directory_is_created_by_socket_servers() {
        let root = tempdir().unwrap();
        let config = config(root.path());
        fs::create_dir_all(&config.projects_root).unwrap();

        let runtime = root.path().join("runtime");
        let stop = AtomicBool::new(true);
        run_resident_service(config, &stop, Some(&runtime)).unwrap();

        assert!(runtime.is_dir());
        assert!(!runtime.join("live.sock").exists());
        assert!(!runtime.join("bear-provenance.sock").exists());
        assert!(root.path().join("Generated/Dashboard.md").exists());
        assert!(root
            .path()
            .join("Generated/Systems/BEAR Runtime.md")
            .exists());
    }
}
