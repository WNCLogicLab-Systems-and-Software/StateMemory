use crate::config::{
    assert_dev_isolation, default_config_path, expand_user_path, load_observer_config,
    privacy_disclosure_json, privacy_disclosure_summary, save_observer_config,
    unconsented_profiles, ConfigError, ObserverConfig, ProfileSelection,
};
use crate::control_server::send_control_command;
use crate::database_lock::acquire_maintenance_lock;
use crate::generated_cleanup::safe_purge_generated_directory;
use crate::generated_manifest::{
    validate_generated_root, GeneratedManifest, MANIFEST_FILENAME, MANIFEST_LOCK_FILENAME,
};
use crate::ipc::secure_runtime_directory;
use crate::profile::{Profile, DEFAULT_PROFILES};
use crate::storage::{
    ensure_owned_by_current_user, initialize_database, validate_no_symlink_ancestors, StorageError,
};
use crate::systemd::{
    default_unit_dir, install_user_units_with_config, remove_user_units, SystemdError,
    OBSERVER_SERVICE_NAME, SCAN_SERVICE_NAME, SCAN_TIMER_NAME,
};
use crate::v2_storage::initialize_v2_extension;
use crate::vault_provision::provision_vault;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

pub const DESTRUCTIVE_UNINSTALL_TOKEN: &str = "uninstall-purge-statememory";

static INSTALL_NONCE_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum InstallError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Config(ConfigError),
    Storage(StorageError),
    Systemd(SystemdError),
    Invalid(String),
}

impl fmt::Display for InstallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Config(error) => write!(formatter, "{error}"),
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Systemd(error) => write!(formatter, "{error}"),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for InstallError {}

impl From<std::io::Error> for InstallError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for InstallError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

impl From<ConfigError> for InstallError {
    fn from(value: ConfigError) -> Self {
        Self::Config(value)
    }
}

impl From<StorageError> for InstallError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<SystemdError> for InstallError {
    fn from(value: SystemdError) -> Self {
        Self::Systemd(value)
    }
}

#[doc(hidden)]
#[derive(Debug, Default, Clone, Copy)]
pub struct InstallFaultHooks {
    pub fail_mid_stage: bool,
    pub fail_post_publish_dir_sync: bool,
    pub fail_launcher_install: bool,
    pub fail_unit_write: bool,
    pub fail_verify_after_install: bool,
    pub fail_after_config_write: bool,
    pub fail_corrupt_rollback_before_recovery: bool,
    pub effective_uid_override: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct EnvironmentProbe {
    pub os: String,
    pub uid: u32,
    pub os_release_pretty: Option<String>,
    pub kernel_release: Option<String>,
    pub git_path: Option<PathBuf>,
    pub sqlite3_path: Option<PathBuf>,
    pub systemctl_path: Option<PathBuf>,
    pub obsidian_path: Option<PathBuf>,
    pub systemd_user_available: bool,
}

impl EnvironmentProbe {
    pub fn detect_local() -> Self {
        let fixture_root = env::var("STATEMEMORY_CORE_FIXTURE_ROOT")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);

        let os_release_path = fixture_root
            .as_ref()
            .map(|r| r.join("etc/os-release"))
            .unwrap_or_else(|| PathBuf::from("/etc/os-release"));
        let kernel_path = fixture_root
            .as_ref()
            .map(|r| r.join("proc/sys/kernel/osrelease"))
            .unwrap_or_else(|| PathBuf::from("/proc/sys/kernel/osrelease"));

        let os_release_pretty = parse_os_release_pretty(&os_release_path);
        let kernel_release = fs::read_to_string(kernel_path)
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        let git_path = find_executable_on_path("git");
        let sqlite3_path = find_executable_on_path("sqlite3");
        let systemctl_path = find_executable_on_path("systemctl");
        let obsidian_path = find_executable_on_path("obsidian");

        let systemd_user_available = if fixture_root.is_some() {
            false
        } else if let Some(ref systemctl) = systemctl_path {
            Command::new(systemctl)
                .args(["--user", "show-environment"])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        } else {
            false
        };

        #[cfg(unix)]
        let uid = unsafe { libc::geteuid() };
        #[cfg(not(unix))]
        let uid = 1000;

