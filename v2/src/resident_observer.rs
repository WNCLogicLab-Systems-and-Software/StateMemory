use crate::authorization::{
    AuthorizationError, CollectionAuthorizer, CollectorId, SharedPolicyState,
};
use crate::config::ObserverConfig;
use crate::linux_inotify::{LinuxInotify, DEFAULT_WATCH_MASK};
use crate::live_server::{publish_event_ids_with_profiles, LiveEventServer, LiveServerError};
use crate::targeted_observation::{
    run_targeted_observation_deferred_snapshot, TargetedObservationError,
};
use chrono::{DateTime, SecondsFormat, Utc};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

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

#[derive(Debug, Clone)]
pub struct DebouncedCollectorQueue {
    delay: Duration,
    deadlines: HashMap<String, Duration>,
}

impl DebouncedCollectorQueue {
    pub fn new(delay_ms: u64) -> Self {
        Self {
            delay: Duration::from_millis(delay_ms),
            deadlines: HashMap::new(),
        }
    }

    pub fn note_at(&mut self, key: impl Into<String>, now: Duration) {
        self.deadlines.insert(key.into(), now + self.delay);
    }

    pub fn ready_at(&mut self, now: Duration) -> Vec<String> {
        let mut ready = self
            .deadlines
            .iter()
            .filter_map(|(key, deadline)| (*deadline <= now).then_some(key.clone()))
            .collect::<Vec<_>>();
        ready.sort();
        for key in &ready {
            self.deadlines.remove(key);
        }
        ready
    }

    pub fn retain_authorized(&mut self, authorizer: Option<&CollectionAuthorizer>) {
        match authorizer {
            None => self.deadlines.clear(),
            Some(auth) => self.deadlines.retain(|key, _| {
                CollectorId::from_live_key(key)
                    .map(|id| auth.is_authorized(id))
                    .unwrap_or(false)
            }),
        }
    }
}

pub fn classify_changed_path(path: &Path, config: &ObserverConfig) -> BTreeSet<String> {
    if !config.is_profile_enabled(crate::profile::Profile::Developer) {
        return BTreeSet::new();
    }

    let changed = normalized(path);

    if within(&changed, &normalized(&config.generated_root))
        || within(&changed, &normalized(&config.export_root()))
    {
        return BTreeSet::new();
    }

    let nvm_root = normalized(&config.nvm_root());
    if config.provenance.nvm_enabled && within(&changed, &nvm_root) {
        return singleton("nvm");
    }

    let uv_root = normalized(&config.uv_root());
    if config.provenance.uv_enabled && within(&changed, &uv_root) {
        return singleton("uv");
    }

    let rustup_root = normalized(&config.rustup_root());
    if config.provenance.rustup_enabled && within(&changed, &rustup_root) {
        return singleton("rustup");
    }

    let projects = normalized(&config.projects_root);
    if changed == projects {
        return singleton("projects");
    }
    if !within(&changed, &projects) {
        return BTreeSet::new();
    }

    let Ok(relative) = changed.strip_prefix(&projects) else {
        return BTreeSet::new();
    };
    let parts = relative.components().collect::<Vec<_>>();
    if parts.len() == 1 {
        return singleton("projects");
    }

    let inner = parts[1..]
        .iter()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");

    if inner == ".git" || inner.starts_with(".git/") {
        return singleton("projects");
    }

    if config.provenance.project_environments_enabled
        && matches!(inner.as_str(), ".venv/pyvenv.cfg" | "venv/pyvenv.cfg")
    {
        return singleton("project-python-environments");
    }

    if config.provenance.project_descriptors && DESCRIPTOR_PATHS.contains(&inner.as_str()) {
        return singleton("project-descriptors");
    }

    BTreeSet::new()
}

