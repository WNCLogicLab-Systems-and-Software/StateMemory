use crate::config::{
    enforce_privacy_consent, load_observer_config, ObserverConfig, ProfileSelection,
};
use crate::profile::Profile;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CollectorId {
    CoreHardware,
    CoreOs,
    CoreStorage,
    CoreGraphics,
    CoreDisplays,
    CoreAptHistory,
    V1CompatibilityScan,
    LiveProjects,
    LiveProjectDescriptors,
    LiveProjectPythonEnvs,
    LiveNvm,
    LiveUv,
    LiveRustup,
    DeveloperDescriptorsV2,
    ToolchainContextV2,
    PersonalDesktopContextV2,
    LocalAiV2,
    BearProvenanceIngest,
    GamingV2,
    WorkV2,
}

impl CollectorId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CoreHardware => "core-hardware",
            Self::CoreOs => "core-os",
            Self::CoreStorage => "core-storage",
            Self::CoreGraphics => "core-graphics",
            Self::CoreDisplays => "core-displays",
            Self::CoreAptHistory => "core-apt-history",
            Self::V1CompatibilityScan => "v1-compatibility-scan",
            Self::LiveProjects => "projects",
            Self::LiveProjectDescriptors => "project-descriptors",
            Self::LiveProjectPythonEnvs => "project-python-environments",
            Self::LiveNvm => "nvm",
            Self::LiveUv => "uv",
            Self::LiveRustup => "rustup",
            Self::DeveloperDescriptorsV2 => "developer-v2",
            Self::ToolchainContextV2 => "toolchain-v2",
            Self::PersonalDesktopContextV2 => "context-v2",
            Self::LocalAiV2 => "local-ai-v2",
            Self::BearProvenanceIngest => "bear-provenance-ingest",
            Self::GamingV2 => "gaming-v2",
            Self::WorkV2 => "work-v2",
        }
    }

    pub const fn authorizing_profiles(self) -> &'static [Profile] {
        match self {
            Self::CoreHardware
            | Self::CoreOs
            | Self::CoreStorage
            | Self::CoreGraphics
            | Self::CoreDisplays
            | Self::CoreAptHistory => &[Profile::Core],
            Self::V1CompatibilityScan
            | Self::LiveProjects
            | Self::LiveProjectDescriptors
            | Self::LiveProjectPythonEnvs
            | Self::LiveNvm
            | Self::LiveUv
            | Self::LiveRustup
            | Self::DeveloperDescriptorsV2
            | Self::ToolchainContextV2 => &[Profile::Developer],
            Self::PersonalDesktopContextV2 => &[Profile::PersonalDesktop],
            Self::LocalAiV2 | Self::BearProvenanceIngest => &[Profile::Ai],
            Self::GamingV2 => &[Profile::Gaming],
            Self::WorkV2 => &[Profile::Work],
        }
    }

    pub fn from_live_key(key: &str) -> Option<Self> {
        match key {
            "projects" => Some(Self::LiveProjects),
            "project-descriptors" => Some(Self::LiveProjectDescriptors),
            "project-python-environments" => Some(Self::LiveProjectPythonEnvs),
            "nvm" => Some(Self::LiveNvm),
            "uv" => Some(Self::LiveUv),
            "rustup" => Some(Self::LiveRustup),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorizationError {
    ConsentRequired(String),
    ProfileDisabled {
        collector: &'static str,
        required_profiles: Vec<Profile>,
    },
    PolicyRevisionMismatch {
        expected: u64,
        actual: u64,
    },
    PolicyInvalid(String),
}

impl fmt::Display for AuthorizationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConsentRequired(msg) => formatter.write_str(msg),
            Self::ProfileDisabled {
                collector,
                required_profiles,
            } => {
                let req = required_profiles
                    .iter()
                    .map(|p| p.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(
                    formatter,
                    "collector '{collector}' is unauthorized because required profile(s) [{req}] are disabled"
                )
            }
            Self::PolicyRevisionMismatch { expected, actual } => write!(
                formatter,
                "collection policy revision changed during operation (expected {expected}, got {actual})"
            ),
            Self::PolicyInvalid(msg) => write!(formatter, "invalid collection policy: {msg}"),
        }
    }
}

impl std::error::Error for AuthorizationError {}