        Self {
            os: env::consts::OS.to_owned(),
            uid,
            os_release_pretty,
            kernel_release,
            git_path,
            sqlite3_path,
            systemctl_path,
            obsidian_path,
            systemd_user_available,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PreflightCheck {
    pub name: String,
    pub required: bool,
    pub status: String,
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PreflightOptions {
    pub prefix: Option<PathBuf>,
    pub config_path: Option<PathBuf>,
    pub unit_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct InstallOptions {
    pub source_binary: Option<PathBuf>,
    pub prefix: Option<PathBuf>,
    pub config_path: Option<PathBuf>,
    pub database_path: Option<PathBuf>,
    pub projects_root: Option<PathBuf>,
    pub vault_root: Option<PathBuf>,
    pub generated_root: Option<PathBuf>,
    pub unit_dir: Option<PathBuf>,
    pub interval_minutes: u32,
    pub requested_profiles: Option<Vec<Profile>>,
    pub enable_developer: bool,
    pub acknowledge_privacy: bool,
    pub no_obsidian: bool,
    pub no_systemd: bool,
    pub init_db: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SetupOptions {
    pub config_path: Option<PathBuf>,
    pub database_path: Option<PathBuf>,
    pub projects_root: Option<PathBuf>,
    pub vault_root: Option<PathBuf>,
    pub generated_root: Option<PathBuf>,
    pub requested_profiles: Option<Vec<Profile>>,
    pub enable_developer: bool,
    pub acknowledge_privacy: bool,
    pub no_obsidian: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceAction {
    Status,
    Enable,
    Disable,
    Start,
    Stop,
    Restart,
}

impl ServiceAction {
    pub fn parse(raw: &str) -> Result<Self, InstallError> {
        match raw {
            "status" => Ok(Self::Status),
            "enable" => Ok(Self::Enable),
            "disable" => Ok(Self::Disable),
            "start" => Ok(Self::Start),
            "stop" => Ok(Self::Stop),
            "restart" => Ok(Self::Restart),
            other => Err(InstallError::Invalid(format!(
                "unsupported service action '{other}'; expected one of: status, enable, disable, start, stop, restart"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Enable => "enable",
            Self::Disable => "disable",
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ServiceOptions {
    pub unit_dir: Option<PathBuf>,
    pub runtime_dir: Option<PathBuf>,
    pub config_path: Option<PathBuf>,
    pub systemctl_path: Option<PathBuf>,
    pub dry_run: bool,
    pub effective_uid_override: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct UninstallOptions {
    pub prefix: Option<PathBuf>,
    pub config_path: Option<PathBuf>,
    pub database_path: Option<PathBuf>,
    pub generated_root: Option<PathBuf>,
    pub unit_dir: Option<PathBuf>,
    pub purge_data: bool,
    pub remove_config: bool,
    pub confirm_destructive: Option<String>,
    pub dry_run: bool,
    pub effective_uid_override: Option<u32>,
}

const MANAGED_UNIT_NAMES: [&str; 3] = [OBSERVER_SERVICE_NAME, SCAN_SERVICE_NAME, SCAN_TIMER_NAME];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RollbackManifest {
    schema_version: u32,
    created_at: String,
    previous_binary_sha256: String,
    new_binary_sha256: String,
    backed_up_units: BTreeMap<String, String>,
    #[serde(default)]
    absent_units: Vec<String>,
    #[serde(default)]
    units_tracked: bool,
}

pub fn default_prefix() -> PathBuf {
    if let Some(raw) = env::var("STATEMEMORY_PREFIX")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
    {
        return expand_user_path(Path::new(&raw));
    }
    let home = env::var("HOME")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/".to_owned());
    PathBuf::from(home).join(".local")
}

pub fn installed_binary_path(prefix: &Path) -> PathBuf {
    prefix
        .join("libexec")
        .join("logiclab-statememory")
        .join("statememoryd")
}

pub fn launcher_symlink_path(prefix: &Path) -> PathBuf {
    prefix.join("bin").join("statememoryd")
}

fn rollback_dir_path(prefix: &Path) -> PathBuf {
    prefix
        .join("libexec")
        .join("logiclab-statememory")
        .join(".rollback")
}

fn current_utc_stamp() -> String {
    let now: DateTime<Utc> = SystemTime::now().into();
    now.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn effective_uid(override_uid: Option<u32>) -> u32 {
    #[cfg(unix)]
    let real_uid = unsafe { libc::geteuid() };
    #[cfg(not(unix))]
    let real_uid = 1000;
    override_uid.unwrap_or(real_uid)
}

fn ensure_non_root(uid: u32, operation: &str) -> Result<(), InstallError> {
    if uid == 0 {
        return Err(InstallError::Invalid(format!(
            "StateMemory {operation} refuses root (UID 0): run as an ordinary non-root user without sudo"
        )));
    }
    Ok(())
}

fn validate_no_parent_traversal(path: &Path, label: &str) -> Result<(), InstallError> {
    if path.as_os_str().is_empty() {
        return Err(InstallError::Invalid(format!(
            "{label} path must not be empty"
        )));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(InstallError::Invalid(format!(
            "{label} path must not contain '..' traversal segments"
        )));
    }
    Ok(())
}

fn validate_safe_target_dir_or_absent(path: &Path, label: &str) -> Result<(), InstallError> {
    validate_no_parent_traversal(path, label)?;
    assert_dev_isolation(path)?;
    validate_no_symlink_ancestors(path)?;
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(InstallError::Invalid(format!(
                    "{label} directory '{}' must not be a symlink",
                    path.display()
                )));
            }
            if !meta.is_dir() {
                return Err(InstallError::Invalid(format!(
                    "{label} '{}' must be a directory",
                    path.display()
                )));
            }
            ensure_owned_by_current_user(
                path,
                "target directory is not owned by the current user",
            )?;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(InstallError::Io(err)),
    }
    Ok(())
}

fn validate_safe_file_or_absent(path: &Path, label: &str) -> Result<(), InstallError> {
    validate_no_parent_traversal(path, label)?;
    assert_dev_isolation(path)?;
    validate_no_symlink_ancestors(path)?;
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(InstallError::Invalid(format!(
                    "{label} file '{}' must not be a symlink",
                    path.display()
                )));
            }
            if !meta.file_type().is_file() {
                return Err(InstallError::Invalid(format!(
                    "{label} '{}' must be a regular file",
                    path.display()
                )));
            }
            ensure_owned_by_current_user(path, "target file is not owned by the current user")?;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(InstallError::Io(err)),
    }
    Ok(())
}

fn ensure_private_dir(path: &Path) -> Result<(), InstallError> {
    validate_safe_target_dir_or_absent(path, "private directory")?;
    fs::create_dir_all(path)?;
    validate_safe_target_dir_or_absent(path, "private directory")?;
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn sync_dir_nofollow(dir: &Path) -> Result<(), InstallError> {
    #[cfg(unix)]
    {
        let fd = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_RDONLY)
            .open(dir)?;
        fd.sync_all()?;
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, InstallError> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(libc::O_NOFOLLOW);
    let mut file = opts.open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn smoke_verify_binary(binary: &Path) -> Result<(), InstallError> {
    let output = Command::new(binary).arg("version").output().map_err(|e| {
        InstallError::Invalid(format!("failed to execute '{}': {e}", binary.display()))
    })?;
    if !output.status.success() {
        return Err(InstallError::Invalid(format!(
            "binary '{}' failed version check with exit code {:?}",
            binary.display(),
            output.status.code()
        )));
    }
    let parsed: Value = serde_json::from_slice(&output.stdout).map_err(|e| {
        InstallError::Invalid(format!(
            "binary '{}' returned invalid JSON from 'version': {e}",
            binary.display()
        ))
    })?;
    if parsed.get("daemon").and_then(Value::as_str) != Some("statememoryd") {
        return Err(InstallError::Invalid(format!(
            "binary '{}' did not identify itself as statememoryd",
            binary.display()
        )));
    }
    Ok(())
}

fn parse_os_release_pretty(path: &Path) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    for prefix in ["PRETTY_NAME=", "NAME="] {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix(prefix) {
                let trimmed = rest.trim().trim_matches('"').trim_matches('\'');
                if !trimmed.is_empty() {
                    return Some(trimmed.to_owned());
                }
            }
        }
    }
    None
}

fn find_executable_on_path(binary: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if let Ok(meta) = fs::metadata(&candidate) {
            if meta.is_file() && (meta.permissions().mode() & 0o111) != 0 {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn check_environment(options: &PreflightOptions) -> Result<Value, InstallError> {
    let probe = EnvironmentProbe::detect_local();
    check_environment_with_probe(options, &probe)
}

pub fn check_environment_with_probe(
    options: &PreflightOptions,
    probe: &EnvironmentProbe,
) -> Result<Value, InstallError> {
    let prefix = options
        .prefix
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_prefix);
    let config_path = options
        .config_path
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_config_path);
    let unit_dir = options
        .unit_dir
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_unit_dir);

    let mut checks = Vec::new();
    let is_linux = probe.os == "linux";
    checks.push(PreflightCheck {
        name: "operating_system".to_owned(),
        required: true,
        status: if is_linux { "ok" } else { "error" }.to_owned(),
        details: probe
            .os_release_pretty
            .clone()
            .unwrap_or_else(|| probe.os.clone()),
    });

    let non_root = probe.uid != 0;
    checks.push(PreflightCheck {
        name: "non_root_user".to_owned(),
        required: true,
        status: if non_root { "ok" } else { "error" }.to_owned(),
        details: if non_root {
            format!("running as non-root UID {}", probe.uid)
        } else {
            "running as root (UID 0) is unsupported".to_owned()
        },
    });

    let has_git = probe.git_path.is_some();
    checks.push(PreflightCheck {
        name: "git".to_owned(),
        required: true,
        status: if has_git { "ok" } else { "error" }.to_owned(),
        details: probe
            .git_path
            .as_ref()
            .map(|p| format!("found at {}", p.display()))
            .unwrap_or_else(|| {
                "git not found on PATH; install git before Developer Edition scans".to_owned()
            }),
    });

    checks.push(PreflightCheck {
        name: "sqlite3_cli".to_owned(),
        required: false,
        status: if probe.sqlite3_path.is_some() {
            "ok"
        } else {
            "warning"
        }
        .to_owned(),
        details: probe
            .sqlite3_path
            .as_ref()
            .map(|p| format!("found at {}", p.display()))
            .unwrap_or_else(|| {
                "optional CLI missing (SQLite engine is embedded in statememoryd)".to_owned()
            }),
    });

    let systemd_status = if probe.systemd_user_available {
        "ok"
    } else {
        "warning"
    };
    checks.push(PreflightCheck {
        name: "systemd_user_manager".to_owned(),
        required: false,
        status: systemd_status.to_owned(),
        details: if probe.systemd_user_available {
            "user systemd session reachable".to_owned()
        } else {
            "user systemd bus unavailable or absent; standalone 'statememoryd observe' and 'statememoryd reconcile' remain supported".to_owned()
        },
    });

    checks.push(PreflightCheck {
        name: "obsidian_cli".to_owned(),
        required: false,
        status: if probe.obsidian_path.is_some() {
            "ok"
        } else {
            "info"
        }
        .to_owned(),
        details: probe
            .obsidian_path
            .as_ref()
            .map(|p| format!("found at {}", p.display()))
            .unwrap_or_else(|| {
                "Obsidian optional; standalone Markdown generation works with --no-obsidian"
                    .to_owned()
            }),
    });

    let paths_safe = validate_safe_target_dir_or_absent(&prefix, "prefix").is_ok()
        && validate_safe_file_or_absent(&config_path, "config").is_ok()
        && validate_safe_target_dir_or_absent(&unit_dir, "unit_dir").is_ok();
    checks.push(PreflightCheck {
        name: "install_paths".to_owned(),
        required: true,
        status: if paths_safe { "ok" } else { "error" }.to_owned(),
        details: if paths_safe {
            "target prefix, config, and unit directory pass isolation and symlink checks".to_owned()
        } else {
            "one or more install target paths failed isolation or symlink safety checks".to_owned()
        },
    });

    let support_status = if !non_root {
        "unsupported_root"
    } else if !is_linux || !has_git || !paths_safe {
        "unsupported_environment"
    } else if probe.systemd_user_available {
        "supported_linux_systemd"
    } else {
        "supported_linux_standalone"
    };

    let mut recovery_steps = Vec::new();
    if !non_root {
        recovery_steps.push(
            "Switch to an ordinary non-root developer user and re-run without sudo.".to_owned(),
        );
    }
    if !is_linux {
        recovery_steps
            .push("StateMemory Developer Edition targets Linux user environments.".to_owned());
    }
    if !has_git {
        recovery_steps.push(
            "Install git (e.g. via your distribution package manager) and ensure it is on PATH."
                .to_owned(),
        );
    }
    if !paths_safe {
        recovery_steps.push("Use non-symlink local directories owned by the current user (avoid protected production paths when STATEMEMORY_DEV=1).".to_owned());
    }

    Ok(json!({
        "support_status": support_status,
        "os": probe.os,
        "distro": probe.os_release_pretty,
        "kernel": probe.kernel_release,
        "non_root": non_root,
        "systemd_user_available": probe.systemd_user_available,
        "obsidian_detected": probe.obsidian_path.is_some(),
        "prefix": prefix.to_string_lossy(),
        "config_path": config_path.to_string_lossy(),
        "unit_dir": unit_dir.to_string_lossy(),
        "checks": checks,
        "recovery_steps": recovery_steps,
    }))
}

pub fn privacy_info(
    config_path: Option<&Path>,
    profile_override: Option<Vec<Profile>>,
) -> Result<Value, InstallError> {
    let mut config = load_observer_config(config_path, None, None, None, None)?;
    if let Some(profiles) = profile_override {
        config.set_explicit_profiles(profiles);
    }
    let unconsented = unconsented_profiles(&config)
        .into_iter()
        .map(|p| p.as_str().to_owned())
        .collect::<Vec<_>>();
    Ok(json!({
        "default_profiles": DEFAULT_PROFILES.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
        "first_run_notice_acknowledged": config.first_run_notice_acknowledged,
        "unconsented_profiles": unconsented,
        "disclosure": privacy_disclosure_json(&config),
        "summary": privacy_disclosure_summary(&config),
    }))
}

fn compute_target_profiles(
    existing: &ObserverConfig,
    requested: Option<Vec<Profile>>,
    enable_developer: bool,
) -> Option<Vec<Profile>> {
    if let Some(mut list) = requested {
        if enable_developer && !list.contains(&Profile::Developer) {
            list.push(Profile::Developer);
        }
        return Some(list);
    }
    if enable_developer {
        let mut list = existing.profiles.clone();
        if !list.contains(&Profile::Core) {
            list.push(Profile::Core);
        }
        if !list.contains(&Profile::Developer) {
            list.push(Profile::Developer);
        }
        return Some(list);
    }
    None
}

fn apply_consent_for_write(
    cfg: &mut ObserverConfig,
    acknowledge_privacy: bool,
) -> Result<(), InstallError> {
    if acknowledge_privacy {
        cfg.first_run_notice_acknowledged = true;
        let mut consented = cfg.consented_profiles.clone().unwrap_or_default();
        for p in &cfg.profiles {
            if !consented.contains(p) {
                consented.push(*p);
            }
        }
        cfg.consented_profiles = Some(consented);
        cfg.refresh_policy_revision();
        return Ok(());
    }
    if !cfg.profiles.is_empty() && !unconsented_profiles(cfg).is_empty() {
        let disclosure = privacy_disclosure_summary(cfg);
        let missing = unconsented_profiles(cfg)
            .into_iter()
            .map(|p| p.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(InstallError::Invalid(format!(
            "Explicit privacy consent is required before enabling [{missing}]. Re-run with --acknowledge-privacy after reviewing privacy disclosure. {disclosure}"
        )));
    }
    Ok(())
}

fn validate_config_and_storage_paths(
    cfg: &ObserverConfig,
    config_path: &Path,
) -> Result<(), InstallError> {
    validate_safe_file_or_absent(config_path, "config")?;
    validate_safe_file_or_absent(&cfg.database_path, "database")?;
    validate_safe_target_dir_or_absent(&cfg.projects_root, "projects_root")?;
    validate_safe_target_dir_or_absent(&cfg.generated_root, "generated_root")?;
    validate_safe_file_or_absent(&cfg.project_metadata_path, "project_metadata")?;
    Ok(())
}

fn save_private_config(config_path: &Path, cfg: &ObserverConfig) -> Result<(), InstallError> {
    if let Some(parent) = config_path.parent() {
        if !parent.as_os_str().is_empty() {
            ensure_private_dir(parent)?;
        }
    }
    save_observer_config(config_path, cfg)?;
    #[cfg(unix)]
    fs::set_permissions(config_path, fs::Permissions::from_mode(0o600))?;
    if let Some(parent) = config_path.parent() {
        if !parent.as_os_str().is_empty() {
            sync_dir_nofollow(parent)?;
        }
    }
    Ok(())
}

fn cleanup_stale_install_stages(libexec_dir: &Path) -> Result<(), InstallError> {
    if !libexec_dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(libexec_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with(".statememory-install-stage-") {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        ensure_owned_by_current_user(
            &path,
            "stale install stage directory is not owned by current user",
        )?;
        let _ = fs::remove_dir_all(&path);
    }
    Ok(())
}

fn check_launcher_symlink_writable(
    launcher: &Path,
    installed_bin: &Path,
) -> Result<bool, InstallError> {
    validate_no_parent_traversal(launcher, "launcher")?;
    assert_dev_isolation(launcher)?;
    validate_no_symlink_ancestors(launcher)?;
    if let Some(bin_dir) = launcher.parent() {
        if !bin_dir.as_os_str().is_empty() {
            validate_safe_target_dir_or_absent(bin_dir, "launcher bin directory")?;
        }
    }
    match fs::symlink_metadata(launcher) {
        Ok(meta) => {
            if !meta.file_type().is_symlink() {
                return Err(InstallError::Invalid(format!(
                    "refusing to overwrite foreign non-symlink file at launcher path '{}'",
                    launcher.display()
                )));
            }
            ensure_owned_by_current_user(
                launcher,
                "launcher symlink is not owned by current user",
            )?;
            let target = fs::read_link(launcher)?;
            let expected_rel = Path::new("../libexec/logiclab-statememory/statememoryd");
            if target != expected_rel && target != installed_bin {
                return Err(InstallError::Invalid(format!(
                    "refusing to overwrite foreign symlink at launcher path '{}' pointing to '{}'",
                    launcher.display(),
                    target.display()
                )));
            }
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(InstallError::Io(err)),
    }
}

fn atomic_install_launcher_symlink(launcher: &Path) -> Result<(), InstallError> {
    let bin_dir = launcher.parent().ok_or_else(|| {
        InstallError::Invalid("launcher path must have a parent directory".to_owned())
    })?;
    fs::create_dir_all(bin_dir)?;
    validate_safe_target_dir_or_absent(bin_dir, "launcher bin directory")?;
    let seq = INSTALL_NONCE_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = bin_dir.join(format!(
        ".statememory-launcher-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_file(&temp);
    std::os::unix::fs::symlink("../libexec/logiclab-statememory/statememoryd", &temp)?;
    fs::rename(&temp, launcher)?;
    sync_dir_nofollow(bin_dir)?;
    Ok(())
}

fn read_file_nofollow(path: &Path, label: &str) -> Result<Vec<u8>, InstallError> {
    validate_safe_file_or_absent(path, label)?;
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(libc::O_NOFOLLOW);
    let mut file = opts.open(path)?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    Ok(buf)
}

fn atomic_write_file(
    path: &Path,
    bytes: &[u8],
    mode: u32,
    label: &str,
) -> Result<(), InstallError> {
    validate_safe_file_or_absent(path, label)?;
    let parent = path.parent().ok_or_else(|| {
        InstallError::Invalid(format!(
            "{label} '{}' must have a parent directory",
            path.display()
        ))
    })?;
    if !parent.as_os_str().is_empty() {
        validate_safe_target_dir_or_absent(parent, label)?;
    }
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    #[cfg(unix)]
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(mode))?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| InstallError::Io(e.error))?;
    if !parent.as_os_str().is_empty() {
        sync_dir_nofollow(parent)?;
    }
    Ok(())
}

fn remove_owned_regular_file_if_present(path: &Path, label: &str) -> Result<bool, InstallError> {
    validate_safe_file_or_absent(path, label)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(InstallError::Io(err)),
    }
}

fn capture_unit_snapshot(
    unit_dir: &Path,
) -> Result<BTreeMap<String, Option<Vec<u8>>>, InstallError> {
    validate_safe_target_dir_or_absent(unit_dir, "unit_dir")?;
    let mut snapshot = BTreeMap::new();
    for unit_name in MANAGED_UNIT_NAMES {
        let unit_path = unit_dir.join(unit_name);
        validate_safe_file_or_absent(&unit_path, "existing systemd unit")?;
        if fs::symlink_metadata(&unit_path).is_ok() {
            snapshot.insert(
                unit_name.to_owned(),
                Some(read_file_nofollow(&unit_path, "existing systemd unit")?),
            );
        } else {
            snapshot.insert(unit_name.to_owned(), None);
        }
    }
    Ok(snapshot)
}

fn restore_unit_snapshot(
    unit_dir: &Path,
    snapshot: &BTreeMap<String, Option<Vec<u8>>>,
) -> Result<(), InstallError> {
    validate_safe_target_dir_or_absent(unit_dir, "unit_dir")?;
    for unit_name in snapshot.keys() {
        validate_safe_file_or_absent(&unit_dir.join(unit_name), "target unit")?;
    }
    if snapshot.values().any(Option::is_some) && !unit_dir.exists() {
        fs::create_dir_all(unit_dir)?;
        validate_safe_target_dir_or_absent(unit_dir, "unit_dir")?;
    }
    for (unit_name, prior) in snapshot {
        let dst = unit_dir.join(unit_name);
        match prior {
            Some(bytes) => {
                let identical = match fs::symlink_metadata(&dst) {
                    Ok(_) => read_file_nofollow(&dst, "target unit")? == *bytes,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
                    Err(err) => return Err(InstallError::Io(err)),
                };
                if !identical {
                    atomic_write_file(&dst, bytes, 0o644, "restored systemd unit")?;
                }
            }
            None => {
                remove_owned_regular_file_if_present(&dst, "newly created systemd unit")?;
            }
        }
    }
    if unit_dir.is_dir() {
        sync_dir_nofollow(unit_dir)?;
    }
    Ok(())
}

fn write_rollback_snapshot(
    prefix: &Path,
    unit_dir: &Path,
    existing_bin: &Path,
    prev_sha: &str,
    new_sha: &str,
    snapshot_units: bool,
) -> Result<(), InstallError> {
    let unit_snapshot = if snapshot_units {
        Some(capture_unit_snapshot(unit_dir)?)
    } else {
        None
    };

    let rb_dir = rollback_dir_path(prefix);
    ensure_private_dir(&rb_dir)?;
    let rb_units_dir = rb_dir.join("units");
    ensure_private_dir(&rb_units_dir)?;

    let rb_bin = rb_dir.join("previous-statememoryd");
    validate_safe_file_or_absent(&rb_bin, "rollback binary")?;
    {
        let mut src_opts = OpenOptions::new();
        src_opts.read(true);
        #[cfg(unix)]
        src_opts.custom_flags(libc::O_NOFOLLOW);
        let mut src = src_opts.open(existing_bin)?;

        let mut temp_bin = tempfile::NamedTempFile::new_in(&rb_dir)?;
        std::io::copy(&mut src, temp_bin.as_file_mut())?;
        #[cfg(unix)]
        fs::set_permissions(temp_bin.path(), fs::Permissions::from_mode(0o700))?;
        temp_bin.as_file().sync_all()?;
        validate_safe_file_or_absent(&rb_bin, "rollback binary")?;
        temp_bin
            .persist(&rb_bin)
            .map_err(|e| InstallError::Io(e.error))?;
    }

    let mut backed_up_units = BTreeMap::new();
    let mut absent_units = Vec::new();
    if let Some(ref snapshot) = unit_snapshot {
        for (unit_name, prior) in snapshot {
            let dst_unit = rb_units_dir.join(unit_name);
            match prior {
                Some(bytes) => {
                    atomic_write_file(&dst_unit, bytes, 0o600, "rollback unit backup")?;
                    let mut h = Sha256::new();
                    h.update(bytes);
                    backed_up_units.insert(unit_name.clone(), format!("{:x}", h.finalize()));
                }
                None => {
                    remove_owned_regular_file_if_present(&dst_unit, "stale rollback unit backup")?;
                    absent_units.push(unit_name.clone());
                }
            }
        }
        sync_dir_nofollow(&rb_units_dir)?;
    } else {
        for unit_name in MANAGED_UNIT_NAMES {
            let dst_unit = rb_units_dir.join(unit_name);
            remove_owned_regular_file_if_present(&dst_unit, "stale rollback unit backup")?;
        }
    }

    let manifest = RollbackManifest {
        schema_version: 1,
        created_at: current_utc_stamp(),
        previous_binary_sha256: prev_sha.to_owned(),
        new_binary_sha256: new_sha.to_owned(),
        backed_up_units,
        absent_units,
        units_tracked: snapshot_units,
    };
    let mut manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    manifest_bytes.push(b'\n');
    let manifest_path = rb_dir.join("rollback-manifest.json");
    atomic_write_file(&manifest_path, &manifest_bytes, 0o600, "rollback manifest")?;
    sync_dir_nofollow(&rb_dir)?;
    Ok(())
}

fn rollback_statememory_internal(prefix: &Path, unit_dir: &Path) -> Result<Value, InstallError> {
    let rb_dir = rollback_dir_path(prefix);
    validate_safe_target_dir_or_absent(&rb_dir, "rollback directory")?;
    let manifest_path = rb_dir.join("rollback-manifest.json");
    let rb_bin = rb_dir.join("previous-statememoryd");
    validate_safe_file_or_absent(&manifest_path, "rollback manifest")?;
    validate_safe_file_or_absent(&rb_bin, "rollback binary")?;
    if !manifest_path.is_file() || !rb_bin.is_file() {
        return Err(InstallError::Invalid(
            "no rollback snapshot is available at this prefix; reinstall from a verified binary instead".to_owned(),
        ));
    }

    let manifest: RollbackManifest =
        serde_json::from_slice(&read_file_nofollow(&manifest_path, "rollback manifest")?)?;
    if manifest.schema_version != 1 {
        return Err(InstallError::Invalid(format!(
            "unsupported rollback manifest schema_version {}",
            manifest.schema_version
        )));
    }
    let observed_rb_sha = sha256_file(&rb_bin)?;
    if observed_rb_sha != manifest.previous_binary_sha256 {
        return Err(InstallError::Invalid(
            "rollback binary digest mismatch; refusing corrupted rollback".to_owned(),
        ));
    }

    let mut seen_units = std::collections::BTreeSet::new();
    for unit_name in manifest.backed_up_units.keys() {
        if !MANAGED_UNIT_NAMES.contains(&unit_name.as_str()) {
            return Err(InstallError::Invalid(format!(
                "rollback manifest contains unsupported unit name '{unit_name}'"
            )));
        }
        seen_units.insert(unit_name.as_str());
    }
    for unit_name in &manifest.absent_units {
        if !MANAGED_UNIT_NAMES.contains(&unit_name.as_str()) {
            return Err(InstallError::Invalid(format!(
                "rollback manifest contains unsupported absent unit name '{unit_name}'"
            )));
        }
        if !seen_units.insert(unit_name.as_str()) {
            return Err(InstallError::Invalid(format!(
                "rollback manifest lists '{unit_name}' multiple times or across backed-up and absent sets"
            )));
        }
    }

    let should_restore_units = manifest.units_tracked
        || !manifest.backed_up_units.is_empty()
        || !manifest.absent_units.is_empty();
    let mut verified_units: Vec<(String, Vec<u8>)> = Vec::new();
    if should_restore_units {
        let rb_units_dir = rb_dir.join("units");
        validate_safe_target_dir_or_absent(&rb_units_dir, "rollback units directory")?;
        validate_safe_target_dir_or_absent(unit_dir, "unit_dir")?;
        for (unit_name, expected_sha) in &manifest.backed_up_units {
            let src_unit = rb_units_dir.join(unit_name);
            validate_safe_file_or_absent(&src_unit, "rollback unit")?;
            if !src_unit.is_file() {
                return Err(InstallError::Invalid(format!(
                    "rollback unit '{}' is missing; refusing incomplete rollback",
                    src_unit.display()
                )));
            }
            let bytes = read_file_nofollow(&src_unit, "rollback unit")?;
            let mut h = Sha256::new();
            h.update(&bytes);
            let actual_sha = format!("{:x}", h.finalize());
            if &actual_sha != expected_sha {
                return Err(InstallError::Invalid(format!(
                    "rollback unit '{unit_name}' digest mismatch; refusing corrupted rollback"
                )));
            }
            validate_safe_file_or_absent(&unit_dir.join(unit_name), "target unit")?;
            verified_units.push((unit_name.clone(), bytes));
        }
        for unit_name in &manifest.absent_units {
            validate_safe_file_or_absent(&unit_dir.join(unit_name), "target unit")?;
        }
    }

    let installed_bin = installed_binary_path(prefix);
    let libexec_dir = installed_bin.parent().unwrap();
    validate_safe_file_or_absent(&installed_bin, "installed binary")?;
    ensure_private_dir(libexec_dir)?;

    let stage_dir = tempfile::Builder::new()
        .prefix(".statememory-install-stage-")
        .tempdir_in(libexec_dir)?;
    #[cfg(unix)]
    fs::set_permissions(stage_dir.path(), fs::Permissions::from_mode(0o700))?;
    let staged_rb = stage_dir.path().join("statememoryd");
    {
        let mut src_opts = OpenOptions::new();
        src_opts.read(true);
        #[cfg(unix)]
        src_opts.custom_flags(libc::O_NOFOLLOW);
        let mut src = src_opts.open(&rb_bin)?;
        let mut dst = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&staged_rb)?;
        std::io::copy(&mut src, &mut dst)?;
        #[cfg(unix)]
        fs::set_permissions(&staged_rb, fs::Permissions::from_mode(0o700))?;
        dst.sync_all()?;
    }
    smoke_verify_binary(&staged_rb)?;

    // All Phase 1 validations and staged smoke verification succeeded; commit rollback changes.
    fs::rename(&staged_rb, &installed_bin)?;
    sync_dir_nofollow(libexec_dir)?;
    let _ = stage_dir.close();

    smoke_verify_binary(&installed_bin)?;

    let mut restored_units = Vec::new();
    let mut removed_units = Vec::new();
    if should_restore_units {
        if !verified_units.is_empty() && !unit_dir.exists() {
            fs::create_dir_all(unit_dir)?;
            validate_safe_target_dir_or_absent(unit_dir, "unit_dir")?;
        }
        for (unit_name, bytes) in verified_units {
            let dst_unit = unit_dir.join(&unit_name);
            atomic_write_file(&dst_unit, &bytes, 0o644, "target unit")?;
            restored_units.push(dst_unit.to_string_lossy().into_owned());
        }
        for unit_name in &manifest.absent_units {
            let dst_unit = unit_dir.join(unit_name);
            if remove_owned_regular_file_if_present(&dst_unit, "target unit")? {
                removed_units.push(dst_unit.to_string_lossy().into_owned());
            }
        }
        if unit_dir.is_dir() {
            sync_dir_nofollow(unit_dir)?;
        }
    }

    Ok(json!({
        "status": "rolled_back",
        "prefix": prefix.to_string_lossy(),
        "binary": installed_bin.to_string_lossy(),
        "restored_sha256": manifest.previous_binary_sha256,
        "restored_units": restored_units,
        "removed_units": removed_units,
        "history_preserved": true,
        "config_preserved": true,
    }))
}

pub fn rollback_statememory(
    prefix: Option<&Path>,
    unit_dir: Option<&Path>,
    effective_uid_override: Option<u32>,
) -> Result<Value, InstallError> {
    ensure_non_root(effective_uid(effective_uid_override), "rollback")?;
    let resolved_prefix = prefix.map(expand_user_path).unwrap_or_else(default_prefix);
    let resolved_units = unit_dir
        .map(expand_user_path)
        .unwrap_or_else(default_unit_dir);
    validate_safe_target_dir_or_absent(&resolved_prefix, "prefix")?;
    validate_safe_target_dir_or_absent(&resolved_units, "unit_dir")?;
    rollback_statememory_internal(&resolved_prefix, &resolved_units)
}

pub fn install_statememory(options: &InstallOptions) -> Result<Value, InstallError> {
    install_statememory_with_hooks(options, InstallFaultHooks::default())
}

#[doc(hidden)]
pub fn install_statememory_with_hooks(
    options: &InstallOptions,
    hooks: InstallFaultHooks,
) -> Result<Value, InstallError> {
    ensure_non_root(effective_uid(hooks.effective_uid_override), "install")?;

    let prefix = options
        .prefix
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_prefix);
    let config_path = options
        .config_path
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_config_path);
    let unit_dir = options
        .unit_dir
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_unit_dir);
    let interval_minutes = if options.interval_minutes == 0 {
        15
    } else {
        options.interval_minutes
    };

    validate_safe_target_dir_or_absent(&prefix, "prefix")?;
    let libexec_base = prefix.join("libexec");
    let libexec_dir = libexec_base.join("logiclab-statememory");
    let installed_bin = installed_binary_path(&prefix);
    let launcher_path = launcher_symlink_path(&prefix);

    validate_safe_target_dir_or_absent(&libexec_base, "libexec directory")?;
    validate_safe_target_dir_or_absent(&libexec_dir, "libexec package directory")?;
    validate_safe_file_or_absent(&installed_bin, "installed binary")?;
    let launcher_preexisted = check_launcher_symlink_writable(&launcher_path, &installed_bin)?;
    if !options.no_systemd {
        validate_safe_target_dir_or_absent(&unit_dir, "unit_dir")?;
    }

    let source_binary = match options.source_binary.as_deref() {
        Some(path) => expand_user_path(path),
        None => env::current_exe()?,
    };
    validate_no_parent_traversal(&source_binary, "source_binary")?;
    if !source_binary.is_file() {
        return Err(InstallError::Invalid(format!(
            "source binary '{}' does not exist or is not a regular file",
            source_binary.display()
        )));
    }

    let config_preexisted = config_path.exists();
    validate_safe_file_or_absent(&config_path, "config")?;
    let vault_generated_override = options.vault_root.as_ref().map(|v| v.join("Generated"));
    let generated_override = options
        .generated_root
        .as_deref()
        .map(expand_user_path)
        .or(vault_generated_override);

    let mut cfg = load_observer_config(
        Some(&config_path),
        options.database_path.as_deref(),
        options.projects_root.as_deref(),
        generated_override.as_deref(),
        None,
    )?;

    let explicit_config_change = !config_preexisted
        || options.database_path.is_some()
        || options.projects_root.is_some()
        || generated_override.is_some()
        || options.requested_profiles.is_some()
        || options.enable_developer
        || options.acknowledge_privacy;

    if let Some(new_profiles) = compute_target_profiles(
        &cfg,
        options.requested_profiles.clone(),
        options.enable_developer,
    ) {
        cfg.set_explicit_profiles(new_profiles);
    } else if !config_preexisted {
        // Explicit Core-only default on fresh install without granting implicit non-core consent.
        cfg.profile_selection = ProfileSelection::Explicit(DEFAULT_PROFILES.to_vec());
        cfg.profiles = DEFAULT_PROFILES.to_vec();
        cfg.refresh_policy_revision();
    }

    if !config_preexisted && !options.enable_developer && options.requested_profiles.is_none() {
        if options.acknowledge_privacy {
            apply_consent_for_write(&mut cfg, true)?;
        }
    } else if options.requested_profiles.is_some()
        || options.enable_developer
        || options.acknowledge_privacy
    {
        apply_consent_for_write(&mut cfg, options.acknowledge_privacy)?;
    }

    validate_config_and_storage_paths(&cfg, &config_path)?;
    if let Some(ref vault) = options.vault_root {
        let expanded_vault = expand_user_path(vault);
        validate_safe_target_dir_or_absent(&expanded_vault, "vault")?;
    }

    let planned_units = if options.no_systemd {
        Vec::new()
    } else {
        install_user_units_with_config(
            &installed_bin,
            &unit_dir,
            interval_minutes,
            Some(&config_path),
            true,
        )?
        .files
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
    };

    let prior_config_bytes = if config_preexisted {
        Some(read_file_nofollow(&config_path, "config")?)
    } else {
        None
    };

    let pre_tx_units = if options.no_systemd {
        None
    } else {
        Some(capture_unit_snapshot(&unit_dir)?)
    };

    if options.dry_run {
        return Ok(json!({
            "status": "dry_run",
            "dry_run": true,
            "prefix": prefix.to_string_lossy(),
            "binary": installed_bin.to_string_lossy(),
            "launcher": launcher_path.to_string_lossy(),
            "config_path": config_path.to_string_lossy(),
            "database_path": cfg.database_path.to_string_lossy(),
            "projects_root": cfg.projects_root.to_string_lossy(),
            "generated_root": cfg.generated_root.to_string_lossy(),
            "unit_files": planned_units,
            "enabled": false,
            "started": false,
            "profiles": cfg.profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
            "first_run_notice_acknowledged": cfg.first_run_notice_acknowledged,
        }));
    }

    ensure_private_dir(&prefix)?;
    ensure_private_dir(&libexec_base)?;
    ensure_private_dir(&libexec_dir)?;
    cleanup_stale_install_stages(&libexec_dir)?;

    let stage_dir = tempfile::Builder::new()
        .prefix(".statememory-install-stage-")
        .tempdir_in(&libexec_dir)?;
    #[cfg(unix)]
    fs::set_permissions(stage_dir.path(), fs::Permissions::from_mode(0o700))?;
    let staged_bin = stage_dir.path().join("statememoryd");
    fs::copy(&source_binary, &staged_bin)?;
    #[cfg(unix)]
    fs::set_permissions(&staged_bin, fs::Permissions::from_mode(0o700))?;
    {
        let file = OpenOptions::new().read(true).open(&staged_bin)?;
        file.sync_all()?;
    }

    if hooks.fail_mid_stage {
        return Err(InstallError::Invalid(
            "simulated interrupted install during staging; no installed artifacts changed"
                .to_owned(),
        ));
    }

    smoke_verify_binary(&staged_bin)?;
    let new_sha = sha256_file(&staged_bin)?;

    let existing_sha = if installed_bin.exists() {
        Some(sha256_file(&installed_bin)?)
    } else {
        None
    };

    let binary_action = match existing_sha.as_deref() {
        Some(prev) if prev == new_sha => "unchanged",
        Some(prev) => {
            write_rollback_snapshot(
                &prefix,
                &unit_dir,
                &installed_bin,
                prev,
                &new_sha,
                !options.no_systemd,
            )?;
            "upgraded"
        }
        None => "installed",
    };

    let mut installed_launcher_here = false;
    let mut units_mutated = false;
    let mut config_mutated = false;
    let mut db_initialized = false;

    let recover_failed_transaction = |err_msg: String,
                                      installed_launcher_here: bool,
                                      units_mutated: bool,
                                      config_mutated: bool,
                                      db_initialized: bool|
     -> InstallError {
        if hooks.fail_corrupt_rollback_before_recovery && binary_action == "upgraded" {
            let rb_bin = rollback_dir_path(&prefix).join("previous-statememoryd");
            if rb_bin.exists() {
                let _ = atomic_write_file(
                    &rb_bin,
                    b"corrupted-by-fault-hook",
                    0o700,
                    "rollback binary",
                );
            }
        }

        let mut restored_notes = Vec::new();
        let mut recovery_errors = Vec::new();

        if binary_action == "upgraded" {
            match rollback_statememory_internal(&prefix, &unit_dir) {
                Ok(_) => restored_notes
                    .push("automatic rollback restored prior binary and unit state".to_owned()),
                Err(rb_err) => {
                    recovery_errors.push(format!("rollback failed: {rb_err}"));
                    if units_mutated {
                        if let Some(ref snap) = pre_tx_units {
                            match restore_unit_snapshot(&unit_dir, snap) {
                                Ok(()) => restored_notes.push(
                                    "unit state restored from pre-transaction snapshot".to_owned(),
                                ),
                                Err(u_err) => recovery_errors
                                    .push(format!("unit snapshot restore failed: {u_err}")),
                            }
                        }
                    }
                }
            }
        } else {
            if binary_action == "installed" {
                match remove_owned_regular_file_if_present(&installed_bin, "installed binary") {
                    Ok(true) => restored_notes.push("newly published binary removed".to_owned()),
                    Ok(false) => {}
                    Err(b_err) => recovery_errors.push(format!("binary cleanup failed: {b_err}")),
                }
            } else {
                restored_notes.push("existing identical binary preserved".to_owned());
            }
            if units_mutated {
                if let Some(ref snap) = pre_tx_units {
                    match restore_unit_snapshot(&unit_dir, snap) {
                        Ok(()) => restored_notes
                            .push("unit state restored to pre-transaction snapshot".to_owned()),
                        Err(u_err) => recovery_errors.push(format!("unit restore failed: {u_err}")),
                    }
                }
            } else if !options.no_systemd {
                restored_notes.push("preexisting unit state untouched".to_owned());
            }
        }

        if installed_launcher_here {
            match fs::symlink_metadata(&launcher_path) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    if let Err(err) = ensure_owned_by_current_user(
                        &launcher_path,
                        "launcher symlink is not owned by current user",
                    ) {
                        recovery_errors.push(format!("launcher cleanup refused: {err}"));
                    } else {
                        match fs::read_link(&launcher_path) {
                            Ok(target)
                                if target
                                    == Path::new(
                                        "../libexec/logiclab-statememory/statememoryd",
                                    )
                                    || target == installed_bin =>
                            {
                                match fs::remove_file(&launcher_path) {
                                    Ok(()) => restored_notes
                                        .push("newly created launcher symlink removed".to_owned()),
                                    Err(err) => recovery_errors
                                        .push(format!("launcher removal failed: {err}")),
                                }
                            }
                            Ok(_) => recovery_errors.push(
                                "launcher target changed unexpectedly; left untouched".to_owned(),
                            ),
                            Err(err) => recovery_errors
                                .push(format!("launcher link inspection failed: {err}")),
                        }
                    }
                }
                Ok(_) => recovery_errors
                    .push("launcher is no longer a symlink; left untouched".to_owned()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    recovery_errors.push(format!("launcher metadata inspection failed: {err}"))
                }
            }
        }

        if config_mutated {
            if let Some(ref prior_bytes) = prior_config_bytes {
                match atomic_write_file(&config_path, prior_bytes, 0o600, "config") {
                    Ok(()) => restored_notes.push("previous configuration restored".to_owned()),
                    Err(c_err) => {
                        recovery_errors.push(format!("configuration restore failed: {c_err}"))
                    }
                }
            } else {
                match remove_owned_regular_file_if_present(&config_path, "fresh config") {
                    Ok(true) => restored_notes.push("fresh configuration removed".to_owned()),
                    Ok(false) => {}
                    Err(c_err) => {
                        recovery_errors.push(format!("fresh configuration cleanup failed: {c_err}"))
                    }
                }
            }
        }

        if db_initialized {
            restored_notes.push("database already initialized and preserved untouched".to_owned());
        }

        let recovered_summary = if restored_notes.is_empty() {
            "none".to_owned()
        } else {
            restored_notes.join("; ")
        };

        if recovery_errors.is_empty() {
            InstallError::Invalid(format!(
                "{err_msg}; automatic recovery complete ({recovered_summary})"
            ))
        } else {
            InstallError::Invalid(format!(
                "{err_msg}; partial install state — recovery incomplete: {} (recovered: {recovered_summary})",
                recovery_errors.join("; ")
            ))
        }
    };

    if binary_action != "unchanged" {
        fs::rename(&staged_bin, &installed_bin)?;
        let dir_sync_result = if hooks.fail_post_publish_dir_sync {
            Err(InstallError::Io(std::io::Error::other(
                "simulated post-publish directory sync failure",
            )))
        } else {
            sync_dir_nofollow(&libexec_dir)
        };
        if let Err(err) = dir_sync_result {
            let _ = stage_dir.close();
            return Err(recover_failed_transaction(
                format!("directory synchronization failed after binary publication: {err}"),
                installed_launcher_here,
                units_mutated,
                config_mutated,
                db_initialized,
            ));
        }
    }
    let _ = stage_dir.close();

    if !launcher_preexisted {
        if hooks.fail_launcher_install {
            return Err(recover_failed_transaction(
                "simulated failure installing launcher symlink after binary publication".to_owned(),
                installed_launcher_here,
                units_mutated,
                config_mutated,
                db_initialized,
            ));
        }
        if let Err(err) = atomic_install_launcher_symlink(&launcher_path) {
            return Err(recover_failed_transaction(
                format!("launcher symlink installation failed after binary publication: {err}"),
                installed_launcher_here,
                units_mutated,
                config_mutated,
                db_initialized,
            ));
        }
        installed_launcher_here = true;
    }

    if hooks.fail_unit_write {
        return Err(recover_failed_transaction(
            "simulated failure while writing user systemd units".to_owned(),
            installed_launcher_here,
            units_mutated,
            config_mutated,
            db_initialized,
        ));
    }

    let unit_report = if options.no_systemd {
        None
    } else {
        units_mutated = true;
        match install_user_units_with_config(
            &installed_bin,
            &unit_dir,
            interval_minutes,
            Some(&config_path),
            false,
        ) {
            Ok(report) => Some(report),
            Err(err) => {
                return Err(recover_failed_transaction(
                    format!("systemd unit installation failed: {err}"),
                    installed_launcher_here,
                    units_mutated,
                    config_mutated,
                    db_initialized,
                ));
            }
        }
    };

    if hooks.fail_verify_after_install {
        return Err(recover_failed_transaction(
            "post-install binary verification fault".to_owned(),
            installed_launcher_here,
            units_mutated,
            config_mutated,
            db_initialized,
        ));
    }
    if let Err(err) = smoke_verify_binary(&installed_bin) {
        return Err(recover_failed_transaction(
            format!("post-install binary verification failed: {err}"),
            installed_launcher_here,
            units_mutated,
            config_mutated,
            db_initialized,
        ));
    }

    if explicit_config_change {
        if let Err(err) = save_private_config(&config_path, &cfg) {
            return Err(recover_failed_transaction(
                format!("configuration persistence failed: {err}"),
                installed_launcher_here,
                units_mutated,
                config_mutated,
                db_initialized,
            ));
        }
        config_mutated = true;
        if hooks.fail_after_config_write {
            return Err(recover_failed_transaction(
                "simulated post-configuration installation failure".to_owned(),
                installed_launcher_here,
                units_mutated,
                config_mutated,
                db_initialized,
            ));
        }
    }

    if options.init_db {
        if let Err(err) = initialize_database(&cfg.database_path)
            .and_then(|_| initialize_v2_extension(&cfg.database_path))
        {
            return Err(recover_failed_transaction(
                format!("database initialization failed: {err}"),
                installed_launcher_here,
                units_mutated,
                config_mutated,
                db_initialized,
            ));
        }
        db_initialized = true;
    }

    let vault_result = if let Some(ref vault_root) = options.vault_root {
        let expanded_vault = expand_user_path(vault_root);
        match provision_vault(&expanded_vault, Some(&cfg.profiles), options.no_obsidian) {
            Ok(res) => Some(res),
            Err(err) => {
                return Err(recover_failed_transaction(
                    format!("vault provisioning failed: {err}"),
                    installed_launcher_here,
                    units_mutated,
                    config_mutated,
                    db_initialized,
                ));
            }
        }
    } else {
        None
    };

    let mut next_steps = Vec::new();
    if !cfg.first_run_notice_acknowledged {
        next_steps.push(format!(
            "Review privacy settings: {} privacy --config {}",
            installed_bin.display(),
            config_path.display()
        ));
        next_steps.push(format!(
            "Approve collection scope: {} setup --config {} --enable-developer --projects-root {} --acknowledge-privacy",
            installed_bin.display(),
            config_path.display(),
            cfg.projects_root.display()
        ));
    }
    if !options.no_systemd {
        next_steps.push(format!(
            "Enable & start background services when ready: {} service enable && {} service start",
            installed_bin.display(),
            installed_bin.display()
        ));
    } else {
        next_steps.push(format!(
            "Run standalone observation or periodic reconciliation directly: {} reconcile --config {}",
            installed_bin.display(),
            config_path.display()
        ));
    }

    Ok(json!({
        "status": "installed",
        "binary_action": binary_action,
        "binary_sha256": new_sha,
        "prefix": prefix.to_string_lossy(),
        "binary": installed_bin.to_string_lossy(),
        "launcher": launcher_path.to_string_lossy(),
        "config_path": config_path.to_string_lossy(),
        "database_path": cfg.database_path.to_string_lossy(),
        "projects_root": cfg.projects_root.to_string_lossy(),
        "generated_root": cfg.generated_root.to_string_lossy(),
        "database_initialized": db_initialized,
        "vault_provisioned": vault_result,
        "systemd_units": unit_report,
        "enabled": false,
        "started": false,
        "rollback_available": rollback_dir_path(&prefix).join("rollback-manifest.json").is_file(),
        "profiles": cfg.profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
        "first_run_notice_acknowledged": cfg.first_run_notice_acknowledged,
        "next_steps": next_steps,
    }))
}

pub fn setup_statememory(options: &SetupOptions) -> Result<Value, InstallError> {
    ensure_non_root(effective_uid(None), "setup")?;
    let config_path = options
        .config_path
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_config_path);
    validate_safe_file_or_absent(&config_path, "config")?;

    let vault_generated = options
        .vault_root
        .as_deref()
        .map(expand_user_path)
        .map(|v| v.join("Generated"));
    let generated_override = options
        .generated_root
        .as_deref()
        .map(expand_user_path)
        .or(vault_generated);

    let mut cfg = load_observer_config(
        Some(&config_path),
        options.database_path.as_deref(),
        options.projects_root.as_deref(),
        generated_override.as_deref(),
        None,
    )?;

    if let Some(new_profiles) = compute_target_profiles(
        &cfg,
        options.requested_profiles.clone(),
        options.enable_developer,
    ) {
        cfg.set_explicit_profiles(new_profiles);
    } else if !config_path.exists() {
        cfg.profile_selection = ProfileSelection::Explicit(DEFAULT_PROFILES.to_vec());
        cfg.profiles = DEFAULT_PROFILES.to_vec();
        cfg.refresh_policy_revision();
    }

    apply_consent_for_write(&mut cfg, options.acknowledge_privacy)?;
    validate_config_and_storage_paths(&cfg, &config_path)?;
    save_private_config(&config_path, &cfg)?;

    let vault_result = if let Some(ref vault) = options.vault_root {
        let expanded_vault = expand_user_path(vault);
        validate_safe_target_dir_or_absent(&expanded_vault, "vault")?;
        Some(
            provision_vault(&expanded_vault, Some(&cfg.profiles), options.no_obsidian)
                .map_err(|e| InstallError::Invalid(format!("vault provisioning failed: {e}")))?,
        )
    } else {
        None
    };

    Ok(json!({
        "status": "configured",
        "config_path": config_path.to_string_lossy(),
        "database_path": cfg.database_path.to_string_lossy(),
        "projects_root": cfg.projects_root.to_string_lossy(),
        "generated_root": cfg.generated_root.to_string_lossy(),
        "profiles": cfg.profiles.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
        "consented_profiles": cfg.consented_profiles.as_ref().map(|v| v.iter().map(|p| p.as_str()).collect::<Vec<_>>()),
        "first_run_notice_acknowledged": cfg.first_run_notice_acknowledged,
        "vault_provisioned": vault_result,
    }))
}

fn systemctl_command_plan(action: ServiceAction) -> Vec<Vec<String>> {
    match action {
        ServiceAction::Status => vec![
            vec![
                "--user".into(),
                "is-enabled".into(),
                OBSERVER_SERVICE_NAME.into(),
            ],
            vec![
                "--user".into(),
                "is-active".into(),
                OBSERVER_SERVICE_NAME.into(),
            ],
            vec!["--user".into(), "is-enabled".into(), SCAN_TIMER_NAME.into()],
            vec!["--user".into(), "is-active".into(), SCAN_TIMER_NAME.into()],
        ],
        ServiceAction::Enable => vec![
            vec!["--user".into(), "daemon-reload".into()],
            vec![
                "--user".into(),
                "enable".into(),
                OBSERVER_SERVICE_NAME.into(),
                SCAN_TIMER_NAME.into(),
            ],
        ],
        ServiceAction::Disable => vec![vec![
            "--user".into(),
            "disable".into(),
            SCAN_TIMER_NAME.into(),
            OBSERVER_SERVICE_NAME.into(),
        ]],
        ServiceAction::Start => vec![
            vec!["--user".into(), "daemon-reload".into()],
            vec![
                "--user".into(),
                "start".into(),
                OBSERVER_SERVICE_NAME.into(),
                SCAN_TIMER_NAME.into(),
            ],
        ],
        ServiceAction::Stop => vec![vec![
            "--user".into(),
            "stop".into(),
            SCAN_TIMER_NAME.into(),
            SCAN_SERVICE_NAME.into(),
            OBSERVER_SERVICE_NAME.into(),
        ]],
        ServiceAction::Restart => vec![
            vec!["--user".into(), "daemon-reload".into()],
            vec![
                "--user".into(),
                "restart".into(),
                OBSERVER_SERVICE_NAME.into(),
                SCAN_TIMER_NAME.into(),
            ],
        ],
    }
}

pub fn manage_service(
    action: ServiceAction,
    options: &ServiceOptions,
) -> Result<Value, InstallError> {
    ensure_non_root(
        effective_uid(options.effective_uid_override),
        "service control",
    )?;
    let unit_dir = options
        .unit_dir
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_unit_dir);
    validate_safe_target_dir_or_absent(&unit_dir, "unit_dir")?;

    let observer_unit = unit_dir.join(OBSERVER_SERVICE_NAME);
    let scan_unit = unit_dir.join(SCAN_SERVICE_NAME);
    let timer_unit = unit_dir.join(SCAN_TIMER_NAME);
    let units_installed = observer_unit.is_file() && scan_unit.is_file() && timer_unit.is_file();

    if matches!(
        action,
        ServiceAction::Enable | ServiceAction::Start | ServiceAction::Restart
    ) && !units_installed
    {
        return Err(InstallError::Invalid(format!(
            "StateMemory user systemd units are missing from '{}'. Install them first via 'statememoryd install' or 'statememoryd systemd-install'.",
            unit_dir.display()
        )));
    }

    let systemctl = options
        .systemctl_path
        .as_deref()
        .map(expand_user_path)
        .or_else(|| find_executable_on_path("systemctl"));

    let plan = systemctl_command_plan(action);
    if options.dry_run {
        let rendered_cmds = plan
            .iter()
            .map(|args| {
                format!(
                    "{} {}",
                    systemctl
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "systemctl".to_owned()),
                    args.join(" ")
                )
            })
            .collect::<Vec<_>>();
        return Ok(json!({
            "action": action.as_str(),
            "dry_run": true,
            "units_installed": units_installed,
            "unit_dir": unit_dir.to_string_lossy(),
            "planned_commands": rendered_cmds,
        }));
    }

    let control_socket = match options.runtime_dir.as_deref() {
        Some(rt) => Some(expand_user_path(rt).join("control.sock")),
        None => secure_runtime_directory(None)
            .ok()
            .map(|d| d.join("control.sock")),
    };
    let resident_control = control_socket
        .as_deref()
        .filter(|p| p.exists())
        .and_then(|p| send_control_command(p, "status").ok());

    if action == ServiceAction::Status {
        let (systemd_available, unit_states) = if let Some(ref bin) = systemctl {
            let mut states = BTreeMap::new();
            let mut any_ok = false;
            for (unit, key) in [
                (OBSERVER_SERVICE_NAME, "observer"),
                (SCAN_TIMER_NAME, "scan_timer"),
            ] {
                let enabled = Command::new(bin)
                    .args(["--user", "is-enabled", unit])
                    .output()
                    .ok();
                let active = Command::new(bin)
                    .args(["--user", "is-active", unit])
                    .output()
                    .ok();
                let enabled_str = enabled
                    .as_ref()
                    .and_then(|o| String::from_utf8(o.stdout.clone()).ok())
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "unavailable".to_owned());
                let active_str = active
                    .as_ref()
                    .and_then(|o| String::from_utf8(o.stdout.clone()).ok())
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "unavailable".to_owned());
                if enabled.as_ref().is_some_and(|o| o.status.code().is_some())
                    && (enabled_str != "unavailable" || active_str != "unavailable")
                {
                    any_ok = true;
                }
                states.insert(
                    key,
                    json!({
                        "unit": unit,
                        "enabled": enabled_str,
                        "active": active_str,
                    }),
                );
            }
            (any_ok, json!(states))
        } else {
            (
                false,
                json!({
                    "observer": {"unit": OBSERVER_SERVICE_NAME, "enabled": "unavailable", "active": "unavailable"},
                    "scan_timer": {"unit": SCAN_TIMER_NAME, "enabled": "unavailable", "active": "unavailable"},
                }),
            )
        };

        return Ok(json!({
            "action": "status",
            "systemd_available": systemd_available,
            "units_installed": units_installed,
            "unit_dir": unit_dir.to_string_lossy(),
            "units": unit_states,
            "resident_control": resident_control,
            "standalone_note": if !systemd_available {
                "User systemd unavailable; operate standalone with 'statememoryd observe' and 'statememoryd reconcile'."
            } else {
                ""
            },
        }));
    }

    let bin = systemctl.ok_or_else(|| {
        InstallError::Invalid(
            "systemctl binary not found on PATH; use standalone 'statememoryd observe' and 'statememoryd reconcile' instead".to_owned(),
        )
    })?;

    let mut executed = Vec::new();
    for cmd_args in &plan {
        let output = Command::new(&bin).args(cmd_args).output().map_err(|e| {
            InstallError::Invalid(format!("failed to invoke '{}': {e}", bin.display()))
        })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(InstallError::Invalid(format!(
                "'{} {}' failed ({}): {}",
                bin.display(),
                cmd_args.join(" "),
                output.status,
                if stderr.is_empty() {
                    "user systemd session unavailable; use standalone observe/reconcile commands"
                        .to_owned()
                } else {
                    stderr
                }
            )));
        }
        executed.push(format!("{} {}", bin.display(), cmd_args.join(" ")));
    }

