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
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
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

pub fn is_production_path(path: &Path) -> bool {
    let home = home_dir();
    let prod_db = home.join(".local/state/logiclab/statememory/statememory.db");
    let prod_cfg = home.join(".config/logiclab/statememory/config.json");
    let prod_vault = home.join("Knowledge/LogicLab/Generated");
    let path_str = path.to_string_lossy();

    path == prod_db
        || path == prod_cfg
        || path == prod_vault
        || path_str.contains("/.local/state/logiclab/statememory/statememory.db")
        || path_str.contains("/.config/logiclab/statememory/config.json")
        || path_str.contains("/Knowledge/LogicLab")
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
    }
    Ok(())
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
        .unwrap_or_else(default_database_path);
    assert_dev_isolation(&database_path)?;

    let generated_root = generated_override
        .map(expand_user_path)
        .or_else(|| json_path(root.get("generated_root")))
        .unwrap_or_else(default_generated_root);
    assert_dev_isolation(&generated_root)?;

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
        profiles: profiles_from_json(root.get("profiles")),
    })
}

fn profiles_from_json(value: Option<&serde_json::Value>) -> Vec<crate::profile::Profile> {
    match value {
        Some(serde_json::Value::Array(items)) => {
            let mut list = Vec::new();
            for item in items {
                if let Some(s) = item.as_str() {
                    if let Some(p) = crate::profile::Profile::parse(s) {
                        if !list.contains(&p) {
                            list.push(p);
                        }
                    }
                }
            }
            if list.is_empty() {
                crate::profile::DEFAULT_PROFILES.to_vec()
            } else {
                list
            }
        }
        _ => crate::profile::DEFAULT_PROFILES.to_vec(),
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
    fn loads_v1_compatible_path_and_provenance_config() {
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
        assert_eq!(
            config_history_start(Some(&config_path)).unwrap().as_deref(),
            Some("2026-08-01T00:00:00-04:00")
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
    fn dev_isolation_guard_blocks_production_paths() {
        std::env::set_var("STATEMEMORY_ISOLATED", "1");
        let prod_db = home_dir().join(".local/state/logiclab/statememory/statememory.db");
        assert!(assert_dev_isolation(&prod_db).is_err());

        let isolated_db = PathBuf::from("/tmp/statememory-test/state/statememory.db");
        assert!(assert_dev_isolation(&isolated_db).is_ok());
        std::env::remove_var("STATEMEMORY_ISOLATED");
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
