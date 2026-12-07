use crate::config::ObserverConfig;
use crate::ipc::secure_runtime_directory;
use crate::storage::{
    ensure_owned_by_current_user, is_symlink, open_database_read_only, open_database_vacuum_source,
    validate_existing_sqlite_path, validate_no_symlink_ancestors, StorageError,
};
use crate::BUILD_INFO;
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

static ROLLBACK_SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DoctorCheck {
    pub name: String,
    pub status: String, // "ok", "warning", "error"
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DoctorReport {
    pub status: String, // "healthy", "degraded", "failing"
    pub database_path: String,
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn to_json(&self) -> Value {
        json!({
            "status": self.status,
            "access_mode": "administrative",
            "metadata_scope": "whole-database",
            "database_path": self.database_path,
            "checks": self.checks,
        })
    }
}

#[derive(Debug)]
pub enum DoctorError {
    Storage(StorageError),
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    InvalidBackup(String),
}

impl fmt::Display for DoctorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(err) => write!(formatter, "{err}"),
            Self::Sqlite(err) => write!(formatter, "{err}"),
            Self::Io(err) => write!(formatter, "{err}"),
            Self::InvalidBackup(msg) => write!(formatter, "invalid backup: {msg}"),
        }
    }
}

impl std::error::Error for DoctorError {}

impl From<StorageError> for DoctorError {
    fn from(err: StorageError) -> Self {
        Self::Storage(err)
    }
}

impl From<rusqlite::Error> for DoctorError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sqlite(err)
    }
}

impl From<std::io::Error> for DoctorError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

#[derive(Debug, Clone)]
pub struct DoctorOptions {
    pub integrity_timeout: Option<Duration>,
    pub cancel_integrity: Option<Arc<AtomicBool>>,
}

impl Default for DoctorOptions {
    fn default() -> Self {
        Self {
            integrity_timeout: Some(Duration::from_secs(30)),
            cancel_integrity: None,
        }
    }
}

pub fn run_doctor(database_path: &Path) -> Result<DoctorReport, DoctorError> {
    run_doctor_with_options(database_path, &DoctorOptions::default())
}