    Ok(json!({
        "action": action.as_str(),
        "status": "ok",
        "unit_dir": unit_dir.to_string_lossy(),
        "executed": executed,
        "resident_control": resident_control,
    }))
}

fn preview_purge_recursive(
    dir: &Path,
    abs_root: &Path,
    raw_root: &Path,
    manifest: &GeneratedManifest,
    planned_removed: &mut Vec<PathBuf>,
    preserved: &mut Vec<PathBuf>,
    preserved_entries: &mut bool,
) -> Result<(), InstallError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        let rel = path.strip_prefix(abs_root).map_err(|_| {
            InstallError::Invalid(format!(
                "path '{}' escapes generated_root '{}'",
                path.display(),
                abs_root.display()
            ))
        })?;

        if meta.file_type().is_symlink() {
            *preserved_entries = true;
            preserved.push(raw_root.join(rel));
            continue;
        }

        if meta.is_dir() {
            let mut sub_preserved = false;
            preview_purge_recursive(
                &path,
                abs_root,
                raw_root,
                manifest,
                planned_removed,
                preserved,
                &mut sub_preserved,
            )?;
            if !sub_preserved {
                planned_removed.push(raw_root.join(rel));
            } else {
                *preserved_entries = true;
            }
        } else if meta.is_file() {
            let filename = path.file_name().and_then(|f| f.to_str()).unwrap_or("");
            if filename == MANIFEST_FILENAME || filename == MANIFEST_LOCK_FILENAME {
                continue;
            }
            if manifest.is_file_owned_and_unmodified(abs_root, rel) {
                planned_removed.push(raw_root.join(rel));
            } else {
                *preserved_entries = true;
                preserved.push(raw_root.join(rel));
            }
        } else {
            *preserved_entries = true;
            preserved.push(raw_root.join(rel));
        }
    }
    Ok(())
}

