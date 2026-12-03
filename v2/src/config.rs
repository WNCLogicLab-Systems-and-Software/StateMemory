use std::env;
use std::path::{Path, PathBuf};

/// Explicitness of the `"profiles"` selection in `config.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileSelection {
    /// `"profiles"` field was absent in `config.json`; effective scope defaults to Core only.
    DefaultCore,
    /// `"profiles"` field was explicitly provided (including `[]`).
    Explicit(Vec<crate::profile::Profile>),
}

impl ProfileSelection {
    pub fn effective_profiles(&self) -> Vec<crate::profile::Profile> {
        match self {
            Self::DefaultCore => crate::profile::DEFAULT_PROFILES.to_vec(),
            Self::Explicit(list) => list.clone(),
        }
    }

    pub fn is_explicit(&self) -> bool {
        matches!(self, Self::Explicit(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceConfig {
    pub nvm_enabled: bool,
    pub nvm_root: Option<PathBuf>,
    pub uv_enabled: bool,
    pub uv_root: Option<PathBuf>,
    pub rustup_enabled: bool,
    pub rustup_root: Option<PathBuf>,
    pub project_environments_enabled: bool,
    pub project_environment_names: Vec<String>,
    pub project_descriptors: bool,
    /// Optional Developer relationship evidence; legacy presentation stays exact.
    pub repository_relationships: bool,
}

impl Default for ProvenanceConfig {
    fn default() -> Self {
        Self {
            nvm_enabled: true,
            nvm_root: None,
            uv_enabled: true,
            uv_root: None,
            rustup_enabled: true,
            rustup_root: None,
            project_environments_enabled: true,
            project_environment_names: vec![".venv".to_owned(), "venv".to_owned()],
            project_descriptors: true,
            repository_relationships: false,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct AdmittedSourceBytes(pub(crate) Vec<u8>);
impl std::fmt::Debug for AdmittedSourceBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted source identity>")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObserverConfig {
    pub database_path: PathBuf,
    pub projects_root: PathBuf,
    pub generated_root: PathBuf,
    pub project_metadata_path: PathBuf,
    pub provenance: ProvenanceConfig,
    pub profiles: Vec<crate::profile::Profile>,
    pub profile_selection: ProfileSelection,
    pub first_run_notice_acknowledged: bool,
    pub consented_profiles: Option<Vec<crate::profile::Profile>>,
    pub historical_access_enabled: bool,
    pub config_path: Option<PathBuf>,
    /// In-memory load-time source identity; never serialize or log configuration bytes.
    pub admitted_source_bytes: Option<AdmittedSourceBytes>,
    pub policy_revision: u64,
}

impl ObserverConfig {
    pub fn is_profile_enabled(&self, profile: crate::profile::Profile) -> bool {
        self.profiles.contains(&profile)
    }

    pub fn set_explicit_profiles(&mut self, profiles: Vec<crate::profile::Profile>) {
        let mut deduped = Vec::new();
        for profile in profiles {
            if !deduped.contains(&profile) {
                deduped.push(profile);
            }
        }
        self.profile_selection = ProfileSelection::Explicit(deduped.clone());
        self.profiles = deduped;
        self.refresh_policy_revision();
    }

    pub fn compute_policy_revision(&self, raw_bytes: Option<&[u8]>) -> u64 {
        const OFFSET: u64 = 0xcbf29ce484222325;
        const PRIME: u64 = 0x100000001b3;
        let mut hash = OFFSET;
        let mut feed = |bytes: &[u8]| {
            for &b in bytes {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(PRIME);
            }
            hash ^= 0xff;
            hash = hash.wrapping_mul(PRIME);
        };

        feed(if self.profile_selection.is_explicit() {
            b"explicit"
        } else {
            b"default-core"
        });
        for p in &self.profiles {
            feed(p.as_str().as_bytes());
        }
        feed(if self.first_run_notice_acknowledged {
            b"ack=1"
        } else {
            b"ack=0"
        });
        if let Some(ref consented) = self.consented_profiles {
            feed(b"consented");
            for p in consented {
                feed(p.as_str().as_bytes());
            }
        } else {
            feed(b"consented=none");
        }
        feed(if self.historical_access_enabled {
            b"hist=1"
        } else {
            b"hist=0"
        });
        feed(if self.provenance.nvm_enabled {
            b"nvm=1"
        } else {
            b"nvm=0"
        });
        feed(if self.provenance.uv_enabled {
            b"uv=1"
        } else {
            b"uv=0"
        });
        feed(if self.provenance.rustup_enabled {
            b"rustup=1"
        } else {
            b"rustup=0"
        });
        feed(if self.provenance.project_environments_enabled {
            b"penv=1"
        } else {
            b"penv=0"
        });
        feed(if self.provenance.project_descriptors {
            b"pdesc=1"
        } else {
            b"pdesc=0"
        });
        if self.provenance.repository_relationships {
            feed(b"repo-rel=1");
        }
        if let Some(bytes) = raw_bytes {
            feed(bytes);
        }
        hash
    }

    pub fn refresh_policy_revision(&mut self) {
        self.policy_revision = self.compute_policy_revision(None);
    }

    pub fn export_root(&self) -> PathBuf {
        self.database_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("export")
    }

    pub fn nvm_root(&self) -> PathBuf {
        resolved_nvm_root(&self.provenance)
    }

    pub fn uv_root(&self) -> PathBuf {
        resolved_uv_root(&self.provenance)
    }

    pub fn rustup_root(&self) -> PathBuf {
        resolved_rustup_root(&self.provenance)
    }
}

pub fn resolved_nvm_root(config: &ProvenanceConfig) -> PathBuf {
    if let Some(root) = &config.nvm_root {
        return root.clone();
    }
    if let Some(path) = nonempty_env("NVM_DIR") {
        return PathBuf::from(path);
    }
    if let Some(path) = nonempty_env("XDG_CONFIG_HOME") {
        return PathBuf::from(path).join("nvm");
    }
    home_dir().join(".nvm")
}

pub fn resolved_uv_root(config: &ProvenanceConfig) -> PathBuf {
    if let Some(root) = &config.uv_root {
        return root.clone();
    }
    if let Some(path) = nonempty_env("UV_PYTHON_INSTALL_DIR") {
        return PathBuf::from(path);
    }
    if let Some(path) = nonempty_env("XDG_DATA_HOME") {
        return PathBuf::from(path).join("uv").join("python");
    }
    home_dir()
        .join(".local")
        .join("share")
        .join("uv")
        .join("python")
}

pub fn resolved_rustup_root(config: &ProvenanceConfig) -> PathBuf {
    if let Some(root) = &config.rustup_root {
        return root.clone();
    }
    if let Some(path) = nonempty_env("RUSTUP_HOME") {
        return PathBuf::from(path);
    }
    home_dir().join(".rustup")
}

fn nonempty_env(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn home_dir() -> PathBuf {
    nonempty_env("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Invalid(&'static str),
    InvalidMessage(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
            Self::InvalidMessage(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<std::io::Error> for ConfigError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for ConfigError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

pub fn default_config_path() -> PathBuf {
    if let Some(path) = nonempty_env("STATEMEMORY_CONFIG") {
        return expand_user_path(Path::new(&path));
    }
    if let Some(config_home) = nonempty_env("XDG_CONFIG_HOME") {
        return PathBuf::from(config_home)
            .join("logiclab")
            .join("statememory")
            .join("config.json");
    }
    home_dir()
        .join(".config")
        .join("logiclab")
        .join("statememory")
        .join("config.json")
}

pub fn default_database_path() -> PathBuf {
    if let Some(path) = nonempty_env("STATEMEMORY_DATABASE") {
        return expand_user_path(Path::new(&path));
    }
    if let Some(state_home) = nonempty_env("XDG_STATE_HOME") {
        return PathBuf::from(state_home)
            .join("logiclab")
            .join("statememory")
            .join("statememory.db");
    }
    home_dir()
        .join(".local")
        .join("state")
        .join("logiclab")
        .join("statememory")
        .join("statememory.db")
}

pub fn default_projects_root() -> PathBuf {
    if let Some(path) = nonempty_env("STATEMEMORY_PROJECTS_ROOT") {
        return expand_user_path(Path::new(&path));
    }
    home_dir().join("Projects")
}

pub fn default_generated_root() -> PathBuf {
    if let Some(path) = nonempty_env("STATEMEMORY_GENERATED_ROOT") {
        return expand_user_path(Path::new(&path));
    }
    home_dir()
        .join("Knowledge")
        .join("LogicLab")
        .join("Generated")
}

pub fn canonical_target_path(path: &Path) -> PathBuf {
    if let Ok(c) = path.canonicalize() {
        return c;
    }
    let mut components = Vec::new();
    let mut current = path;
    while !current.exists() {
        if let Some(parent) = current.parent() {
            if let Some(name) = current.file_name() {
                components.push(name);
            }
            current = parent;
        } else {
            break;
        }
    }
    let base = current
        .canonicalize()
        .unwrap_or_else(|_| current.to_path_buf());
    let mut res = base;
    for part in components.into_iter().rev() {
        res.push(part);
    }
    res
}

pub fn protected_production_roots() -> Vec<PathBuf> {
    let home = home_dir();
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 1000;

    vec![
        home.join(".local/state/logiclab/statememory"),
        home.join(".config/logiclab/statememory"),
        home.join(".local/libexec"),
        home.join(".config/systemd/user"),
        PathBuf::from(format!("/run/user/{uid}/logiclab")),
        home.join("Knowledge/LogicLab"),
    ]
}

pub fn is_production_path(path: &Path) -> bool {
    is_production_path_against_roots(path, &protected_production_roots())
}

pub fn is_production_path_against_roots(path: &Path, roots: &[PathBuf]) -> bool {
    let target = canonical_target_path(path);
    for root in roots {
        let canonical_root = canonical_target_path(root);
        if target == canonical_root || target.starts_with(&canonical_root) {
            return true;
        }
    }
    false
}

pub fn is_dev_or_temp_path(path: &Path) -> bool {
    let target = canonical_target_path(path);
    let temp = std::env::temp_dir();
    let canonical_temp = canonical_target_path(&temp);
    if target == canonical_temp || target.starts_with(&canonical_temp) {
        return true;
    }
    if target.starts_with("/tmp") || target.starts_with("/var/tmp") {
        return true;
    }
    if let Ok(cwd) = std::env::current_dir() {
        let canonical_cwd = canonical_target_path(&cwd);
        if target == canonical_cwd || target.starts_with(&canonical_cwd) {
            return true;
        }
    }
    let target_str = target.to_string_lossy();
    if target_str.contains("statememory-dev") || target_str.contains("statememory_dev") {
        return true;
    }
    false
}

pub fn assert_dev_isolation(path: &Path) -> Result<(), ConfigError> {
    if nonempty_env("STATEMEMORY_ISOLATED").as_deref() == Some("1")
        || nonempty_env("STATEMEMORY_DEV").as_deref() == Some("1")
    {
        if is_production_path(path) {
            return Err(ConfigError::Invalid(
                "CRITICAL ISOLATION VIOLATION: Execution targeted protected production path in isolated development mode!",
            ));
        }
        if !is_dev_or_temp_path(path) {
            return Err(ConfigError::Invalid(
                "ISOLATION VIOLATION: In isolated development mode, target path must reside within verified dev/temp directory!",
            ));
        }
    }
    Ok(())
}

pub fn privacy_disclosure_json(config: &ObserverConfig) -> serde_json::Value {
    let profiles: Vec<serde_json::Value> = config
        .profiles
        .iter()
        .map(|p| {
            serde_json::json!({
                "id": p.as_str(),
                "title": p.title(),
                "collects": p.description(),
            })
        })
        .collect();
    serde_json::json!({
        "enabled_profiles": profiles,
        "retained_evidence": format!(
            "Local SQLite database at {} retains historical observations across profile changes until explicitly removed.",
            config.database_path.display()
        ),
        "generated_outputs": format!(
            "JSON exports under {} and managed Markdown/Canvas/Base views under {} are derived strictly from active authorized profiles.",
            config.export_root().display(),
            config.generated_root.display()
        ),
        "how_to_disable": "Set \"profiles\": [] in config.json (or pass --profile \"\") to halt all collection.",
        "historical_evidence_visibility": "Retained evidence from disabled profiles is hidden from ordinary outputs and can only be viewed via explicit historical inspection."
    })
}

pub fn privacy_disclosure_summary(config: &ObserverConfig) -> String {
    let scope_desc = if config.profiles.is_empty() {
        "none (\"profiles\": [] — zero collection)".to_owned()
    } else {
        config
            .profiles
            .iter()
            .map(|p| format!("{} ({})", p.as_str(), p.description()))
            .collect::<Vec<_>>()
            .join("; ")
    };
    format!(
        "StateMemory Privacy Disclosure — Active profiles: [{scope_desc}]. \
         Retained evidence: SQLite database retains historical observations even after a profile is disabled. \
         Generated outputs: snapshots under {} and generated vault views under {}. \
         To disable all collection: set \"profiles\": [] in config.json. \
         Retained disabled-profile evidence stays hidden from ordinary views unless explicitly inspected via historical access.",
        config.export_root().display(),
        config.generated_root.display(),
    )
}

pub fn unconsented_profiles(config: &ObserverConfig) -> Vec<crate::profile::Profile> {
    if config.profiles.is_empty() {
        return Vec::new();
    }
    if !config.first_run_notice_acknowledged {
        return config.profiles.clone();
    }
    let covered: &[crate::profile::Profile] = match config.consented_profiles.as_deref() {
        Some(list) => list,
        None => crate::profile::DEFAULT_PROFILES,
    };
    config
        .profiles
        .iter()
        .copied()
        .filter(|p| !covered.contains(p))
        .collect()
}

pub fn check_first_run_privacy_notice(config: &ObserverConfig) {
    if !unconsented_profiles(config).is_empty() {
        eprintln!("{}", privacy_disclosure_summary(config));
    }
}

pub fn load_observer_config(
    config_path: Option<&Path>,
    database_override: Option<&Path>,
    projects_override: Option<&Path>,
    generated_override: Option<&Path>,
    project_metadata_override: Option<&Path>,
) -> Result<ObserverConfig, ConfigError> {
    let path = config_path
        .map(expand_user_path)
        .unwrap_or_else(default_config_path);
    let raw_bytes = if path.exists() {
        Some(std::fs::read(&path)?)
    } else {
        None
    };
    let value = if let Some(ref bytes) = raw_bytes {
        serde_json::from_slice::<serde_json::Value>(bytes)?
    } else {
        serde_json::json!({})
    };
    let root = value.as_object().ok_or(ConfigError::Invalid(
        "StateMemory config must be a JSON object",
    ))?;

    let provenance = provenance_config_from_json(root.get("provenance"))?;

    let database_path = database_override
        .map(expand_user_path)
        .or_else(|| json_path(root.get("database_path")))
        .or_else(|| json_path(root.get("database")))
        .unwrap_or_else(default_database_path);
    assert_dev_isolation(&database_path)?;

    let generated_root = generated_override
        .map(expand_user_path)
        .or_else(|| json_path(root.get("generated_root")))
        .unwrap_or_else(default_generated_root);
    assert_dev_isolation(&generated_root)?;

    let first_run_notice_acknowledged = match root
        .get("first_run_notice_acknowledged")
        .or_else(|| root.get("privacy_acknowledged"))
    {
        None => false,
        Some(v) => v.as_bool().ok_or(ConfigError::Invalid(
            "first_run_notice_acknowledged must be true or false",
        ))?,
    };

    let consented_profiles = match root.get("consented_profiles") {
        None => None,
        Some(v) => Some(parse_profile_array(v, "consented_profiles")?),
    };

    let historical_access_enabled = match root.get("historical_access_enabled") {
        None => match root.get("historical_access") {
            None => true,
            Some(obj) => {
                let map = obj.as_object().ok_or(ConfigError::Invalid(
                    "historical_access must be a JSON object",
                ))?;
                match map.get("enabled") {
                    None => true,
                    Some(v) => v.as_bool().ok_or(ConfigError::Invalid(
                        "historical_access.enabled must be true or false",
                    ))?,
                }
            }
        },
        Some(v) => v.as_bool().ok_or(ConfigError::Invalid(
            "historical_access_enabled must be true or false",
        ))?,
    };

    let profile_selection = profile_selection_from_json(root.get("profiles"))?;
    let profiles = profile_selection.effective_profiles();

    let mut cfg = ObserverConfig {
        database_path,
        projects_root: projects_override
            .map(expand_user_path)
            .or_else(|| json_path(root.get("projects_root")))
            .unwrap_or_else(default_projects_root),
        generated_root,
        project_metadata_path: project_metadata_override
            .map(expand_user_path)
            .or_else(|| json_path(root.get("project_metadata_path")))
            .unwrap_or_else(|| default_config_path().with_file_name("projects.json")),
        provenance,
        profiles,
        profile_selection,
        first_run_notice_acknowledged,
        consented_profiles,
        historical_access_enabled,
        config_path: Some(path),
        admitted_source_bytes: raw_bytes.clone().map(AdmittedSourceBytes),
        policy_revision: 0,
    };
    cfg.policy_revision = cfg.compute_policy_revision(raw_bytes.as_deref());
    Ok(cfg)
}

pub fn enforce_privacy_consent(
    config: &ObserverConfig,
    cli_acknowledged: bool,
) -> Result<(), ConfigError> {
    if config.profiles.is_empty() || cli_acknowledged {
        return Ok(());
    }
    let missing = unconsented_profiles(config);
    if missing.is_empty() {
        return Ok(());
    }
    let missing_names = missing
        .iter()
        .map(|p| p.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let disclosure = privacy_disclosure_summary(config);
    if !config.first_run_notice_acknowledged {
        return Err(ConfigError::InvalidMessage(format!(
            "First-run privacy disclosure and confirmation required before observation begins (unconsented profiles: [{missing_names}]). Pass --acknowledge-privacy or set \"first_run_notice_acknowledged\": true and \"consented_profiles\" in config.json. {disclosure}"
        )));
    }
    Err(ConfigError::InvalidMessage(format!(
        "Profile scope expansion requires confirmation: [{missing_names}] are not covered by consented_profiles. Pass --acknowledge-privacy or update \"consented_profiles\" in config.json. {disclosure}"
    )))
}

fn parse_profile_array(
    value: &serde_json::Value,
    field_name: &str,
) -> Result<Vec<crate::profile::Profile>, ConfigError> {
    let items = value.as_array().ok_or_else(|| {
        ConfigError::InvalidMessage(format!("{field_name} must be an array of strings"))
    })?;
    let mut list = Vec::new();
    for item in items {
        let s = item.as_str().ok_or_else(|| {
            ConfigError::InvalidMessage(format!("{field_name} items must be strings"))
        })?;
        let p = crate::profile::Profile::parse(s)
            .ok_or_else(|| ConfigError::InvalidMessage(format!("unknown profile: '{s}'")))?;
        if !list.contains(&p) {
            list.push(p);
        }
    }
    Ok(list)
}

pub fn profile_selection_from_json(
    value: Option<&serde_json::Value>,
) -> Result<ProfileSelection, ConfigError> {
    match value {
        None => Ok(ProfileSelection::DefaultCore),
        Some(v) => Ok(ProfileSelection::Explicit(parse_profile_array(
            v, "profiles",
        )?)),
    }
}

pub fn profiles_from_json(
    value: Option<&serde_json::Value>,
) -> Result<Vec<crate::profile::Profile>, ConfigError> {
    Ok(profile_selection_from_json(value)?.effective_profiles())
}

pub fn observer_config_to_json(config: &ObserverConfig) -> serde_json::Value {
    let mut managers = serde_json::Map::new();
    let mut nvm = serde_json::Map::new();
    nvm.insert(
        "enabled".to_owned(),
        serde_json::Value::Bool(config.provenance.nvm_enabled),
    );
    if let Some(ref root) = config.provenance.nvm_root {
        nvm.insert(
            "root".to_owned(),
            serde_json::Value::String(root.to_string_lossy().into_owned()),
        );
    }
    managers.insert("nvm".to_owned(), serde_json::Value::Object(nvm));

    let mut uv = serde_json::Map::new();
    uv.insert(
        "enabled".to_owned(),
        serde_json::Value::Bool(config.provenance.uv_enabled),
    );
    if let Some(ref root) = config.provenance.uv_root {
        uv.insert(
            "root".to_owned(),
            serde_json::Value::String(root.to_string_lossy().into_owned()),
        );
    }
    managers.insert("uv".to_owned(), serde_json::Value::Object(uv));

    let mut rustup = serde_json::Map::new();
    rustup.insert(
        "enabled".to_owned(),
        serde_json::Value::Bool(config.provenance.rustup_enabled),
    );
    if let Some(ref root) = config.provenance.rustup_root {
        rustup.insert(
            "root".to_owned(),
            serde_json::Value::String(root.to_string_lossy().into_owned()),
        );
    }
    managers.insert("rustup".to_owned(), serde_json::Value::Object(rustup));

    let mut root = serde_json::Map::new();
    root.insert(
        "database_path".to_owned(),
        serde_json::Value::String(config.database_path.to_string_lossy().into_owned()),
    );
    root.insert(
        "projects_root".to_owned(),
        serde_json::Value::String(config.projects_root.to_string_lossy().into_owned()),
    );
    root.insert(
        "generated_root".to_owned(),
        serde_json::Value::String(config.generated_root.to_string_lossy().into_owned()),
    );
    root.insert(
        "project_metadata_path".to_owned(),
        serde_json::Value::String(config.project_metadata_path.to_string_lossy().into_owned()),
    );
    root.insert(
        "provenance".to_owned(),
        serde_json::json!({
            "runtime_managers": serde_json::Value::Object(managers),
            "project_environments": {
                "enabled": config.provenance.project_environments_enabled,
                "names": config.provenance.project_environment_names,
            },
            "project_descriptors": config.provenance.project_descriptors,
            "repository_relationships": config.provenance.repository_relationships,
        }),
    );

    if let ProfileSelection::Explicit(ref selected) = config.profile_selection {
        root.insert(
            "profiles".to_owned(),
            serde_json::Value::Array(
                selected
                    .iter()
                    .map(|p| serde_json::Value::String(p.as_str().to_owned()))
                    .collect(),
            ),
        );
    }

    root.insert(
        "first_run_notice_acknowledged".to_owned(),
        serde_json::Value::Bool(config.first_run_notice_acknowledged),
    );
    if let Some(ref consented) = config.consented_profiles {
        root.insert(
            "consented_profiles".to_owned(),
            serde_json::Value::Array(
                consented
                    .iter()
                    .map(|p| serde_json::Value::String(p.as_str().to_owned()))
                    .collect(),
            ),
        );
    }
    root.insert(
        "historical_access_enabled".to_owned(),
        serde_json::Value::Bool(config.historical_access_enabled),
    );
    serde_json::Value::Object(root)
}

pub fn save_observer_config(path: &Path, config: &ObserverConfig) -> Result<(), ConfigError> {
    assert_dev_isolation(path)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let bytes = serde_json::to_vec_pretty(&observer_config_to_json(config))?;
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
    use std::io::Write;
    temp.write_all(&bytes)?;
    temp.write_all(b"\n")?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| ConfigError::Io(e.error))?;
    Ok(())
}

pub fn config_history_start(config_path: Option<&Path>) -> Result<Option<String>, ConfigError> {
    let path = config_path
        .map(expand_user_path)
        .unwrap_or_else(default_config_path);
    if !path.exists() {
        return Ok(None);
    }
    let value = serde_json::from_slice::<serde_json::Value>(&std::fs::read(path)?)?;
    let root = value.as_object().ok_or(ConfigError::Invalid(
        "StateMemory config must be a JSON object",
    ))?;
    Ok(root
        .get("history_start")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().to_owned()))
}

fn provenance_config_from_json(
    value: Option<&serde_json::Value>,
) -> Result<ProvenanceConfig, ConfigError> {
    let Some(value) = value else {
        return Ok(ProvenanceConfig::default());
    };
    let object = value
        .as_object()
        .ok_or(ConfigError::Invalid("provenance must be a JSON object"))?;
    let managers = object
        .get("runtime_managers")
        .map(|value| {
            value.as_object().ok_or(ConfigError::Invalid(
                "provenance.runtime_managers must be a JSON object",
            ))
        })
        .transpose()?;

    let mut config = ProvenanceConfig::default();
    if let Some(value) = object.get("repository_relationships") {
        config.repository_relationships = value.as_bool().ok_or(ConfigError::Invalid(
            "provenance.repository_relationships must be a boolean",
        ))?;
    }
    if let Some(managers) = managers {
        apply_manager_json(
            managers.get("nvm"),
            &mut config.nvm_enabled,
            &mut config.nvm_root,
        )?;
        apply_manager_json(
            managers.get("uv"),
            &mut config.uv_enabled,
            &mut config.uv_root,
        )?;
        apply_manager_json(
            managers.get("rustup"),
            &mut config.rustup_enabled,
            &mut config.rustup_root,
        )?;
    }

    if let Some(environments) = object.get("project_environments") {
        let environments = environments.as_object().ok_or(ConfigError::Invalid(
            "provenance.project_environments must be a JSON object",
        ))?;
        if let Some(enabled) = environments.get("enabled") {
            config.project_environments_enabled = enabled.as_bool().ok_or(ConfigError::Invalid(
                "project_environments.enabled must be true or false",
            ))?;
        }
        if let Some(names) = environments.get("names") {
            let names = names.as_array().ok_or(ConfigError::Invalid(
                "project_environments.names must be a non-empty array",
            ))?;
            if names.is_empty() {
                return Err(ConfigError::Invalid(
                    "project_environments.names must be a non-empty array",
                ));
            }
            let mut parsed = Vec::new();
            for name in names {
                let name = name
                    .as_str()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .ok_or(ConfigError::Invalid(
                        "project environment names must be non-empty strings",
                    ))?;
                if matches!(name, "." | "..") || name.contains('/') || name.contains(char::from(92))
                {
                    return Err(ConfigError::Invalid(
                        "project environment names must be direct child names",
                    ));
                }
                if !parsed.iter().any(|existing| existing == name) {
                    parsed.push(name.to_owned());
                }
            }
            config.project_environment_names = parsed;
        }
    }

    if let Some(enabled) = object.get("project_descriptors") {
        config.project_descriptors = enabled.as_bool().ok_or(ConfigError::Invalid(
            "provenance.project_descriptors must be true or false",
        ))?;
    }

    Ok(config)
}

fn apply_manager_json(
    value: Option<&serde_json::Value>,
    enabled: &mut bool,
    root: &mut Option<PathBuf>,
) -> Result<(), ConfigError> {
    let Some(value) = value else {
        return Ok(());
    };
    let object = value.as_object().ok_or(ConfigError::Invalid(
        "runtime manager config must be a JSON object",
    ))?;
    if let Some(raw_enabled) = object.get("enabled") {
        *enabled = raw_enabled.as_bool().ok_or(ConfigError::Invalid(
            "runtime manager enabled must be true or false",
        ))?;
    }
    if let Some(raw_root) = object.get("root") {
        let raw_root = raw_root
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or(ConfigError::Invalid(
                "runtime manager root must be a non-empty path string",
            ))?;
        *root = Some(expand_user_path(Path::new(raw_root)));
    }
    Ok(())
}

fn json_path(value: Option<&serde_json::Value>) -> Option<PathBuf> {
    value
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| expand_user_path(Path::new(value)))
}

pub fn expand_user_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if text == "~" {
        return home_dir();
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn observer_export_root_stays_beside_database() {
        let root = tempdir().unwrap();
        let config = ObserverConfig {
            database_path: root.path().join("state/statememory.db"),
            projects_root: root.path().join("Projects"),
            generated_root: root.path().join("Generated"),
            project_metadata_path: root.path().join("projects.json"),
            provenance: ProvenanceConfig::default(),
            profiles: crate::profile::ALL_PROFILES.to_vec(),
            profile_selection: ProfileSelection::Explicit(crate::profile::ALL_PROFILES.to_vec()),
            first_run_notice_acknowledged: true,
            consented_profiles: Some(crate::profile::ALL_PROFILES.to_vec()),
            historical_access_enabled: true,
            config_path: None,
            admitted_source_bytes: None,
            policy_revision: 0,
        };
        assert_eq!(config.export_root(), root.path().join("state/export"));
    }

    #[test]
    fn explicit_manager_roots_win() {
        let root = tempdir().unwrap();
        let provenance = ProvenanceConfig {
            nvm_root: Some(root.path().join("nvm")),
            uv_root: Some(root.path().join("uv")),
            rustup_root: Some(root.path().join("rustup")),
            ..ProvenanceConfig::default()
        };
        assert_eq!(resolved_nvm_root(&provenance), root.path().join("nvm"));
        assert_eq!(resolved_uv_root(&provenance), root.path().join("uv"));
        assert_eq!(
            resolved_rustup_root(&provenance),
            root.path().join("rustup")
        );
    }

    #[test]
    fn loads_v1_compatible_path_and_provenance_config_and_defaults_to_core_profile() {
        let root = tempdir().unwrap();
        let config_path = root.path().join("config.json");
        std::fs::write(
            &config_path,
            serde_json::json!({
                "projects_root": root.path().join("Work").to_string_lossy(),
                "generated_root": root.path().join("Generated").to_string_lossy(),
                "project_metadata_path": root.path().join("project-metadata.json").to_string_lossy(),
                "history_start": "2026-08-01T00:00:00-04:00",
                "provenance": {
                    "runtime_managers": {
                        "nvm": {"enabled": false},
                        "uv": {"root": root.path().join("uv").to_string_lossy()}
                    },
                    "project_environments": {
                        "enabled": true,
                        "names": [".venv", "env"]
                    },
                    "project_descriptors": false
                }
            })
            .to_string(),
        )
        .unwrap();

        let loaded = load_observer_config(Some(&config_path), None, None, None, None).unwrap();
        assert_eq!(loaded.projects_root, root.path().join("Work"));
        assert_eq!(loaded.generated_root, root.path().join("Generated"));
        assert_eq!(
            loaded.project_metadata_path,
            root.path().join("project-metadata.json")
        );
        assert!(!loaded.provenance.nvm_enabled);
        assert_eq!(loaded.provenance.uv_root, Some(root.path().join("uv")));
        assert_eq!(
            loaded.provenance.project_environment_names,
            vec![".venv".to_owned(), "env".to_owned()]
        );
        assert!(!loaded.provenance.project_descriptors);
        // DP-01 verification: legacy configuration without profiles field defaults strictly to Core only
        assert_eq!(loaded.profiles, vec![crate::profile::Profile::Core]);
        assert_eq!(
            config_history_start(Some(&config_path)).unwrap().as_deref(),
            Some("2026-08-01T00:00:00-04:00")
        );
    }

    #[test]
    fn profiles_from_json_semantics() {
        // Missing profiles defaults to Core only
        assert_eq!(
            profiles_from_json(None).unwrap(),
            vec![crate::profile::Profile::Core]
        );

        // Explicit empty array [] remains empty
        assert_eq!(
            profiles_from_json(Some(&serde_json::json!([]))).unwrap(),
            Vec::<crate::profile::Profile>::new()
        );

        // Invalid profile name rejects configuration
        assert!(profiles_from_json(Some(&serde_json::json!(["bogus_profile"]))).is_err());
        assert!(profiles_from_json(Some(&serde_json::json!(123))).is_err());
        assert!(profiles_from_json(Some(&serde_json::json!([123]))).is_err());

        // Valid explicit profiles are preserved and deduplicated
        assert_eq!(
            profiles_from_json(Some(&serde_json::json!(["core", "developer", "core"]))).unwrap(),
            vec![
                crate::profile::Profile::Core,
                crate::profile::Profile::Developer
            ]
        );
    }

    #[test]
    fn rejects_project_environment_names_that_escape_project_root() {
        let root = tempdir().unwrap();
        let config_path = root.path().join("config.json");
        std::fs::write(
            &config_path,
            r#"{"provenance":{"project_environments":{"names":["../escape"]}}}"#,
        )
        .unwrap();

        assert!(load_observer_config(Some(&config_path), None, None, None, None).is_err());
    }

    #[test]
    fn dev_isolation_guard_blocks_synthetic_production_paths() {
        // Test safeguards against synthetic fixtures rather than touching real production paths
        let fixture_root = tempdir().unwrap();
        let synth_prod_db = fixture_root.path().join("synthetic_prod/statememory.db");
        let synth_prod_roots = vec![fixture_root.path().join("synthetic_prod")];

        assert!(is_production_path_against_roots(
            &synth_prod_db,
            &synth_prod_roots
        ));
        let non_prod = fixture_root.path().join("other_dir/test.db");
        assert!(!is_production_path_against_roots(
            &non_prod,
            &synth_prod_roots
        ));

        // Isolated mode allows tempdir paths
        let temp_dest = fixture_root
            .path()
            .join("isolated_workspace/statememory.db");
        assert!(is_dev_or_temp_path(&temp_dest));
    }

    #[test]
    fn env_overrides_take_precedence() {
        std::env::set_var("STATEMEMORY_DATABASE", "/tmp/custom/test.db");
        std::env::set_var("STATEMEMORY_PROJECTS_ROOT", "/tmp/custom/Projects");
        std::env::set_var("STATEMEMORY_GENERATED_ROOT", "/tmp/custom/Generated");

        assert_eq!(
            default_database_path(),
            PathBuf::from("/tmp/custom/test.db")
        );
        assert_eq!(
            default_projects_root(),
            PathBuf::from("/tmp/custom/Projects")
        );
        assert_eq!(
            default_generated_root(),
            PathBuf::from("/tmp/custom/Generated")
        );

        std::env::remove_var("STATEMEMORY_DATABASE");
        std::env::remove_var("STATEMEMORY_PROJECTS_ROOT");
        std::env::remove_var("STATEMEMORY_GENERATED_ROOT");
    }
}
