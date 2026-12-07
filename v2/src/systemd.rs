use crate::config::{assert_dev_isolation, expand_user_path, ConfigError};
use crate::storage::{
    ensure_owned_by_current_user, is_symlink, validate_no_symlink_ancestors, StorageError,
};
use serde::Serialize;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

pub const OBSERVER_SERVICE_NAME: &str = "logiclab-statememory-observer.service";
pub const SCAN_SERVICE_NAME: &str = "logiclab-statememory-scan.service";
pub const SCAN_TIMER_NAME: &str = "logiclab-statememory-scan.timer";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SystemdInstallReport {
    pub files: Vec<PathBuf>,
    pub created: Vec<PathBuf>,
    pub updated: Vec<PathBuf>,
    pub unchanged: Vec<PathBuf>,
}

#[derive(Debug)]
pub enum SystemdError {
    Io(std::io::Error),
    Invalid(&'static str),
    InvalidMessage(String),
}

impl fmt::Display for SystemdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
            Self::InvalidMessage(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for SystemdError {}

impl From<std::io::Error> for SystemdError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<StorageError> for SystemdError {
    fn from(value: StorageError) -> Self {
        Self::InvalidMessage(value.to_string())
    }
}

impl From<ConfigError> for SystemdError {
    fn from(value: ConfigError) -> Self {
        Self::InvalidMessage(value.to_string())
    }
}

fn validate_systemd_path_value(path: &Path, label: &str) -> Result<String, SystemdError> {
    if path.as_os_str().is_empty() {
        return Err(SystemdError::InvalidMessage(format!(
            "{label} path must not be empty"
        )));
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(SystemdError::InvalidMessage(format!(
            "{label} path must not contain '..' traversal segments"
        )));
    }
    let text = path
        .to_str()
        .ok_or_else(|| SystemdError::InvalidMessage(format!("{label} path must be UTF-8")))?;
    if text.contains('\n')
        || text.contains('\r')
        || text.contains(char::from(34))
        || text.contains(char::from(92))
    {
        return Err(SystemdError::Invalid(
            "statememoryd path contains unsupported systemd quoting characters",
        ));
    }
    Ok(text.to_owned())
}

fn validate_unit_dir_safe(unit_dir: &Path) -> Result<(), SystemdError> {
    if unit_dir.as_os_str().is_empty() {
        return Err(SystemdError::Invalid("systemd unit_dir must not be empty"));
    }
    if unit_dir
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(SystemdError::Invalid(
            "systemd unit_dir must not contain '..' traversal segments",
        ));
    }
    assert_dev_isolation(unit_dir)?;
    validate_no_symlink_ancestors(unit_dir)?;
    match fs::symlink_metadata(unit_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(SystemdError::Invalid(
                    "systemd unit_dir must not be a symlink",
                ));
            }
            if !meta.is_dir() {
                return Err(SystemdError::Invalid(
                    "systemd unit_dir must be a directory",
                ));
            }
            ensure_owned_by_current_user(
                unit_dir,
                "systemd unit_dir is not owned by the current user",
            )?;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(SystemdError::Io(err)),
    }
    Ok(())
}

pub fn default_unit_dir() -> PathBuf {
    expand_user_path(Path::new("~/.config/systemd/user"))
}

pub fn render_user_units(
    executable: &Path,
    interval_minutes: u32,
) -> Result<Vec<(String, String)>, SystemdError> {
    render_user_units_with_config(executable, interval_minutes, None)
}

