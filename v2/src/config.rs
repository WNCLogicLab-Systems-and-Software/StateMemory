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
    pub provenance: ProvenanceConfig,
}

impl ObserverConfig {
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
    home_dir()\n        .join(".local")\n        .join("share")\n        .join("uv")\n        .join("python")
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
            provenance: ProvenanceConfig::default(),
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
        assert_eq!(\n            resolved_rustup_root(&provenance),\n            root.path().join("rustup")\n        );
    }
}
