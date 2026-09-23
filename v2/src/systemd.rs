use crate::config::expand_user_path;
use std::fmt;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const OBSERVER_SERVICE_NAME: &str = "logiclab-statememory-observer.service";
pub const SCAN_SERVICE_NAME: &str = "logiclab-statememory-scan.service";
pub const SCAN_TIMER_NAME: &str = "logiclab-statememory-scan.timer";

#[derive(Debug)]
pub enum SystemdError {
    Io(std::io::Error),
    Invalid(&'static str),
}

impl fmt::Display for SystemdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for SystemdError {}

impl From<std::io::Error> for SystemdError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

pub fn default_unit_dir() -> PathBuf {
    expand_user_path(Path::new("~/.config/systemd/user"))
}

pub fn render_user_units(
    executable: &Path,
    interval_minutes: u32,
) -> Result<Vec<(String, String)>, SystemdError> {
    if interval_minutes == 0 {
        return Err(SystemdError::Invalid("interval_minutes must be at least 1"));
    }
    let executable = executable
        .to_str()
        .ok_or(SystemdError::Invalid("statememoryd path must be UTF-8"))?;
    if executable.contains('\n')
        || executable.contains('\r')
        || executable.contains(char::from(34))
        || executable.contains(char::from(92))
    {
        return Err(SystemdError::Invalid(
            "statememoryd path contains unsupported systemd quoting characters",
        ));
    }
    let executable = quote_systemd_argument(executable);

    let observer = format!(
        "[Unit]\nDescription=LogicLab StateMemory V2 resident observer\nStartLimitIntervalSec=60\nStartLimitBurst=5\n\n[Service]\nType=simple\nExecStart={executable} observe\nUMask=0077\nRestart=on-failure\nRestartSec=5\n\n[Install]\nWantedBy=default.target\n"
    );
    let scan = format!(
        "[Unit]\nDescription=LogicLab StateMemory V2 workstation reconciliation\n\n[Service]\nType=oneshot\nExecStart={executable} reconcile\nUMask=0077\n\n[Install]\nWantedBy=default.target\n"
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
    let units = render_user_units(executable, interval_minutes)?;
    let unit_dir = expand_user_path(unit_dir);
    let paths = units
        .iter()
        .map(|(name, _)| unit_dir.join(name))
        .collect::<Vec<_>>();

    if dry_run {
        return Ok(paths);
    }

    fs::create_dir_all(&unit_dir)?;
    for ((_, content), path) in units.iter().zip(&paths) {
        fs::write(path, content)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o644))?;
    }
    Ok(paths)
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
        let units = render_user_units(Path::new("/home/test/.local/bin/statememoryd"), 15).unwrap();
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
