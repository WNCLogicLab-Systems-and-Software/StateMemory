use std::env;
use std::path::{Path, PathBuf};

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
        }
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
    pub first_run_notice_acknowledged: bool,
}

impl ObserverConfig {
    pub fn is_profile_enabled(&self, profile: crate::profile::Profile) -> bool {
        self.profiles.contains(&profile)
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

pub fn check_first_run_privacy_notice(config: &ObserverConfig) {
    if !config.first_run_notice_acknowledged {
        let non_core: Vec<_> = config
            .profiles
            .iter()
            .filter(|p| **p != crate::profile::Profile::Core)
            .map(|p| p.as_str())
            .collect();
        if !non_core.is_empty() {
            eprintln!(
                "StateMemory Privacy Notice: Active observation profiles include {:?}. \
                 Local developer repositories, AI sessions, or activity evidence will be observed. \
                 To restrict observation to hardware and OS telemetry only, configure 'profiles': [\"core\"] in config.json.",
                non_core
            );
        }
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
    let value = if path.exists() {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(path)?)?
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

    let is_legacy = root.get("profiles").is_none()
        && (root.get("provenance").is_some() || root.get("projects_root").is_some());

    let first_run_notice_acknowledged = if is_legacy {
        true
    } else {
        root.get("first_run_notice_acknowledged")
            .or_else(|| root.get("privacy_acknowledged"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    };

    let profiles = profiles_from_json(root.get("profiles"))?;

    Ok(ObserverConfig {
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
        first_run_notice_acknowledged,
    })
}

pub fn enforce_privacy_consent(
    config: &ObserverConfig,
    cli_acknowledged: bool,
) -> Result<(), ConfigError> {
    if config.first_run_notice_acknowledged || cli_acknowledged {
        return Ok(());
    }
    let non_core = config
        .profiles
        .iter()
        .any(|p| *p != crate::profile::Profile::Core);
    if non_core {
        return Err(ConfigError::InvalidMessage(
            "First-run privacy disclosure and confirmation required before collecting non-core profiles. Pass --acknowledge-privacy or set \"first_run_notice_acknowledged\": true in config.json.".to_string(),
        ));
    }
    Ok(())
}

pub fn profiles_from_json(
    value: Option<&serde_json::Value>,
) -> Result<Vec<crate::profile::Profile>, ConfigError> {
    match value {
        None => {
            // Field absent: default to DEFAULT_PROFILES (Core only)
            Ok(crate::profile::DEFAULT_PROFILES.to_vec())
        }
        Some(serde_json::Value::Array(items)) => {
            let mut list = Vec::new();
            for item in items {
                let s = item
                    .as_str()
                    .ok_or(ConfigError::Invalid("profile items must be strings"))?;
                let p = crate::profile::Profile::parse(s).ok_or_else(|| {
                    ConfigError::InvalidMessage(format!("unknown profile: '{s}'"))
                })?;
                if !list.contains(&p) {
                    list.push(p);
                }
            }
            if list.is_empty() {
                // Empty profile list: default to Core only
                Ok(crate::profile::DEFAULT_PROFILES.to_vec())
            } else {
                Ok(list)
            }
        }
        Some(_) => Err(ConfigError::Invalid("profiles must be an array of strings")),
    }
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
            first_run_notice_acknowledged: true,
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

        // Explicit empty array [] defaults to Core only
        assert_eq!(
            profiles_from_json(Some(&serde_json::json!([]))).unwrap(),
            vec![crate::profile::Profile::Core]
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