pub fn render_user_units_with_config(
    executable: &Path,
    interval_minutes: u32,
    config_path: Option<&Path>,
) -> Result<Vec<(String, String)>, SystemdError> {
    if interval_minutes == 0 {
        return Err(SystemdError::Invalid("interval_minutes must be at least 1"));
    }
    let executable = validate_systemd_path_value(executable, "statememoryd")?;
    let executable = quote_systemd_argument(&executable);
    let config_suffix = if let Some(cfg) = config_path {
        let cfg_text = validate_systemd_path_value(cfg, "config")?;
        format!(" --config {}", quote_systemd_argument(&cfg_text))
    } else {
        String::new()
    };

    let observer = format!(
        "[Unit]\nDescription=LogicLab StateMemory V2 resident observer\nStartLimitIntervalSec=60\nStartLimitBurst=5\n\n[Service]\nType=simple\nExecStart={executable} observe{config_suffix}\nUMask=0077\nRestart=on-failure\nRestartSec=5\n\n[Install]\nWantedBy=default.target\n"
    );
    let scan = format!(
        "[Unit]\nDescription=LogicLab StateMemory V2 workstation reconciliation\n\n[Service]\nType=oneshot\nExecStart={executable} reconcile{config_suffix}\nUMask=0077\n\n[Install]\nWantedBy=default.target\n"
    );
    let timer = format!(
        "[Unit]\nDescription=Run LogicLab StateMemory V2 every {interval_minutes} minutes\n\n[Timer]\nOnActiveSec=1min\nOnUnitInactiveSec={interval_minutes}min\nUnit={SCAN_SERVICE_NAME}\n\n[Install]\nWantedBy=timers.target\n"
    );

    Ok(vec![
        (OBSERVER_SERVICE_NAME.to_owned(), observer),
        (SCAN_SERVICE_NAME.to_owned(), scan),
        (SCAN_TIMER_NAME.to_owned(), timer),
    ])
}

pub fn install_user_units(
    executable: &Path,
    unit_dir: &Path,
    interval_minutes: u32,
    dry_run: bool,
) -> Result<Vec<PathBuf>, SystemdError> {
    Ok(
        install_user_units_with_config(executable, unit_dir, interval_minutes, None, dry_run)?
            .files,
    )
}

pub fn install_user_units_with_config(
    executable: &Path,
    unit_dir: &Path,
    interval_minutes: u32,
    config_path: Option<&Path>,
    dry_run: bool,
) -> Result<SystemdInstallReport, SystemdError> {
    let units = render_user_units_with_config(executable, interval_minutes, config_path)?;
    if let Ok(meta) = fs::symlink_metadata(executable) {
        if meta.file_type().is_symlink() {
            let target_meta = fs::metadata(executable).map_err(|_| {
                SystemdError::Invalid("statememoryd executable symlink target is inaccessible")
            })?;
            if !target_meta.is_file() {
                return Err(SystemdError::Invalid(
                    "statememoryd executable must resolve to a regular file",
                ));
            }
        } else if !meta.is_file() {
            return Err(SystemdError::Invalid(
                "statememoryd executable must be a regular file",
            ));
        }
    }

    let unit_dir = expand_user_path(unit_dir);
    validate_unit_dir_safe(&unit_dir)?;

    let paths = units
        .iter()
        .map(|(name, _)| unit_dir.join(name))
        .collect::<Vec<_>>();

    if dry_run {
        return Ok(SystemdInstallReport {
            files: paths,
            created: Vec::new(),
            updated: Vec::new(),
            unchanged: Vec::new(),
        });
    }

    fs::create_dir_all(&unit_dir)?;
    validate_unit_dir_safe(&unit_dir)?;

    let mut created = Vec::new();
    let mut updated = Vec::new();
    let mut unchanged = Vec::new();

    for ((_, content), path) in units.iter().zip(&paths) {
        let existed = match fs::symlink_metadata(path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(SystemdError::Invalid(
                        "systemd unit file path must not be a symlink",
                    ));
                }
                if !meta.file_type().is_file() {
                    return Err(SystemdError::Invalid(
                        "systemd unit file path must be a regular file",
                    ));
                }
                ensure_owned_by_current_user(
                    path,
                    "systemd unit file is not owned by the current user",
                )?;
                let existing = fs::read(path)?;
                if existing == content.as_bytes() {
                    unchanged.push(path.clone());
                    continue;
                }
                true
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
            Err(err) => return Err(SystemdError::Io(err)),
        };

        let mut temp = tempfile::NamedTempFile::new_in(&unit_dir)?;
        temp.write_all(content.as_bytes())?;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o644))?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|e| SystemdError::Io(e.error))?;

        if existed {
            updated.push(path.clone());
        } else {
            created.push(path.clone());
        }
    }

    #[cfg(unix)]
    {
        if let Ok(dir) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_RDONLY)
            .open(&unit_dir)
        {
            let _ = dir.sync_all();
        }
    }

    Ok(SystemdInstallReport {
        files: paths,
        created,
        updated,
        unchanged,
    })
}