fn preview_safe_purge_generated_directory(
    generated_root: &Path,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), InstallError> {
    let Some((abs_root, _canonical_root)) = validate_generated_root(generated_root, false)
        .map_err(|e| InstallError::Invalid(format!("generated_root preview failed: {e}")))?
    else {
        return Ok((Vec::new(), Vec::new()));
    };
    let (manifest, manifest_existed) = GeneratedManifest::load_from_root(&abs_root)
        .map_err(|e| InstallError::Invalid(format!("generated_root manifest load failed: {e}")))?;

    let mut planned_removed = Vec::new();
    let mut preserved = Vec::new();
    let mut preserved_entries = false;
    preview_purge_recursive(
        &abs_root,
        &abs_root,
        generated_root,
        &manifest,
        &mut planned_removed,
        &mut preserved,
        &mut preserved_entries,
    )?;

    if !preserved_entries {
        let manifest_path = GeneratedManifest::manifest_path(&abs_root);
        if manifest_existed || manifest_path.exists() {
            if let Ok(meta) = fs::symlink_metadata(&manifest_path) {
                if !meta.file_type().is_symlink() && meta.is_file() {
                    planned_removed.push(generated_root.join(MANIFEST_FILENAME));
                }
            }
        }
    }
    planned_removed.sort();
    preserved.sort();
    Ok((planned_removed, preserved))
}