pub fn run_doctor_with_options(
    database_path: &Path,
    options: &DoctorOptions,
) -> Result<DoctorReport, DoctorError> {
    let mut checks = Vec::new();
    let mut has_error = false;
    let mut has_incomplete = false;
    let mut has_warning = false;

    // 1. Binary dependencies
    check_binary_dependency("git", &["--version"], true, &mut checks, &mut has_error);
    check_binary_dependency(
        "sqlite3",
        &["-version"],
        false,
        &mut checks,
        &mut has_warning,
    );

    // 2. Database existence and lifecycle path validation (never follow symlinks)
    if let Err(err) = validate_lifecycle_path(database_path, true) {
        let details = match err {
            DoctorError::Storage(StorageError::Security(_)) | DoctorError::InvalidBackup(_) => {
                format!(
                    "database path unavailable or unsafe at {}",
                    database_path.display()
                )
            }
            _ => format!(
                "database file not found or invalid at {}",
                database_path.display()
            ),
        };
        checks.push(DoctorCheck {
            name: "database_exists".to_string(),
            status: "error".to_string(),
            details,
        });
        has_error = true;
    } else {
        checks.push(DoctorCheck {
            name: "database_exists".to_string(),
            status: "ok".to_string(),
            details: format!("found database at {}", database_path.display()),
        });

        // 3. Database permissions (use symlink_metadata)
        #[cfg(unix)]
        if let Ok(metadata) = fs::symlink_metadata(database_path) {
            let mode = metadata.permissions().mode() & 0o777;
            if (mode & 0o077) != 0 {
                checks.push(DoctorCheck {
                    name: "database_permissions".to_string(),
                    status: "warning".to_string(),
                    details: format!("insecure permissions {mode:04o}; expected 0600"),
                });
                has_warning = true;
            } else {
                checks.push(DoctorCheck {
                    name: "database_permissions".to_string(),
                    status: "ok".to_string(),
                    details: format!("private permissions {mode:04o}"),
                });
            }
        }

        // 4. Bounded PRAGMA integrity_check(1)
        match open_database_read_only(database_path) {
            Ok(conn) => {
                let immediate_cancel = options
                    .cancel_integrity
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::SeqCst))
                    || options.integrity_timeout == Some(Duration::ZERO);
                if immediate_cancel {
                    checks.push(DoctorCheck {
                        name: "sqlite_integrity".to_string(),
                        status: "incomplete".to_string(),
                        details:
                            "PRAGMA integrity_check interrupted or timed out before completion"
                                .to_string(),
                    });
                    has_incomplete = true;
                } else {
                    let interrupt_handle = conn.get_interrupt_handle();
                    let finished = Arc::new(AtomicBool::new(false));
                    let interrupted_by_watchdog = Arc::new(AtomicBool::new(false));
                    let watchdog_finished = Arc::clone(&finished);
                    let watchdog_interrupted = Arc::clone(&interrupted_by_watchdog);
                    let cancel_flag = options.cancel_integrity.clone();
                    let timeout = options.integrity_timeout;

                    let watchdog = std::thread::spawn(move || {
                        let started = Instant::now();
                        while !watchdog_finished.load(Ordering::SeqCst) {
                            let cancelled = cancel_flag
                                .as_ref()
                                .is_some_and(|flag| flag.load(Ordering::SeqCst));
                            let timed_out = timeout.is_some_and(|limit| started.elapsed() >= limit);
                            if cancelled || timed_out {
                                watchdog_interrupted.store(true, Ordering::SeqCst);
                                interrupt_handle.interrupt();
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    });

                    let integrity_started = Instant::now();
                    let lock_wait_cap = options
                        .integrity_timeout
                        .unwrap_or(crate::storage::DEFAULT_BUSY_TIMEOUT)
                        .min(crate::storage::DEFAULT_BUSY_TIMEOUT);
                    let _ = conn.busy_timeout(Duration::from_millis(20));
                    let integrity: Result<String, rusqlite::Error> = loop {
                        if options
                            .cancel_integrity
                            .as_ref()
                            .is_some_and(|flag| flag.load(Ordering::SeqCst))
                            || options
                                .integrity_timeout
                                .is_some_and(|limit| integrity_started.elapsed() >= limit)
                        {
                            interrupted_by_watchdog.store(true, Ordering::SeqCst);
                            break Err(rusqlite::Error::SqliteFailure(
                                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
                                None,
                            ));
                        }
                        match conn.query_row("PRAGMA integrity_check(1);", [], |row| row.get(0)) {
                            Err(e)
                                if matches!(
                                    e.sqlite_error_code(),
                                    Some(ErrorCode::DatabaseBusy)
                                ) =>
                            {
                                if options
                                    .cancel_integrity
                                    .as_ref()
                                    .is_some_and(|flag| flag.load(Ordering::SeqCst))
                                    || options
                                        .integrity_timeout
                                        .is_some_and(|limit| integrity_started.elapsed() >= limit)
                                {
                                    interrupted_by_watchdog.store(true, Ordering::SeqCst);
                                    break Err(rusqlite::Error::SqliteFailure(
                                        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
                                        None,
                                    ));
                                }
                                if integrity_started.elapsed() < lock_wait_cap {
                                    std::thread::sleep(Duration::from_millis(5));
                                    continue;
                                }
                                break Err(e);
                            }
                            other => break other,
                        }
                    };
                    finished.store(true, Ordering::SeqCst);
                    let _ = watchdog.join();
                    let _ = conn.busy_timeout(crate::storage::DEFAULT_BUSY_TIMEOUT);

                    match integrity {
                        Ok(val) if val == "ok" => {
                            checks.push(DoctorCheck {
                                name: "sqlite_integrity".to_string(),
                                status: "ok".to_string(),
                                details: "PRAGMA integrity_check passed".to_string(),
                            });
                        }
                        Ok(_) => {
                            checks.push(DoctorCheck {
                                name: "sqlite_integrity".to_string(),
                                status: "error".to_string(),
                                details:
                                    "PRAGMA integrity_check reported database corruption (details redacted)"
                                        .to_string(),
                            });
                            has_error = true;
                        }
                        Err(e)
                            if interrupted_by_watchdog.load(Ordering::SeqCst)
                                || matches!(
                                    e.sqlite_error_code(),
                                    Some(ErrorCode::OperationInterrupted)
                                ) =>
                        {
                            checks.push(DoctorCheck {
                                name: "sqlite_integrity".to_string(),
                                status: "incomplete".to_string(),
                                details: "PRAGMA integrity_check interrupted before completion"
                                    .to_string(),
                            });
                            has_incomplete = true;
                        }
                        Err(_) => {
                            checks.push(DoctorCheck {
                                name: "sqlite_integrity".to_string(),
                                status: "error".to_string(),
                                details:
                                    "PRAGMA integrity_check failed (database details redacted)"
                                        .to_string(),
                            });
                            has_error = true;
                        }
                    }
                }

                // 5. Strict V1 & V2 schema checks (skipped if integrity check was interrupted/incomplete)
                if has_incomplete {
                    checks.push(DoctorCheck {
                        name: "v1_schema_version".to_string(),
                        status: "incomplete".to_string(),
                        details: "skipped after incomplete sqlite_integrity check".to_string(),
                    });
                    checks.push(DoctorCheck {
                        name: "v2_schema_version".to_string(),
                        status: "incomplete".to_string(),
                        details: "skipped after incomplete sqlite_integrity check".to_string(),
                    });
                } else {
                    let v1_meta: Result<(i64, Option<i64>, Option<i64>), _> = conn.query_row(
                        "SELECT COUNT(*), MIN(version), MAX(version) FROM schema_version;",
                        [],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    );
                    match v1_meta {
                        Ok((1, Some(min_v), Some(max_v)))
                            if min_v == max_v && matches!(max_v, 3 | 4) =>
                        {
                            checks.push(DoctorCheck {
                                name: "v1_schema_version".to_string(),
                                status: "ok".to_string(),
                                details: format!("V1 schema_version is {max_v}"),
                            });
                        }
                        Ok((1, _, Some(v))) => {
                            checks.push(DoctorCheck {
                                name: "v1_schema_version".to_string(),
                                status: "error".to_string(),
                                details: format!(
                                    "unexpected V1 schema version {v}, expected 3 or 4"
                                ),
                            });
                            has_error = true;
                        }
                        Ok((1, None, _)) | Ok((1, _, None)) => {
                            checks.push(DoctorCheck {
                                name: "v1_schema_version".to_string(),
                                status: "error".to_string(),
                                details: "schema_version row must not be NULL".to_string(),
                            });
                            has_error = true;
                        }
                        Ok((count, _, _)) => {
                            checks.push(DoctorCheck {
                                name: "v1_schema_version".to_string(),
                                status: "error".to_string(),
                                details: format!(
                                    "invalid schema_version row count {count}, expected 1"
                                ),
                            });
                            has_error = true;
                        }
                        Err(_) => {
                            checks.push(DoctorCheck {
                                name: "v1_schema_version".to_string(),
                                status: "error".to_string(),
                                details: "failed to query valid V1 schema_version".to_string(),
                            });
                            has_error = true;
                        }
                    }

                    // 6. V2 extension schema admission (missing entirely is warning; malformed/unsupported is error)
                    let v2_tables_present: Result<i64, _> = conn.query_row(
                        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('v2_schema_version', 'v2_events', 'v2_states', 'v2_collector_coverage', 'v2_checkpoints');",
                        [],
                        |row| row.get(0),
                    );
                    let has_v2_schema_table: Result<i64, _> = conn.query_row(
                        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'v2_schema_version';",
                        [],
                        |row| row.get(0),
                    );
                    match (v2_tables_present, has_v2_schema_table) {
                        (Ok(0), _) => {
                            checks.push(DoctorCheck {
                                name: "v2_schema_version".to_string(),
                                status: "warning".to_string(),
                                details: "V2 extension schema is not initialized".to_string(),
                            });
                            has_warning = true;
                        }
                        (Ok(_), Ok(0)) => {
                            checks.push(DoctorCheck {
                                name: "v2_schema_version".to_string(),
                                status: "error".to_string(),
                                details: "partial V2 extension schema missing v2_schema_version"
                                    .to_string(),
                            });
                            has_error = true;
                        }
                        (Ok(_), Ok(_)) => {
                            let v2_meta: Result<(i64, Option<i64>, Option<i64>), _> = conn.query_row(
                                "SELECT COUNT(*), MIN(version), MAX(version) FROM v2_schema_version;",
                                [],
                                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                            );
                            match v2_meta {
                                Ok((1, Some(min_v), Some(max_v)))
                                    if min_v == max_v && (1..=4).contains(&max_v) =>
                                {
                                    checks.push(DoctorCheck {
                                        name: "v2_schema_version".to_string(),
                                        status: "ok".to_string(),
                                        details: format!("V2 extension schema version is {max_v}"),
                                    });
                                }
                                Ok((1, _, Some(v))) => {
                                    checks.push(DoctorCheck {
                                        name: "v2_schema_version".to_string(),
                                        status: "error".to_string(),
                                        details: format!(
                                            "unsupported V2 extension schema version {v}"
                                        ),
                                    });
                                    has_error = true;
                                }
                                Ok((1, None, _)) | Ok((1, _, None)) => {
                                    checks.push(DoctorCheck {
                                        name: "v2_schema_version".to_string(),
                                        status: "error".to_string(),
                                        details: "v2_schema_version row must not be NULL"
                                            .to_string(),
                                    });
                                    has_error = true;
                                }
                                Ok((count, _, _)) => {
                                    checks.push(DoctorCheck {
                                        name: "v2_schema_version".to_string(),
                                        status: "error".to_string(),
                                        details: format!(
                                            "invalid v2_schema_version row count {count}, expected 1"
                                        ),
                                    });
                                    has_error = true;
                                }
                                Err(_) => {
                                    checks.push(DoctorCheck {
                                        name: "v2_schema_version".to_string(),
                                        status: "error".to_string(),
                                        details:
                                            "failed to query valid V2 extension schema version"
                                                .to_string(),
                                    });
                                    has_error = true;
                                }
                            }
                        }
                        _ => {
                            checks.push(DoctorCheck {
                                name: "v2_schema_version".to_string(),
                                status: "error".to_string(),
                                details: "failed to inspect V2 extension schema tables".to_string(),
                            });
                            has_error = true;
                        }
                    }
                }
            }
            Err(_) => {
                checks.push(DoctorCheck {
                    name: "sqlite_open".to_string(),
                    status: "error".to_string(),
                    details: "failed to open database read-only (details redacted)".to_string(),
                });
                has_error = true;
            }
        }
    }

    // 7. Runtime directory permissions
    if let Ok(runtime_dir) = secure_runtime_directory(None) {
        #[cfg(unix)]
        if let Ok(metadata) = fs::symlink_metadata(&runtime_dir) {
            let mode = metadata.permissions().mode() & 0o777;
            if (mode & 0o077) != 0 {
                checks.push(DoctorCheck {
                    name: "runtime_dir_permissions".to_string(),
                    status: "warning".to_string(),
                    details: format!("runtime dir has permissions {mode:04o}; expected 0700"),
                });
                has_warning = true;
            } else {
                checks.push(DoctorCheck {
                    name: "runtime_dir_permissions".to_string(),
                    status: "ok".to_string(),
                    details: format!("runtime dir has private permissions {mode:04o}"),
                });
            }
        }
    }

    let overall_status = if has_error {
        "failing"
    } else if has_incomplete {
        "incomplete"
    } else if has_warning {
        "degraded"
    } else {
        "healthy"
    };

    Ok(DoctorReport {
        status: overall_status.to_string(),
        database_path: database_path.to_string_lossy().to_string(),
        checks,
    })
}