/// Single authoritative policy decision & invocation accounting gate for all observation entry points.
#[derive(Debug, Clone)]
pub struct CollectionAuthorizer {
    policy_revision: u64,
    authorized_profiles: Vec<Profile>,
    invocations: Arc<Mutex<BTreeMap<CollectorId, usize>>>,
    source_config: Option<(PathBuf, Option<crate::config::AdmittedSourceBytes>)>,
}

fn read_source_identity(
    path: &std::path::Path,
) -> Result<Option<crate::config::AdmittedSourceBytes>, std::io::Error> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(crate::config::AdmittedSourceBytes(bytes))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Revalidate the admitted policy bytes without imposing collection consent on
/// explicit historical or administrative access.
pub fn verify_config_source(config: &ObserverConfig) -> Result<(), AuthorizationError> {
    if config.config_path.as_ref().is_some_and(|path| {
        !read_source_identity(path).is_ok_and(|current| current == config.admitted_source_bytes)
    }) {
        return Err(AuthorizationError::PolicyInvalid(
            "collection_policy_changed".to_owned(),
        ));
    }
    Ok(())
}

impl CollectionAuthorizer {
    pub fn from_config(
        config: &ObserverConfig,
        cli_acknowledged: bool,
    ) -> Result<Self, AuthorizationError> {
        enforce_privacy_consent(config, cli_acknowledged)
            .map_err(|err| AuthorizationError::ConsentRequired(err.to_string()))?;
        let source_config = config
            .config_path
            .as_ref()
            .map(|path| (path.clone(), config.admitted_source_bytes.clone()));
        verify_config_source(config)?;
        Ok(Self {
            policy_revision: config.policy_revision,
            authorized_profiles: config.profiles.clone(),
            invocations: Arc::new(Mutex::new(BTreeMap::new())),
            source_config,
        })
    }

    /// Boundary hook for collector dispatch, ordinary publication and live delivery.
    pub fn verify_current(&self) -> Result<(), AuthorizationError> {
        if self.source_config_unchanged() {
            Ok(())
        } else {
            Err(AuthorizationError::PolicyInvalid(
                "collection_policy_changed".to_owned(),
            ))
        }
    }

    pub fn source_config_unchanged(&self) -> bool {
        self.source_config.as_ref().map_or(true, |(path, before)| {
            read_source_identity(path).is_ok_and(|current| &current == before)
        })
    }

    pub fn policy_revision(&self) -> u64 {
        self.policy_revision
    }

    pub fn authorized_profiles(&self) -> &[Profile] {
        &self.authorized_profiles
    }

    pub fn verify_policy_revision(&self, current_revision: u64) -> Result<(), AuthorizationError> {
        if self.policy_revision != current_revision {
            return Err(AuthorizationError::PolicyRevisionMismatch {
                expected: self.policy_revision,
                actual: current_revision,
            });
        }
        Ok(())
    }

    pub fn is_authorized(&self, collector: CollectorId) -> bool {
        collector
            .authorizing_profiles()
            .iter()
            .any(|p| self.authorized_profiles.contains(p))
    }

    pub fn authorize(&self, collector: CollectorId) -> Result<Vec<Profile>, AuthorizationError> {
        self.verify_current()?;
        let active_scope: Vec<Profile> = collector
            .authorizing_profiles()
            .iter()
            .copied()
            .filter(|p| self.authorized_profiles.contains(p))
            .collect();
        if active_scope.is_empty() {
            return Err(AuthorizationError::ProfileDisabled {
                collector: collector.as_str(),
                required_profiles: collector.authorizing_profiles().to_vec(),
            });
        }
        let mut counts = self.invocations.lock().unwrap();
        *counts.entry(collector).or_insert(0) += 1;
        Ok(active_scope)
    }

    /// Authorizes a shared collector strictly within the intersection of `candidate_profiles`
    /// and the currently authorized profiles. Never implicitly authorizes unenabled profiles.
    pub fn authorize_shared(
        &self,
        collector_name: &'static str,
        candidate_profiles: &[Profile],
    ) -> Result<Vec<Profile>, AuthorizationError> {
        self.verify_current()?;
        let mut active_scope = Vec::new();
        for &p in candidate_profiles {
            if self.authorized_profiles.contains(&p) && !active_scope.contains(&p) {
                active_scope.push(p);
            }
        }
        if active_scope.is_empty() {
            return Err(AuthorizationError::ProfileDisabled {
                collector: collector_name,
                required_profiles: candidate_profiles.to_vec(),
            });
        }
        Ok(active_scope)
    }