pub fn uninstall_statememory(options: &UninstallOptions) -> Result<Value, InstallError> {
    ensure_non_root(effective_uid(options.effective_uid_override), "uninstall")?;

    let prefix = options
        .prefix
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_prefix);
    let config_path = options
        .config_path
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_config_path);
    let unit_dir = options
        .unit_dir
        .as_deref()
        .map(expand_user_path)
        .unwrap_or_else(default_unit_dir);

    let cfg = load_observer_config(
        Some(&config_path),
        options.database_path.as_deref(),
        None,
        options.generated_root.as_deref(),
        None,
    )?;
    let database_path = options
        .database_path
        .as_deref()
        .map(expand_user_path)
        .unwrap_or(cfg.database_path);
    let generated_root = options
        .generated_root
        .as_deref()
        .map(expand_user_path)
        .unwrap_or(cfg.generated_root);

    validate_safe_target_dir_or_absent(&prefix, "prefix")?;
    validate_safe_file_or_absent(&config_path, "config")?;
    validate_safe_file_or_absent(&database_path, "database")?;
    validate_safe_target_dir_or_absent(&generated_root, "generated_root")?;
    validate_safe_target_dir_or_absent(&unit_dir, "unit_dir")?;

    let destructive_requested = options.purge_data || options.remove_config;
    if destructive_requested
        && options.confirm_destructive.as_deref() != Some(DESTRUCTIVE_UNINSTALL_TOKEN)
    {
        return Err(InstallError::Invalid(format!(
            "Destructive removal (--purge-data / --remove-config) requires explicit authorization '--confirm-destructive {DESTRUCTIVE_UNINSTALL_TOKEN}'. Default uninstall preserves database history and config."
        )));
    }

    let installed_bin = installed_binary_path(&prefix);
    let launcher_path = launcher_symlink_path(&prefix);
    let rb_dir = rollback_dir_path(&prefix);
    validate_safe_file_or_absent(&installed_bin, "installed binary")?;
    validate_safe_target_dir_or_absent(&rb_dir, "rollback directory")?;

    let _maint_lock = if database_path.exists() && !options.dry_run {
        Some(
            acquire_maintenance_lock(&database_path, true).map_err(|e| {
                InstallError::Invalid(format!(
                    "Cannot uninstall while resident daemon or active operation holds lock on '{}': {e}. Run 'statememoryd service stop' or stop the daemon first.",
                    database_path.display()
                ))
            })?,
        )
    } else {
        None
    };

    let mut removed = Vec::new();
    let mut preserved = Vec::new();

    if options.dry_run {
        if installed_bin.exists() {
            removed.push(installed_bin.to_string_lossy().into_owned());
        }
        if let Ok(meta) = fs::symlink_metadata(&launcher_path) {
            if meta.file_type().is_symlink() {
                if let Ok(target) = fs::read_link(&launcher_path) {
                    if target == Path::new("../libexec/logiclab-statememory/statememoryd")
                        || target == installed_bin
                    {
                        removed.push(launcher_path.to_string_lossy().into_owned());
                    }
                }
            }
        }
        for u in remove_user_units(&unit_dir, true)? {
            removed.push(u.to_string_lossy().into_owned());
        }
        if rb_dir.exists() {
            removed.push(rb_dir.to_string_lossy().into_owned());
        }
    } else {
        if installed_bin.exists() {
            fs::remove_file(&installed_bin)?;
            removed.push(installed_bin.to_string_lossy().into_owned());
        }
        if let Ok(meta) = fs::symlink_metadata(&launcher_path) {
            if meta.file_type().is_symlink() {
                ensure_owned_by_current_user(
                    &launcher_path,
                    "launcher symlink is not owned by current user",
                )?;
                let target = fs::read_link(&launcher_path)?;
                if target == Path::new("../libexec/logiclab-statememory/statememoryd")
                    || target == installed_bin
                {
                    fs::remove_file(&launcher_path)?;
                    removed.push(launcher_path.to_string_lossy().into_owned());
                }
            }
        }
        for u in remove_user_units(&unit_dir, false)? {
            removed.push(u.to_string_lossy().into_owned());
        }
        if rb_dir.is_dir() {
            fs::remove_dir_all(&rb_dir)?;
            removed.push(rb_dir.to_string_lossy().into_owned());
        }
    }

    if options.purge_data {
        for ext in ["", "-wal", "-shm"] {
            let db_part = if ext.is_empty() {
                database_path.clone()
            } else {
                PathBuf::from(format!("{}{ext}", database_path.to_string_lossy()))
            };
            validate_safe_file_or_absent(&db_part, "database artifact")?;
            if db_part.exists() {
                if !options.dry_run {
                    fs::remove_file(&db_part)?;
                }
                removed.push(db_part.to_string_lossy().into_owned());
            }
        }
        if let Some(db_parent) = database_path.parent() {
            for export_name in ["current-v1.json", "current-v2.json"] {
                let export_file = db_parent.join("export").join(export_name);
                validate_safe_file_or_absent(&export_file, "export snapshot")?;
                if export_file.exists() {
                    if !options.dry_run {
                        fs::remove_file(&export_file)?;
                    }
                    removed.push(export_file.to_string_lossy().into_owned());
                }
            }
        }
        if generated_root.is_dir() {
            if options.dry_run {
                let (planned_removed, preview_preserved) =
                    preview_safe_purge_generated_directory(&generated_root)?;
                for item in planned_removed {
                    removed.push(item.to_string_lossy().into_owned());
                }
                for item in preview_preserved {
                    preserved.push(item.to_string_lossy().into_owned());
                }
            } else {
                let purged = safe_purge_generated_directory(&generated_root)?;
                for item in purged {
                    removed.push(item.to_string_lossy().into_owned());
                }
            }
        }
    } else if database_path.exists() {
        preserved.push(database_path.to_string_lossy().into_owned());
    }

    if options.remove_config {
        if config_path.exists() {
            if !options.dry_run {
                fs::remove_file(&config_path)?;
            }
            removed.push(config_path.to_string_lossy().into_owned());
        }
    } else if config_path.exists() {
        preserved.push(config_path.to_string_lossy().into_owned());
    }

    if generated_root.exists() && !options.purge_data {
        preserved.push(generated_root.to_string_lossy().into_owned());
    }

    Ok(json!({
        "status": if options.dry_run { "dry_run" } else { "uninstalled" },
        "dry_run": options.dry_run,
        "history_preserved": !options.purge_data,
        "config_preserved": !options.remove_config,
        "removed": removed,
        "preserved": preserved,
    }))
}