pub fn approved_watch_paths(config: &ObserverConfig) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if !config.is_profile_enabled(crate::profile::Profile::Developer) {
        return paths;
    }

    let projects = &config.projects_root;

    if projects.is_dir() {
        paths.push(projects.clone());

        let mut project_dirs = fs::read_dir(projects)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect::<Vec<_>>();
        project_dirs.sort_by_key(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        });

        for project in project_dirs {
            paths.push(project.clone());
            let mut relatives = vec![
                PathBuf::from(".git"),
                PathBuf::from(".git/refs/heads"),
                PathBuf::from(".git/refs/remotes"),
            ];
            if config.provenance.project_environments_enabled {
                relatives.extend(
                    config
                        .provenance
                        .project_environment_names
                        .iter()
                        .map(PathBuf::from),
                );
            }

            for relative in relatives {
                let candidate = project.join(relative);
                if candidate.is_dir() {
                    paths.push(candidate);
                }
            }
        }
    }

    if config.provenance.nvm_enabled {
        let root = config.nvm_root();
        for candidate in [root.clone(), root.join("versions/node")] {
            if candidate.is_dir() {
                paths.push(candidate);
            }
        }
    }

    if config.provenance.uv_enabled {
        let root = config.uv_root();
        if root.is_dir() {
            paths.push(root);
        }
    }

    if config.provenance.rustup_enabled {
        let root = config.rustup_root();
        for candidate in [root.clone(), root.join("toolchains")] {
            if candidate.is_dir() {
                paths.push(candidate);
            }
        }
    }

    let mut unique = BTreeMap::new();
    for path in paths {
        unique.insert(normalized(&path).to_string_lossy().into_owned(), path);
    }
    unique.into_values().collect()
}

#[derive(Debug)]
pub enum ResidentObserverError {
    Io(std::io::Error),
    Targeted(TargetedObservationError),
    Live(LiveServerError),
    Unauthorized(String),
}