    pub fn invocation_count(&self, collector: CollectorId) -> usize {
        self.invocations
            .lock()
            .unwrap()
            .get(&collector)
            .copied()
            .unwrap_or(0)
    }

    pub fn total_invocations(&self) -> usize {
        self.invocations.lock().unwrap().values().sum()
    }

    pub fn invocation_counts(&self) -> BTreeMap<CollectorId, usize> {
        self.invocations.lock().unwrap().clone()
    }
}

#[derive(Debug)]
struct PolicyInner {
    config: ObserverConfig,
    cli_acknowledged: bool,
    config_path: Option<PathBuf>,
    database_override: Option<PathBuf>,
    projects_override: Option<PathBuf>,
    generated_override: Option<PathBuf>,
    last_raw_bytes: Option<crate::config::AdmittedSourceBytes>,
    source_unreadable: bool,
    generation: u64,
    policy_error: Option<String>,
}

/// Thread-safe, reloadable collection policy state for resident daemon components.
#[derive(Debug)]
pub struct SharedPolicyState {
    inner: RwLock<PolicyInner>,
}

impl SharedPolicyState {
    pub fn new(
        config: ObserverConfig,
        cli_acknowledged: bool,
        database_override: Option<PathBuf>,
        projects_override: Option<PathBuf>,
        generated_override: Option<PathBuf>,
    ) -> Result<Self, AuthorizationError> {
        let _ = CollectionAuthorizer::from_config(&config, cli_acknowledged)?;
        let config_path = config.config_path.clone();
        let last_raw_bytes = config.admitted_source_bytes.clone();
        Ok(Self {
            inner: RwLock::new(PolicyInner {
                config,
                cli_acknowledged,
                config_path,
                database_override,
                projects_override,
                generated_override,
                last_raw_bytes,
                source_unreadable: false,
                generation: 0,
                policy_error: None,
            }),
        })
    }

    /// Checks whether the backing config file changed on disk and reloads it atomically.
    /// Returns `true` if effective policy changed (including failing closed on invalid config).
    pub fn reload_if_changed(&self) -> bool {
        Self::reload_locked(&mut self.inner.write().unwrap())
    }

    // Serialize reloads as well as live admission/writes. In particular, a
    // slower reader must not overwrite a more recently admitted configuration.
    fn reload_locked(guard: &mut PolicyInner) -> bool {
        let Some(path) = guard.config_path.clone() else {
            return false;
        };
        let current_bytes = match read_source_identity(&path) {
            Ok(bytes @ Some(_)) => bytes,
            // A resident policy source disappearing is a revocation, not an
            // invitation to admit default Core scope or default storage roots.
            Ok(None) | Err(_) => {
                if guard.source_unreadable {
                    return false;
                }
                guard.source_unreadable = true;
                guard.generation = guard.generation.wrapping_add(1);
                guard.config.profiles.clear();
                guard.config.profile_selection = ProfileSelection::Explicit(Vec::new());
                guard.config.policy_revision = guard.config.policy_revision.wrapping_add(1);
                guard.policy_error = Some("collection_policy_unreadable".to_owned());
                return true;
            }
        };
        if !guard.source_unreadable && current_bytes == guard.last_raw_bytes {
            return false;
        }
        guard.source_unreadable = false;
        guard.generation = guard.generation.wrapping_add(1);
        let candidate = load_observer_config(
            Some(&path),
            guard.database_override.as_deref(),
            guard.projects_override.as_deref(),
            guard.generated_override.as_deref(),
            None,
        );
        Self::apply_reload_result(guard, current_bytes, candidate)
    }

    // Keep the parsed capture and installation decision together. Tests can
    // supply a loader result for a source disappearing between the two reads.
    fn apply_reload_result(
        guard: &mut PolicyInner,
        current_bytes: Option<crate::config::AdmittedSourceBytes>,
        candidate: Result<ObserverConfig, crate::config::ConfigError>,
    ) -> bool {
        let prev_rev = guard.config.policy_revision;
        match candidate {
            Ok(new_cfg) if new_cfg.admitted_source_bytes.is_some() => {
                let changed = new_cfg.policy_revision != prev_rev || guard.policy_error.is_some();
                // Bind the cached identity to the bytes actually parsed, not an
                // earlier preliminary read of the source.
                guard.last_raw_bytes = new_cfg.admitted_source_bytes.clone();
                guard.config = new_cfg;
                guard.policy_error = None;
                changed
            }
            // The source may disappear after the preliminary identity read.
            // A loader fallback without parsed bytes is never resident authority.
            Ok(_) | Err(_) => {
                guard.last_raw_bytes = current_bytes;
                guard.config.profiles.clear();
                guard.config.profile_selection = ProfileSelection::Explicit(Vec::new());
                guard.config.policy_revision = guard.config.policy_revision.wrapping_add(1);
                guard.policy_error = Some("collection_policy_invalid".to_owned());
                true
            }
        }
    }