pub fn remove_user_units(unit_dir: &Path, dry_run: bool) -> Result<Vec<PathBuf>, SystemdError> {
    let unit_dir = expand_user_path(unit_dir);
    validate_unit_dir_safe(&unit_dir)?;
    if !unit_dir.exists() {
        return Ok(Vec::new());
    }
    if is_symlink(&unit_dir)? {
        return Err(SystemdError::Invalid(
            "systemd unit_dir must not be a symlink",
        ));
    }

    let mut removed = Vec::new();
    for name in [OBSERVER_SERVICE_NAME, SCAN_SERVICE_NAME, SCAN_TIMER_NAME] {
        let path = unit_dir.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(SystemdError::Invalid(
                        "systemd unit file path must not be a symlink",
                    ));
                }
                if !meta.file_type().is_file() {
                    return Err(SystemdError::Invalid(
                        "systemd unit file path must be a regular file",
                    ));
                }
                ensure_owned_by_current_user(
                    &path,
                    "systemd unit file is not owned by the current user",
                )?;
                if !dry_run {
                    fs::remove_file(&path)?;
                }
                removed.push(path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(SystemdError::Io(err)),
        }
    }

    if !dry_run {
        #[cfg(unix)]
        if let Ok(dir) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_RDONLY)
            .open(&unit_dir)
        {
            let _ = dir.sync_all();
        }
    }

    Ok(removed)
}

fn quote_systemd_argument(value: &str) -> String {
    format!("\"{value}\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn units_use_rust_binary_and_never_enable_themselves() {
        let units =
            render_user_units(Path::new("/tmp/fixture-home/.local/bin/statememoryd"), 15).unwrap();
        let observer = &units[0].1;
        let scan = &units[1].1;
        let timer = &units[2].1;

        assert!(observer.contains("statememoryd\" observe"));
        assert!(observer.contains("UMask=0077"));
        assert!(observer.contains("Restart=on-failure"));
        assert!(scan.contains("statememoryd\" reconcile"));
        assert!(!scan.contains("statememoryd\" scan"));
        assert!(timer.contains("OnUnitInactiveSec=15min"));
        assert!(!observer.contains("systemctl"));
        assert!(!scan.contains("systemctl"));
        assert!(!timer.contains("systemctl"));

        for unit in [observer, scan, timer] {
            let lower = unit.to_ascii_lowercase();
            assert!(!lower.contains("bjarki"));
            assert!(!lower.contains("bjarki-context"));
        }
    }

    #[test]
    fn dry_run_returns_destinations_without_writing() {
        let root = tempdir().unwrap();
        let unit_dir = root.path().join("systemd/user");
        let paths =
            install_user_units(Path::new("/tmp/statememoryd"), &unit_dir, 15, true).unwrap();

        assert_eq!(paths.len(), 3);
        assert!(!unit_dir.exists());
    }

    #[test]
    fn install_writes_only_three_expected_user_units() {
        let root = tempdir().unwrap();
        let unit_dir = root.path().join("systemd/user");
        let paths =
            install_user_units(Path::new("/tmp/statememoryd"), &unit_dir, 10, false).unwrap();

        assert_eq!(paths.len(), 3);
        assert!(unit_dir.join(OBSERVER_SERVICE_NAME).exists());
        assert!(unit_dir.join(SCAN_SERVICE_NAME).exists());
        assert!(unit_dir.join(SCAN_TIMER_NAME).exists());
    }
}