fn check_binary_dependency(
    binary: &str,
    args: &[&str],
    required: bool,
    checks: &mut Vec<DoctorCheck>,
    fail_flag: &mut bool,
) {
    match Command::new(binary).args(args).output() {
        Ok(output) if output.status.success() => {
            let version_str = String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            checks.push(DoctorCheck {
                name: format!("dependency_{binary}"),
                status: "ok".to_string(),
                details: version_str,
            });
        }
        _ => {
            if required {
                checks.push(DoctorCheck {
                    name: format!("dependency_{binary}"),
                    status: "error".to_string(),
                    details: "required tool not found on PATH".to_string(),
                });
                *fail_flag = true;
            } else {
                *fail_flag = true;
                checks.push(DoctorCheck {
                    name: format!("dependency_{binary}"),
                    status: "warning".to_string(),
                    details: "optional tool not found on PATH (SQLite is embedded in statememoryd)"
                        .to_string(),
                });
            }
        }
    }
}

pub fn get_status(config: &ObserverConfig) -> Result<Value, DoctorError> {
    let database_path = &config.database_path;
    let db_size = if database_path.is_file() {
        fs::metadata(database_path).map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };

    let runtime_dir = secure_runtime_directory(None).ok();
    let live_sock_present = runtime_dir
        .as_ref()
        .map(|d| d.join("live.sock").exists())
        .unwrap_or(false);
    let bear_sock_present = runtime_dir
        .as_ref()
        .map(|d| d.join("bear-provenance.sock").exists())
        .unwrap_or(false);

    let coverage_authorized = config.admitted_source_bytes.is_some()
        && crate::authorization::CollectionAuthorizer::from_config(config, false).is_ok();
    let coverage = if coverage_authorized {
        match (
            crate::storage::list_collector_coverage_with_profiles(
                database_path,
                Some(&config.profiles),
            ),
            crate::v2_storage::scoped_v2_coverage(database_path, &config.profiles),
        ) {
            (Ok(v1), Ok(v2)) => json!({"v1_collectors":v1.len(),"v2_collectors":v2.len()}),
            (v1, v2) => {
                json!({"v1_collectors":v1.ok().map(|r|r.len()),"v2_collectors":v2.ok().map(|r|r.len()),"access_status":"unavailable"})
            }
        }
    } else {
        json!({"v1_collectors":null,"v2_collectors":null,"access_status":"withheld"})
    };
    let profiles = config
        .profiles
        .iter()
        .map(|p| p.as_str())
        .collect::<Vec<_>>();
    Ok(json!({
        "product": BUILD_INFO.product,
        "version": BUILD_INFO.version,
        "authority": BUILD_INFO.authority,
        "access_mode": "administrative",
        "metadata_scope": "whole-database",
        "database_path": database_path.to_string_lossy(),
        "database_bytes": db_size,
        "runtime_dir": runtime_dir.map(|p| p.to_string_lossy().to_string()),
        "sockets": {
            "live_socket_present": live_sock_present,
            "bear_socket_present": bear_sock_present,
        },
        "enabled_profiles": profiles,
        "coverage": coverage
    }))
}

pub fn get_version() -> Value {
    json!({
        "product": BUILD_INFO.product,
        "version": BUILD_INFO.version,
        "daemon": BUILD_INFO.daemon,
        "authority": BUILD_INFO.authority,
        "schema_versions": {
            "v1_schema_version": crate::storage::SCHEMA_VERSION,
            "v2_schema_version": crate::v2_storage::V2_EXTENSION_SCHEMA_VERSION,
        },
        "profiles": crate::profile::ALL_PROFILES.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
    })
}

pub fn get_inventory(database_path: &Path) -> Result<Value, DoctorError> {
    get_inventory_with_profiles(database_path, None)
}

pub fn get_inventory_with_profiles(
    database_path: &Path,
    profiles: Option<&[crate::profile::Profile]>,
) -> Result<Value, DoctorError> {
    get_inventory_with_options(
        database_path,
        &crate::computer_map::ComputerMapOptions {
            domains: None,
            limit_per_collection: None,
            profiles: profiles.map(|p| p.to_vec()),
        },
    )
}