    /// Take configuration, authorizer and a process-local admission generation
    /// together. The generation cannot be reused when A -> B -> A is observed.
    pub fn authorized_snapshot(
        &self,
    ) -> Result<(ObserverConfig, CollectionAuthorizer, u64), AuthorizationError> {
        self.with_live_policy(|admission| {
            admission
                .map(|(generation, cfg, auth)| (cfg.clone(), auth, generation))
                .ok_or_else(|| {
                    AuthorizationError::PolicyInvalid("collection_policy_invalid".to_owned())
                })
        })
    }

    /// Linearize live delivery and admission with recognized policy changes.
    /// The callback must not re-enter this policy or perform blocking I/O.
    pub(crate) fn with_live_policy<R>(
        &self,
        operation: impl FnOnce(Option<(u64, &ObserverConfig, CollectionAuthorizer)>) -> R,
    ) -> R {
        let mut guard = self.inner.write().unwrap();
        Self::reload_locked(&mut guard);
        if guard.policy_error.is_none() {
            if let Ok(auth) =
                CollectionAuthorizer::from_config(&guard.config, guard.cli_acknowledged)
            {
                return operation(Some((guard.generation, &guard.config, auth)));
            }
        }
        // Even a source mismatch observed between reload and admission
        // invalidates previously issued producer tokens.
        guard.generation = guard.generation.wrapping_add(1);
        operation(None)
    }

    pub fn authorizer(&self) -> Result<CollectionAuthorizer, AuthorizationError> {
        let guard = self.inner.read().unwrap();
        if let Some(ref err) = guard.policy_error {
            return Err(AuthorizationError::PolicyInvalid(err.clone()));
        }
        CollectionAuthorizer::from_config(&guard.config, guard.cli_acknowledged)
    }

    pub fn current_config(&self) -> ObserverConfig {
        self.inner.read().unwrap().config.clone()
    }

    pub fn policy_revision(&self) -> u64 {
        self.inner.read().unwrap().config.policy_revision
    }
}

#[cfg(test)]
mod resident_reload_tests {
    use super::*;

    #[test]
    fn missing_parsed_policy_cannot_install_defaults_after_successful_preliminary_read() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let path = root.join("policy.json");
        let db = root.join("admitted/state.db");
        let projects = root.join("admitted/projects");
        let generated = root.join("admitted/generated");
        fs::write(
            &path,
            serde_json::json!({
                "profiles": ["developer"], "first_run_notice_acknowledged": true,
                "consented_profiles": ["developer"]
            })
            .to_string(),
        )
        .unwrap();
        let cfg = load_observer_config(
            Some(&path),
            Some(&db),
            Some(&projects),
            Some(&generated),
            None,
        )
        .unwrap();
        let policy = SharedPolicyState::new(cfg.clone(), false, None, None, None).unwrap();
        let preliminary_capture = cfg.admitted_source_bytes.clone();
        assert!(preliminary_capture.is_some());
        fs::remove_file(&path).unwrap();
        let defaults = load_observer_config(
            Some(&path),
            Some(&root.join("defaults/state.db")),
            Some(&root.join("defaults/projects")),
            Some(&root.join("defaults/generated")),
            None,
        )
        .unwrap();
        assert!(defaults.admitted_source_bytes.is_none());
        {
            let mut inner = policy.inner.write().unwrap();
            assert!(SharedPolicyState::apply_reload_result(
                &mut inner,
                preliminary_capture,
                Ok(defaults)
            ));
        }
        let denied = policy.current_config();
        assert_eq!(denied.database_path, db);
        assert_eq!(denied.projects_root, projects);
        assert_eq!(denied.generated_root, generated);
        assert!(denied.profiles.is_empty());
        assert!(policy.authorizer().is_err());
    }
}