impl fmt::Display for ResidentObserverError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Targeted(error) => write!(formatter, "{error}"),
            Self::Live(error) => write!(formatter, "{error}"),
            Self::Unauthorized(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ResidentObserverError {}

impl From<AuthorizationError> for ResidentObserverError {
    fn from(value: AuthorizationError) -> Self {
        Self::Unauthorized(value.to_string())
    }
}

impl From<std::io::Error> for ResidentObserverError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<TargetedObservationError> for ResidentObserverError {
    fn from(value: TargetedObservationError) -> Self {
        Self::Targeted(value)
    }
}

impl From<LiveServerError> for ResidentObserverError {
    fn from(value: LiveServerError) -> Self {
        Self::Live(value)
    }
}

pub struct ResidentObserver {
    config: ObserverConfig,
    policy: Option<Arc<SharedPolicyState>>,
    queue: DebouncedCollectorQueue,
    watcher: Option<LinuxInotify>,
}

impl ResidentObserver {
    pub fn new(config: ObserverConfig, delay_ms: u64) -> Self {
        Self {
            config,
            policy: None,
            queue: DebouncedCollectorQueue::new(delay_ms),
            watcher: None,
        }
    }

    pub fn new_with_policy(policy: Arc<SharedPolicyState>, delay_ms: u64) -> Self {
        let config = policy.current_config();
        Self {
            config,
            policy: Some(policy),
            queue: DebouncedCollectorQueue::new(delay_ms),
            watcher: None,
        }
    }

    pub fn run(
        &mut self,
        stop: &AtomicBool,
        event_server: Option<&LiveEventServer>,
    ) -> Result<(), ResidentObserverError> {
        self.run_with_pause(stop, None, event_server)
    }

    pub fn run_with_pause(
        &mut self,
        stop: &AtomicBool,
        paused: Option<&AtomicBool>,
        event_server: Option<&LiveEventServer>,
    ) -> Result<(), ResidentObserverError> {
        // The constructor's cached configuration is not startup authority: another
        // resident component may have recognized a policy change before run begins.
        // Apply the current shared admission and invalidate projections even when
        // stop was already requested, before installing any collector watches.
        let mut projected_revision = None;
        if self.policy.is_some() {
            self.apply_policy_transition(&mut projected_revision)?;
        } else {
            let _ = CollectionAuthorizer::from_config(&self.config, false)?;
            self.rebuild_watches()?;
        }
        let started = Instant::now();

        while !stop.load(Ordering::Acquire) {
            self.apply_policy_transition(&mut projected_revision)?;

            if let Some(p) = paused {
                if p.load(Ordering::Acquire) {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    continue;
                }
            }
            let events = match self.watcher.as_mut() {
                Some(watcher) => watcher.read(100)?,
                None => Vec::new(),
            };
            let now = started.elapsed();

            for event in events {
                for key in classify_changed_path(&event.path, &self.config) {
                    self.queue.note_at(key, now);
                }
            }

            for key in self.queue.ready_at(now) {
                let (cfg, authorizer, admission_generation) = if let Some(ref policy) = self.policy
                {
                    let Ok((cfg, auth, generation)) = policy.authorized_snapshot() else {
                        continue;
                    };
                    (cfg, auth, Some(generation))
                } else {
                    (
                        self.config.clone(),
                        CollectionAuthorizer::from_config(&self.config, false)?,
                        None,
                    )
                };
                self.config = cfg.clone();

                let observed_at = utc_now();
                let event_ids = match run_targeted_observation_deferred_snapshot(
                    &cfg.database_path,
                    &key,
                    &cfg,
                    &observed_at,
                    &authorizer,
                ) {
                    Ok(ids) => ids,
                    Err(TargetedObservationError::Unauthorized(_)) => continue,
                    Err(err) => return Err(err.into()),
                };

                let policy_still_current = if let (Some(ref policy), Some(expected_generation)) =
                    (&self.policy, admission_generation)
                {
                    policy
                        .authorized_snapshot()
                        .is_ok_and(|(_, _, generation)| generation == expected_generation)
                } else {
                    authorizer.verify_current().is_ok()
                } && authorizer.verify_current().is_ok();

                if policy_still_current {
                    crate::snapshot::publish_current_snapshot_with_profiles(
                        &cfg.database_path,
                        &cfg.export_root().join("current-v1.json"),
                        &observed_at,
                        Some(&cfg.profiles),
                    )
                    .map_err(TargetedObservationError::from)?;
                    if authorizer.verify_current().is_err() {
                        crate::reconcile::verify_operation_policy(
                            &cfg,
                            &authorizer,
                            &observed_at,
                            true,
                        )
                        .map_err(|e| ResidentObserverError::Unauthorized(e.to_string()))?;
                        continue;
                    }
                    if let Some(server) = event_server {
                        if let Some(generation) = admission_generation {
                            server.publish_authorized_event_ids(
                                &cfg.database_path,
                                &event_ids,
                                generation,
                            )?;
                        } else {
                            publish_event_ids_with_profiles(
                                &cfg.database_path,
                                &event_ids,
                                server,
                                Some(&cfg.profiles),
                            )?;
                        }
                    }
                }

                if key == "projects" {
                    self.rebuild_watches()?;
                }
            }
        }

        self.close();
        Ok(())
    }

    pub fn close(&mut self) {
        if let Some(mut watcher) = self.watcher.take() {
            watcher.close();
        }
    }

    fn apply_policy_transition(
        &mut self,
        projected_revision: &mut Option<(u64, bool)>,
    ) -> Result<(), ResidentObserverError> {
        let Some(policy) = self.policy.clone() else {
            return Ok(());
        };
        // Admission reloads and binds configuration and authorizer together. A
        // failed admission can only supply an empty visibility configuration.
        let (mut next, auth) = match policy.authorized_snapshot() {
            Ok((config, authorizer, _)) => (config, Some(authorizer)),
            Err(_) => (policy.current_config(), None),
        };
        // Reload can be consumed by another component first. Track the revision
        // actually projected rather than using reload's boolean as a broadcast.
        let projection_identity = (next.policy_revision, auth.is_some());
        if *projected_revision == Some(projection_identity) {
            return Ok(());
        }
        if auth.is_none() {
            // Invalid configuration or expanded scope without consent: retain
            // history while invalidating all ordinary projections and watches.
            next.profiles.clear();
            next.profile_selection = crate::config::ProfileSelection::Explicit(Vec::new());
            next.config_path = None;
        }
        let report =
            crate::reconcile::refresh_visibility_projections(&next, &utc_now()).map_err(|_| {
                ResidentObserverError::Unauthorized("policy_projection_refresh_failed".to_owned())
            })?;
        if !report.privacy_conflicts.is_empty() {
            eprintln!("statememoryd: privacy_conflict_preserved; inspect managed files locally");
        }
        *projected_revision = Some(projection_identity);
        self.config = next;
        self.rebuild_watches()?;
        self.queue.retain_authorized(auth.as_ref());
        Ok(())
    }

    fn rebuild_watches(&mut self) -> Result<(), ResidentObserverError> {
        self.close();
        let mut watcher = LinuxInotify::new()?;
        for path in approved_watch_paths(&self.config) {
            let _ = watcher.add_watch(&path, DEFAULT_WATCH_MASK);
        }
        self.watcher = Some(watcher);
        Ok(())
    }
}

impl Drop for ResidentObserver {
    fn drop(&mut self) {
        self.close();
    }
}

fn utc_now() -> String {
    let now: DateTime<Utc> = SystemTime::now().into();
    now.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn singleton(value: &str) -> BTreeSet<String> {
    BTreeSet::from([value.to_owned()])
}

fn normalized(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }
    if path.is_absolute() {
        return path.to_path_buf();
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("/"))
        .join(path)
}

fn within(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ObserverConfig, ProvenanceConfig};
    use std::fs;
    use tempfile::tempdir;

    fn make_config(root: &Path) -> ObserverConfig {
        ObserverConfig {
            database_path: root.join("state/statememory.db"),
            projects_root: root.join("Projects"),
            generated_root: root.join("Knowledge/LogicLab/Generated"),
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

    #[test]
    fn debounce_collapses_many_events_for_one_collector() {
        let mut queue = DebouncedCollectorQueue::new(250);
        for index in 0..20 {
            queue.note_at("projects", Duration::from_millis(index));
        }

        assert!(queue.ready_at(Duration::from_millis(200)).is_empty());
        assert_eq!(
            queue.ready_at(Duration::from_millis(300)),
            vec!["projects".to_owned()]
        );
        assert!(queue.ready_at(Duration::from_secs(1)).is_empty());
    }

    #[test]
    fn classifier_ignores_generated_and_export_writes() {
        let root = tempdir().unwrap();
        let config = make_config(root.path());

        assert!(classify_changed_path(
            &config.generated_root.join("Systems/BEAR Runtime.md"),
            &config
        )
        .is_empty());
        assert!(
            classify_changed_path(&config.export_root().join("current-v1.json"), &config)
                .is_empty()
        );
    }

    #[test]
    fn classifier_routes_only_approved_project_and_manager_paths() {
        let root = tempdir().unwrap();
        let config = make_config(root.path());
        let project = config.projects_root.join("example-project");

        assert_eq!(
            classify_changed_path(&project.join(".git/HEAD"), &config),
            singleton("projects")
        );
        assert_eq!(
            classify_changed_path(&project.join("Cargo.toml"), &config),
            singleton("project-descriptors")
        );
        assert_eq!(
            classify_changed_path(&project.join(".venv/pyvenv.cfg"), &config),
            singleton("project-python-environments")
        );
        assert_eq!(
            classify_changed_path(&config.nvm_root().join("versions/node"), &config),
            singleton("nvm")
        );
        assert!(classify_changed_path(&project.join("src/main.rs"), &config).is_empty());
    }

    #[test]
    fn approved_watches_are_bounded_and_skip_source_tree() {
        let root = tempdir().unwrap();
        let config = make_config(root.path());
        let project = config.projects_root.join("example-project");

        fs::create_dir_all(project.join(".git/refs/heads")).unwrap();
        fs::create_dir_all(project.join("src")).unwrap();
        fs::create_dir_all(project.join(".venv")).unwrap();
        fs::create_dir_all(config.nvm_root()).unwrap();

        let watched = approved_watch_paths(&config)
            .into_iter()
            .collect::<BTreeSet<_>>();

        assert!(watched.contains(&config.projects_root));
        assert!(watched.contains(&project));
        assert!(watched.contains(&project.join(".git")));
        assert!(watched.contains(&project.join(".git/refs/heads")));
        assert!(watched.contains(&project.join(".venv")));
        assert!(!watched.contains(&project.join("src")));
        assert!(!watched.contains(&config.generated_root));
        assert!(!watched.contains(&config.export_root()));
    }
}