pub fn get_inventory_with_options(
    database_path: &Path,
    options: &crate::computer_map::ComputerMapOptions,
) -> Result<Value, DoctorError> {
    let map = crate::computer_map::build_computer_map_with_options(database_path, options)?;
    let now: DateTime<Utc> = SystemTime::now().into();
    Ok(json!({
        "authority": "observation-only",
        "generated_at": now.to_rfc3339_opts(SecondsFormat::Secs, true),
        "inventory": map,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DatabaseSnapshotCounts {
    v1_events: i64,
    v1_observed_states: i64,
    v1_collector_coverage: i64,
    v2_present: bool,
    v2_events: i64,
    v2_states: i64,
    v2_collector_coverage: i64,
    v2_checkpoints: i64,
}

#[doc(hidden)]
#[derive(Default)]
pub struct BackupFaultHooks {
    pub fail_write: bool,
    pub fail_validate: bool,
    pub fail_sync: bool,
    pub fail_publish: bool,
    pub fail_post_publish_dir_sync: bool,
    pub before_publish: Option<Box<dyn FnOnce() + Send>>,
}

#[doc(hidden)]
#[derive(Default)]
pub struct RestoreFaultHooks {
    pub fail_stage: bool,
    pub fail_checkpoint: bool,
    pub fail_publish: bool,
    pub fail_post_publish_dir_sync: bool,
    pub before_publish: Option<Box<dyn FnOnce() + Send>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileIdentity {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: i64,
    mtime_nsec: i64,
    sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TargetIdentitySet {
    main: Option<FileIdentity>,
    wal: Option<FileIdentity>,
    shm: Option<FileIdentity>,
}

fn file_identity(path: &Path) -> Result<Option<FileIdentity>, DoctorError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(DoctorError::Io(err)),
    };
    if !meta.file_type().is_file() {
        return Err(DoctorError::InvalidBackup(format!(
            "lifecycle path '{}' must be a regular file",
            path.display()
        )));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(libc::O_NOFOLLOW);
    let mut file = opts.open(path)?;
    let opened_meta = file.metadata()?;
    if !opened_meta.file_type().is_file() {
        return Err(DoctorError::InvalidBackup(format!(
            "lifecycle path '{}' must be a regular file",
            path.display()
        )));
    }
    #[cfg(unix)]
    if opened_meta.dev() != meta.dev() || opened_meta.ino() != meta.ino() {
        return Err(DoctorError::InvalidBackup(format!(
            "lifecycle path '{}' changed during identity capture",
            path.display()
        )));
    }
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest: [u8; 32] = hasher.finalize().into();
    #[cfg(unix)]
    let (dev, ino, len, mtime, mtime_nsec) = (
        opened_meta.dev(),
        opened_meta.ino(),
        opened_meta.len(),
        opened_meta.mtime(),
        opened_meta.mtime_nsec(),
    );
    #[cfg(not(unix))]
    let (dev, ino, len, mtime, mtime_nsec) = (0, 0, opened_meta.len(), 0, 0);
    Ok(Some(FileIdentity {
        dev,
        ino,
        len,
        mtime,
        mtime_nsec,
        sha256: digest,
    }))
}

fn capture_target_identity_set(
    main: &Path,
    wal: &Path,
    shm: &Path,
) -> Result<TargetIdentitySet, DoctorError> {
    Ok(TargetIdentitySet {
        main: file_identity(main)?,
        wal: file_identity(wal)?,
        shm: file_identity(shm)?,
    })
}

fn validate_lifecycle_path(path: &Path, must_exist: bool) -> Result<(), DoctorError> {
    if path.as_os_str().is_empty() {
        return Err(DoctorError::InvalidBackup(
            "database lifecycle path must not be empty".to_string(),
        ));
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(DoctorError::InvalidBackup(
            "database lifecycle path must not contain '..' traversal segments".to_string(),
        ));
    }
    let Some(file_name) = path.file_name() else {
        return Err(DoctorError::InvalidBackup(
            "database lifecycle path must name a file".to_string(),
        ));
    };
    let file_name_str = file_name.to_string_lossy();
    if file_name_str == "." || file_name_str == ".." {
        return Err(DoctorError::InvalidBackup(
            "database lifecycle path must name a regular file".to_string(),
        ));
    }
    let parent = path.parent().ok_or_else(|| {
        DoctorError::InvalidBackup("database lifecycle path has no parent directory".to_string())
    })?;
    if parent.as_os_str().is_empty() {
        return Err(DoctorError::InvalidBackup(
            "database lifecycle path must include a parent directory".to_string(),
        ));
    }
    validate_no_symlink_ancestors(path)?;
    if is_symlink(path)? {
        return Err(DoctorError::InvalidBackup(
            "database lifecycle path must not be a symlink".to_string(),
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if !meta.file_type().is_file() {
                return Err(DoctorError::InvalidBackup(
                    "database lifecycle path must be a regular file".to_string(),
                ));
            }
            ensure_owned_by_current_user(
                path,
                "database lifecycle path is not owned by the current user",
            )?;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if must_exist {
                return Err(DoctorError::InvalidBackup(format!(
                    "database file not found at {}",
                    path.display()
                )));
            }
        }
        Err(err) => return Err(DoctorError::Io(err)),
    }
    Ok(())
}

fn sidecar_paths(database_path: &Path) -> (PathBuf, PathBuf) {
    let wal = PathBuf::from(format!("{}-wal", database_path.to_string_lossy()));
    let shm = PathBuf::from(format!("{}-shm", database_path.to_string_lossy()));
    (wal, shm)
}

fn validate_sidecar_if_present(path: &Path) -> Result<(), DoctorError> {
    validate_no_symlink_ancestors(path)?;
    if is_symlink(path)? {
        return Err(DoctorError::InvalidBackup(
            "database sidecar path must not be a symlink".to_string(),
        ));
    }
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if !meta.file_type().is_file() {
                return Err(DoctorError::InvalidBackup(
                    "database sidecar path must be a regular file".to_string(),
                ));
            }
            ensure_owned_by_current_user(
                path,
                "database sidecar path is not owned by the current user",
            )?;
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(DoctorError::Io(err)),
    }
}

fn paths_alias(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    #[cfg(unix)]
    if let (Ok(m_left), Ok(m_right)) = (fs::symlink_metadata(left), fs::symlink_metadata(right)) {
        if m_left.dev() == m_right.dev() && m_left.ino() == m_right.ino() {
            return true;
        }
    }
    if let (Some(lp), Some(rp), Some(ln), Some(rn)) = (
        left.parent(),
        right.parent(),
        left.file_name(),
        right.file_name(),
    ) {
        if ln == rn {
            if let (Ok(cl), Ok(cr)) = (fs::canonicalize(lp), fs::canonicalize(rp)) {
                if cl == cr {
                    return true;
                }
            }
        }
    }
    false
}

fn paths_alias_or_sidecar(left: &Path, right: &Path) -> bool {
    let (left_wal, left_shm) = sidecar_paths(left);
    let (right_wal, right_shm) = sidecar_paths(right);
    let left_family = [left, &left_wal, &left_shm];
    let right_family = [right, &right_wal, &right_shm];
    left_family
        .iter()
        .any(|l| right_family.iter().any(|r| paths_alias(l, r)))
}

fn sidecar_or_main_exists(main_path: &Path, wal_path: &Path, shm_path: &Path) -> bool {
    fs::symlink_metadata(main_path).is_ok()
        || fs::symlink_metadata(wal_path).is_ok()
        || fs::symlink_metadata(shm_path).is_ok()
}

fn ensure_no_orphaned_sidecars(
    main_path: &Path,
    wal_path: &Path,
    shm_path: &Path,
) -> Result<(), DoctorError> {
    if fs::symlink_metadata(main_path).is_err()
        && (fs::symlink_metadata(wal_path).is_ok() || fs::symlink_metadata(shm_path).is_ok())
    {
        return Err(DoctorError::InvalidBackup(format!(
            "orphaned sidecar files exist for '{}' without a target database file",
            main_path.display()
        )));
    }
    Ok(())
}

fn quiesce_target_wal(
    database_path: &Path,
    wal_path: &Path,
    shm_path: &Path,
) -> Result<(), DoctorError> {
    validate_sidecar_if_present(wal_path)?;
    validate_sidecar_if_present(shm_path)?;
    {
        let conn = crate::storage::open_database_read_write(database_path)?;
        let (busy, log, checkpointed): (i64, i64, i64) =
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE);", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        if busy != 0 || checkpointed != log {
            return Err(DoctorError::InvalidBackup(
                "failed to quiesce WAL cleanly before replacement (busy or incomplete checkpoint)"
                    .to_string(),
            ));
        }
    }
    if let Ok(meta) = fs::symlink_metadata(wal_path) {
        if !meta.file_type().is_file() || meta.len() != 0 {
            return Err(DoctorError::InvalidBackup(
                "database WAL sidecar was not truncated after checkpoint".to_string(),
            ));
        }
    }
    Ok(())
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, DoctorError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1;",
        [table],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn table_row_count(conn: &Connection, table: &str) -> Result<i64, DoctorError> {
    let sql = format!("SELECT COUNT(*) FROM {table};");
    Ok(conn.query_row(&sql, [], |row| row.get(0))?)
}

fn validate_database_schema(conn: &Connection) -> Result<DatabaseSnapshotCounts, DoctorError> {
    for required in [
        "schema_version",
        "events",
        "observed_states",
        "collector_coverage",
    ] {
        if !table_exists(conn, required)? {
            return Err(DoctorError::InvalidBackup(format!(
                "database is missing required V1 table '{required}'"
            )));
        }
    }
    let v1_meta: (i64, Option<i64>, Option<i64>) = conn.query_row(
        "SELECT COUNT(*), MIN(version), MAX(version) FROM schema_version;",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    match v1_meta {
        (1, Some(min_v), Some(max_v)) if min_v == max_v && matches!(max_v, 3 | 4) => {}
        (1, _, Some(v)) => {
            return Err(DoctorError::InvalidBackup(format!(
                "unexpected v1 schema version {v}; expected 3 or 4"
            )));
        }
        (1, None, _) | (1, _, None) => {
            return Err(DoctorError::InvalidBackup(
                "schema_version row must not be NULL".to_string(),
            ));
        }
        (count, _, _) => {
            return Err(DoctorError::InvalidBackup(format!(
                "invalid schema_version row count {count}; expected 1"
            )));
        }
    }

    let v1_events = table_row_count(conn, "events")?;
    let v1_observed_states = table_row_count(conn, "observed_states")?;
    let v1_collector_coverage = table_row_count(conn, "collector_coverage")?;

    let v2_tables = [
        "v2_schema_version",
        "v2_events",
        "v2_states",
        "v2_collector_coverage",
        "v2_checkpoints",
    ];
    let present_v2_tables = v2_tables
        .iter()
        .filter_map(|name| table_exists(conn, name).ok().filter(|exists| *exists))
        .count();
    if present_v2_tables == 0 {
        return Ok(DatabaseSnapshotCounts {
            v1_events,
            v1_observed_states,
            v1_collector_coverage,
            v2_present: false,
            v2_events: 0,
            v2_states: 0,
            v2_collector_coverage: 0,
            v2_checkpoints: 0,
        });
    }
    for required in v2_tables {
        if !table_exists(conn, required)? {
            return Err(DoctorError::InvalidBackup(format!(
                "database has partial V2 schema missing '{required}'"
            )));
        }
    }
    let v2_meta: (i64, Option<i64>, Option<i64>) = conn.query_row(
        "SELECT COUNT(*), MIN(version), MAX(version) FROM v2_schema_version;",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    match v2_meta {
        (1, Some(min_v), Some(max_v)) if min_v == max_v && (1..=4).contains(&max_v) => {}
        (1, _, Some(v)) => {
            return Err(DoctorError::InvalidBackup(format!(
                "unexpected v2 schema version {v}; expected 1..=4"
            )));
        }
        (1, None, _) | (1, _, None) => {
            return Err(DoctorError::InvalidBackup(
                "v2_schema_version row must not be NULL".to_string(),
            ));
        }
        (count, _, _) => {
            return Err(DoctorError::InvalidBackup(format!(
                "invalid v2_schema_version row count {count}; expected 1"
            )));
        }
    }

    Ok(DatabaseSnapshotCounts {
        v1_events,
        v1_observed_states,
        v1_collector_coverage,
        v2_present: true,
        v2_events: table_row_count(conn, "v2_events")?,
        v2_states: table_row_count(conn, "v2_states")?,
        v2_collector_coverage: table_row_count(conn, "v2_collector_coverage")?,
        v2_checkpoints: table_row_count(conn, "v2_checkpoints")?,
    })
}

fn check_sqlite_integrity_redacted(conn: &Connection, label: &str) -> Result<(), DoctorError> {
    let integrity: String = conn
        .query_row("PRAGMA integrity_check(1);", [], |row| row.get(0))
        .map_err(|_| DoctorError::InvalidBackup(format!("{label} integrity check failed")))?;
    if integrity != "ok" {
        return Err(DoctorError::InvalidBackup(format!(
            "{label} failed PRAGMA integrity_check (details redacted)"
        )));
    }
    Ok(())
}

fn ensure_private_parent_dir(path: &Path) -> Result<&Path, DoctorError> {
    let parent = path.parent().ok_or_else(|| {
        DoctorError::InvalidBackup("destination path has no parent directory".to_string())
    })?;
    validate_no_symlink_ancestors(path)?;
    if is_symlink(parent)? {
        return Err(DoctorError::InvalidBackup(
            "destination parent directory must not be a symlink".to_string(),
        ));
    }
    fs::create_dir_all(parent)?;
    validate_no_symlink_ancestors(path)?;
    if is_symlink(parent)? {
        return Err(DoctorError::InvalidBackup(
            "destination parent directory must not be a symlink".to_string(),
        ));
    }
    ensure_owned_by_current_user(
        parent,
        "destination parent directory is not owned by the current user",
    )?;
    #[cfg(unix)]
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
    Ok(parent)
}

fn sync_regular_file_nofollow(path: &Path) -> Result<(), DoctorError> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW);
    let file = options.open(path)?;
    file.sync_all()?;
    Ok(())
}

fn sync_directory_nofollow(dir: &Path) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW);
    let file = options.open(dir)?;
    file.sync_all()
}

pub fn backup_database(
    database_path: &Path,
    destination_path: &Path,
    allow_replace: bool,
) -> Result<Value, DoctorError> {
    backup_database_with_hooks(
        database_path,
        destination_path,
        allow_replace,
        BackupFaultHooks::default(),
    )
}

pub fn backup_database_internal(
    database_path: &Path,
    destination_path: &Path,
    allow_replace: bool,
) -> Result<Value, DoctorError> {
    backup_database_internal_with_hooks(
        database_path,
        destination_path,
        allow_replace,
        BackupFaultHooks::default(),
    )
}

#[doc(hidden)]
pub fn backup_database_with_hooks(
    database_path: &Path,
    destination_path: &Path,
    allow_replace: bool,
    hooks: BackupFaultHooks,
) -> Result<Value, DoctorError> {
    validate_lifecycle_path(database_path, true)?;
    validate_existing_sqlite_path(database_path, true)?;
    validate_lifecycle_path(destination_path, false)?;
    let (dest_wal, dest_shm) = sidecar_paths(destination_path);
    validate_sidecar_if_present(&dest_wal)?;
    validate_sidecar_if_present(&dest_shm)?;

    if paths_alias_or_sidecar(database_path, destination_path) {
        return Err(DoctorError::InvalidBackup(
            "cannot backup database onto itself or active sidecar".to_string(),
        ));
    }
    ensure_no_orphaned_sidecars(destination_path, &dest_wal, &dest_shm)?;
    if !allow_replace && sidecar_or_main_exists(destination_path, &dest_wal, &dest_shm) {
        return Err(DoctorError::InvalidBackup(format!(
            "destination path '{}' or sidecar already exists; specify allow_replace to overwrite",
            destination_path.display()
        )));
    }

    let _op_lock = crate::database_lock::acquire_operation_lock(database_path)
        .map_err(|e| DoctorError::InvalidBackup(e.to_string()))?;
    let _dest_maint_lock = if allow_replace && fs::symlink_metadata(destination_path).is_ok() {
        Some(
            crate::database_lock::acquire_maintenance_lock(destination_path, true)
                .map_err(|e| DoctorError::InvalidBackup(e.to_string()))?,
        )
    } else {
        None
    };

    backup_database_internal_with_hooks(database_path, destination_path, allow_replace, hooks)
}

fn backup_database_internal_with_hooks(
    database_path: &Path,
    destination_path: &Path,
    allow_replace: bool,
    hooks: BackupFaultHooks,
) -> Result<Value, DoctorError> {
    validate_lifecycle_path(database_path, true)?;
    validate_existing_sqlite_path(database_path, true)?;
    validate_lifecycle_path(destination_path, false)?;
    let (dest_wal, dest_shm) = sidecar_paths(destination_path);
    validate_sidecar_if_present(&dest_wal)?;
    validate_sidecar_if_present(&dest_shm)?;

    if paths_alias_or_sidecar(database_path, destination_path) {
        return Err(DoctorError::InvalidBackup(
            "cannot backup database onto itself or active sidecar".to_string(),
        ));
    }

    ensure_no_orphaned_sidecars(destination_path, &dest_wal, &dest_shm)?;
    if !allow_replace && sidecar_or_main_exists(destination_path, &dest_wal, &dest_shm) {
        return Err(DoctorError::InvalidBackup(format!(
            "destination path '{}' or sidecar already exists; specify allow_replace to overwrite",
            destination_path.display()
        )));
    }

    let initial_source_id = file_identity(database_path)?;
    let initial_dest_ids = capture_target_identity_set(destination_path, &dest_wal, &dest_shm)?;
    let dest_initially_existed = initial_dest_ids.main.is_some();

    let src = open_database_vacuum_source(database_path)?;
    check_sqlite_integrity_redacted(&src, "source database")?;
    let _ = validate_database_schema(&src)?;

    let parent = ensure_private_parent_dir(destination_path)?;
    ensure_no_orphaned_sidecars(destination_path, &dest_wal, &dest_shm)?;
    if !allow_replace && sidecar_or_main_exists(destination_path, &dest_wal, &dest_shm) {
        return Err(DoctorError::InvalidBackup(format!(
            "destination path '{}' or sidecar already exists; specify allow_replace to overwrite",
            destination_path.display()
        )));
    }

    let stage_dir = tempfile::Builder::new()
        .prefix(".statememory-backup-stage-")
        .tempdir_in(parent)?;
    #[cfg(unix)]
    fs::set_permissions(stage_dir.path(), fs::Permissions::from_mode(0o700))?;
    let staged_destination = stage_dir.path().join("staged.db");

    if hooks.fail_write {
        let _ = fs::write(&staged_destination, b"partial-corrupt-stage");
        drop(src);
        return Err(DoctorError::InvalidBackup(
            "backup staging write failed".to_string(),
        ));
    }

    let staged_dest_str = staged_destination.to_str().ok_or_else(|| {
        DoctorError::InvalidBackup(
            "temporary destination path cannot convert to string".to_string(),
        )
    })?;
    src.execute("VACUUM INTO ?;", [staged_dest_str])?;
    drop(src);

    #[cfg(unix)]
    fs::set_permissions(&staged_destination, fs::Permissions::from_mode(0o600))?;

    if hooks.fail_validate {
        return Err(DoctorError::InvalidBackup(
            "backup staged validation failed".to_string(),
        ));
    }

    let dst = open_database_read_only(&staged_destination)?;
    check_sqlite_integrity_redacted(&dst, "staged backup")?;
    let _ = validate_database_schema(&dst)?;
    drop(dst);

    if hooks.fail_sync {
        return Err(DoctorError::InvalidBackup(
            "staged backup durability sync failed".to_string(),
        ));
    }
    sync_regular_file_nofollow(&staged_destination)?;

    if let Some(before_publish) = hooks.before_publish {
        before_publish();
    }

    validate_lifecycle_path(database_path, true)?;
    validate_lifecycle_path(destination_path, false)?;
    validate_sidecar_if_present(&dest_wal)?;
    validate_sidecar_if_present(&dest_shm)?;
    if paths_alias_or_sidecar(database_path, destination_path) {
        return Err(DoctorError::InvalidBackup(
            "cannot backup database onto itself or active sidecar".to_string(),
        ));
    }
    ensure_no_orphaned_sidecars(destination_path, &dest_wal, &dest_shm)?;
    if file_identity(database_path)? != initial_source_id {
        return Err(DoctorError::InvalidBackup(format!(
            "backup source '{}' identity changed before publication",
            database_path.display()
        )));
    }
    if !dest_initially_existed {
        if sidecar_or_main_exists(destination_path, &dest_wal, &dest_shm) {
            return Err(DoctorError::InvalidBackup(format!(
                "destination path '{}' or sidecar appeared before publication",
                destination_path.display()
            )));
        }
    } else {
        let current_dest_ids = capture_target_identity_set(destination_path, &dest_wal, &dest_shm)?;
        if current_dest_ids != initial_dest_ids {
            return Err(DoctorError::InvalidBackup(format!(
                "destination path '{}' or sidecar identity changed before publication",
                destination_path.display()
            )));
        }
    }

    if hooks.fail_publish {
        return Err(DoctorError::InvalidBackup(
            "backup publication failed".to_string(),
        ));
    }

    let dest_has_sidecars =
        fs::symlink_metadata(&dest_wal).is_ok() || fs::symlink_metadata(&dest_shm).is_ok();
    if allow_replace && dest_initially_existed && dest_has_sidecars {
        validate_existing_sqlite_path(destination_path, true)?;
        quiesce_target_wal(destination_path, &dest_wal, &dest_shm)?;
    }

    if allow_replace && dest_initially_existed {
        fs::rename(&staged_destination, destination_path)?;
        if fs::symlink_metadata(&dest_wal).is_ok() {
            validate_sidecar_if_present(&dest_wal)?;
            fs::remove_file(&dest_wal)?;
        }
        if fs::symlink_metadata(&dest_shm).is_ok() {
            validate_sidecar_if_present(&dest_shm)?;
            fs::remove_file(&dest_shm)?;
        }
    } else {
        fs::hard_link(&staged_destination, destination_path)?;
    }
    let _ = stage_dir.close();

    let dir_sync_ok = if hooks.fail_post_publish_dir_sync {
        false
    } else {
        sync_directory_nofollow(parent).is_ok()
    };

    let bytes = fs::symlink_metadata(destination_path)?.len();
    let status = if dir_sync_ok {
        "success"
    } else {
        "published_durability_unconfirmed"
    };

    Ok(json!({
        "status": status,
        "durability_confirmed": dir_sync_ok,
        "source": database_path.to_string_lossy(),
        "destination": destination_path.to_string_lossy(),
        "bytes": bytes,
        "integrity": "ok",
    }))
}

pub fn restore_database(
    backup_path: &Path,
    target_database_path: &Path,
    allow_replace: bool,
) -> Result<Value, DoctorError> {
    restore_database_with_hooks(
        backup_path,
        target_database_path,
        allow_replace,
        RestoreFaultHooks::default(),
    )
}

#[doc(hidden)]
pub fn restore_database_with_hooks(
    backup_path: &Path,
    target_database_path: &Path,
    allow_replace: bool,
    hooks: RestoreFaultHooks,
) -> Result<Value, DoctorError> {
    // Assert isolation: never restore over protected production path
    crate::config::assert_dev_isolation(target_database_path)
        .map_err(|e| DoctorError::InvalidBackup(e.to_string()))?;

    validate_lifecycle_path(backup_path, true)?;
    validate_existing_sqlite_path(backup_path, true)?;
    validate_lifecycle_path(target_database_path, false)?;

    let (wal_path, shm_path) = sidecar_paths(target_database_path);
    validate_sidecar_if_present(&wal_path)?;
    validate_sidecar_if_present(&shm_path)?;

    if paths_alias_or_sidecar(backup_path, target_database_path) {
        return Err(DoctorError::InvalidBackup(
            "cannot restore database onto backup file itself or its sidecars".to_string(),
        ));
    }

    ensure_no_orphaned_sidecars(target_database_path, &wal_path, &shm_path)?;
    if !allow_replace && sidecar_or_main_exists(target_database_path, &wal_path, &shm_path) {
        return Err(DoctorError::InvalidBackup(format!(
            "target database path '{}' or sidecar already exists; specify allow_replace to overwrite",
            target_database_path.display()
        )));
    }

    // Pre-validate backup before creating directories or acquiring target locks
    let initial_source_id = file_identity(backup_path)?;
    let src = open_database_vacuum_source(backup_path)?;
    check_sqlite_integrity_redacted(&src, "backup")?;
    let source_counts = validate_database_schema(&src)?;

    let parent = ensure_private_parent_dir(target_database_path)?;

    // Acquire exclusive maintenance lock before modifying target database
    let _maint_lock = crate::database_lock::acquire_maintenance_lock(target_database_path, true)
        .map_err(|e| DoctorError::InvalidBackup(e.to_string()))?;

    validate_lifecycle_path(target_database_path, false)?;
    validate_sidecar_if_present(&wal_path)?;
    validate_sidecar_if_present(&shm_path)?;
    if paths_alias_or_sidecar(backup_path, target_database_path) {
        return Err(DoctorError::InvalidBackup(
            "cannot restore database onto backup file itself or its sidecars".to_string(),
        ));
    }
    ensure_no_orphaned_sidecars(target_database_path, &wal_path, &shm_path)?;
    if !allow_replace && sidecar_or_main_exists(target_database_path, &wal_path, &shm_path) {
        return Err(DoctorError::InvalidBackup(format!(
            "target database path '{}' or sidecar already exists; specify allow_replace to overwrite",
            target_database_path.display()
        )));
    }
    let initial_target_id = file_identity(target_database_path)?;
    let target_initially_existed = initial_target_id.is_some();

    let pid = std::process::id();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    struct RollbackCleanup {
        path: Option<PathBuf>,
        retain_on_drop: bool,
    }
    impl RollbackCleanup {
        fn retain(&mut self) {
            self.retain_on_drop = true;
        }
        fn finish(mut self) -> Option<PathBuf> {
            self.retain_on_drop = true;
            self.path.take()
        }
    }
    impl Drop for RollbackCleanup {
        fn drop(&mut self) {
            if !self.retain_on_drop {
                if let Some(path) = self.path.take() {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }

    // If target exists (implies allow_replace), save an exclusively created rollback artifact;
    // unreferenced prepublication failures clean it up, while post-mutation failures retain it.
    let (mut rollback_guard, rollback_kind) = if target_initially_existed {
        let mut created_rollback = None;
        for _ in 0..8 {
            let seq = ROLLBACK_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".statememory-rollback-{pid}-{nonce}-{seq}.db"));
            if fs::symlink_metadata(&candidate).is_err() {
                created_rollback = Some(candidate);
                break;
            }
        }
        let rollback_dest = created_rollback.ok_or_else(|| {
            DoctorError::InvalidBackup(
                "failed to allocate unique rollback artifact path".to_string(),
            )
        })?;

        let has_target_sidecars =
            fs::symlink_metadata(&wal_path).is_ok() || fs::symlink_metadata(&shm_path).is_ok();
        let target_is_valid_sqlite = validate_existing_sqlite_path(target_database_path, true)
            .is_ok()
            && backup_database_internal(target_database_path, &rollback_dest, false).is_ok();

        let kind = if target_is_valid_sqlite {
            "sqlite_consistent_snapshot"
        } else if has_target_sidecars {
            return Err(DoctorError::InvalidBackup(
                "cannot safely replace corrupted or non-SQLite target while WAL/SHM sidecars exist"
                    .to_string(),
            ));
        } else {
            validate_lifecycle_path(target_database_path, true)?;
            let mut src_file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(target_database_path)?;
            let mut rb_opts = OpenOptions::new();
            rb_opts.write(true).create_new(true);
            #[cfg(unix)]
            rb_opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
            let mut rb_file = rb_opts.open(&rollback_dest)?;
            std::io::copy(&mut src_file, &mut rb_file)?;
            rb_file.sync_all()?;
            "raw_file_copy_unverified"
        };
        (
            RollbackCleanup {
                path: Some(rollback_dest),
                retain_on_drop: false,
            },
            Some(kind),
        )
    } else {
        (
            RollbackCleanup {
                path: None,
                retain_on_drop: false,
            },
            None,
        )
    };
    if target_initially_existed && file_identity(target_database_path)? != initial_target_id {
        return Err(DoctorError::InvalidBackup(format!(
            "target database path '{}' identity changed during rollback preparation",
            target_database_path.display()
        )));
    }
    let post_rollback_ids =
        capture_target_identity_set(target_database_path, &wal_path, &shm_path)?;

    let stage_dir = tempfile::Builder::new()
        .prefix(".statememory-restore-stage-")
        .tempdir_in(parent)?;
    #[cfg(unix)]
    fs::set_permissions(stage_dir.path(), fs::Permissions::from_mode(0o700))?;
    let staged_target = stage_dir.path().join("staged.db");

    if hooks.fail_stage {
        return Err(DoctorError::InvalidBackup(
            "restore staging fault".to_string(),
        ));
    }

    let staged_target_str = staged_target.to_str().ok_or_else(|| {
        DoctorError::InvalidBackup(
            "temporary restore target path cannot convert to string".to_string(),
        )
    })?;
    src.execute("VACUUM INTO ?;", [staged_target_str])?;
    drop(src);

    #[cfg(unix)]
    fs::set_permissions(&staged_target, fs::Permissions::from_mode(0o600))?;

    // Verify staged database integrity, schema fidelity, and exact logical counts before touching target
    let staged_conn = open_database_read_only(&staged_target)?;
    check_sqlite_integrity_redacted(&staged_conn, "staged restore target")?;
    let staged_counts = validate_database_schema(&staged_conn)?;
    drop(staged_conn);
    if staged_counts != source_counts {
        return Err(DoctorError::InvalidBackup(
            "staged restore logical record counts do not match backup".to_string(),
        ));
    }

    sync_regular_file_nofollow(&staged_target)?;

    if let Some(before_publish) = hooks.before_publish {
        before_publish();
    }

    validate_lifecycle_path(backup_path, true)?;
    validate_lifecycle_path(target_database_path, false)?;
    validate_sidecar_if_present(&wal_path)?;
    validate_sidecar_if_present(&shm_path)?;
    if paths_alias_or_sidecar(backup_path, target_database_path) {
        return Err(DoctorError::InvalidBackup(
            "cannot restore database onto backup file itself or its sidecars".to_string(),
        ));
    }
    ensure_no_orphaned_sidecars(target_database_path, &wal_path, &shm_path)?;
    if file_identity(backup_path)? != initial_source_id {
        return Err(DoctorError::InvalidBackup(format!(
            "backup source '{}' identity changed before restore publication",
            backup_path.display()
        )));
    }
    if !target_initially_existed {
        if sidecar_or_main_exists(target_database_path, &wal_path, &shm_path) {
            return Err(DoctorError::InvalidBackup(format!(
                "target database path '{}' or sidecar appeared before restore publication",
                target_database_path.display()
            )));
        }
    } else {
        let current_target_ids =
            capture_target_identity_set(target_database_path, &wal_path, &shm_path)?;
        if current_target_ids != post_rollback_ids {
            return Err(DoctorError::InvalidBackup(format!(
                "target database path '{}' or sidecar identity changed after rollback preparation",
                target_database_path.display()
            )));
        }
    }

    if hooks.fail_checkpoint {
        return Err(DoctorError::InvalidBackup(
            "target WAL checkpoint fault before replacement".to_string(),
        ));
    }

    // Quiesce target WAL cleanly under allow_replace before touching target; never unlink sidecars first.
    if allow_replace && target_initially_existed {
        let target_has_sidecars =
            fs::symlink_metadata(&wal_path).is_ok() || fs::symlink_metadata(&shm_path).is_ok();
        if target_has_sidecars {
            quiesce_target_wal(target_database_path, &wal_path, &shm_path)?;
            rollback_guard.retain();
        }
    }

    if hooks.fail_publish {
        return Err(DoctorError::InvalidBackup(
            "restore publication fault".to_string(),
        ));
    }

    if allow_replace && target_initially_existed {
        fs::rename(&staged_target, target_database_path)?;
        rollback_guard.retain();
        if fs::symlink_metadata(&wal_path).is_ok() {
            validate_sidecar_if_present(&wal_path)?;
            fs::remove_file(&wal_path)?;
        }
        if fs::symlink_metadata(&shm_path).is_ok() {
            validate_sidecar_if_present(&shm_path)?;
            fs::remove_file(&shm_path)?;
        }
    } else {
        fs::hard_link(&staged_target, target_database_path)?;
        rollback_guard.retain();
    }
    let rollback_path = rollback_guard.finish();
    let _ = stage_dir.close();

    sync_regular_file_nofollow(target_database_path)?;
    let dir_sync_ok = if hooks.fail_post_publish_dir_sync {
        false
    } else {
        sync_directory_nofollow(parent).is_ok()
    };

    let bytes = fs::symlink_metadata(target_database_path)?.len();
    let status = if dir_sync_ok {
        "success"
    } else {
        "published_durability_unconfirmed"
    };

    let mut res_map = json!({
        "status": status,
        "durability_confirmed": dir_sync_ok,
        "restored_from": backup_path.to_string_lossy(),
        "database": target_database_path.to_string_lossy(),
        "bytes": bytes,
    });
    if let Some(rb) = rollback_path {
        res_map["rollback_path"] = json!(rb.to_string_lossy());
    }
    if let Some(kind) = rollback_kind {
        res_map["rollback_kind"] = json!(kind);
    }

    Ok(res_map)
}

/// Controlled dependency fixture for tests whose contract requires healthy prerequisites.
#[cfg(test)]
pub(crate) struct HealthyDependencies {
    previous: Option<std::ffi::OsString>,
    _root: tempfile::TempDir,
}
#[cfg(test)]
impl HealthyDependencies {
    pub(crate) fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for name in ["git", "sqlite3"] {
            let path = root.path().join(name);
            fs::write(
                &path,
                "#!/bin/sh\nprintf 'synthetic dependency version\\n'\n",
            )
            .unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let previous = std::env::var_os("PATH");
        std::env::set_var("PATH", root.path());
        Self {
            previous,
            _root: root,
        }
    }
}
#[cfg(test)]
impl Drop for HealthyDependencies {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var("PATH", value),
            None => std::env::remove_var("PATH"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::initialize_database;
    use crate::v2_storage::initialize_v2_extension;
    use std::path::PathBuf;
    use tempfile::tempdir;

    #[test]
    fn doctor_reports_healthy_on_valid_database() {
        let _dependencies = HealthyDependencies::new();
        let root = tempdir().unwrap();
        let db = root.path().join("statememory.db");
        initialize_database(&db).unwrap();
        initialize_v2_extension(&db).unwrap();

        let report = run_doctor(&db).unwrap();
        assert_eq!(report.status, "healthy");
        assert!(report
            .checks
            .iter()
            .any(|c| c.name == "sqlite_integrity" && c.status == "ok"));
        assert!(report
            .checks
            .iter()
            .any(|c| c.name == "v1_schema_version" && c.status == "ok"));
    }

    #[test]
    fn backup_and_restore_cycle_preserves_database_integrity() {
        let _dependencies = HealthyDependencies::new();
        let root = tempdir().unwrap();
        let src_db = root.path().join("source.db");
        let backup_file = root.path().join("backup.db");
        let restored_db = root.path().join("restored.db");

        initialize_database(&src_db).unwrap();
        initialize_v2_extension(&src_db).unwrap();

        // Backup self rejection
        assert!(backup_database(&src_db, &src_db, false).is_err());

        let backup_res = backup_database(&src_db, &backup_file, false).unwrap();
        assert_eq!(backup_res["status"], "success");
        assert!(backup_file.is_file());

        // Backup replace rejection without flag
        assert!(backup_database(&src_db, &backup_file, false).is_err());
        // Backup replace success with flag
        assert!(backup_database(&src_db, &backup_file, true).is_ok());

        // Restore self rejection
        assert!(restore_database(&backup_file, &backup_file, false).is_err());

        let restore_res = restore_database(&backup_file, &restored_db, false).unwrap();
        assert_eq!(restore_res["status"], "success");
        assert!(restored_db.is_file());

        // Restore replace rejection without flag
        assert!(restore_database(&backup_file, &restored_db, false).is_err());

        // Restore replace success with flag, should produce rollback_path
        let restore_replace_res = restore_database(&backup_file, &restored_db, true).unwrap();
        assert_eq!(restore_replace_res["status"], "success");
        assert!(restore_replace_res["rollback_path"].is_string());
        let rollback = PathBuf::from(restore_replace_res["rollback_path"].as_str().unwrap());
        assert!(rollback.is_file());

        let doc = run_doctor(&restored_db).unwrap();
        assert_eq!(doc.status, "healthy");
    }
}
