use crate::config::ObserverConfig;
use crate::ipc::secure_runtime_directory;
use crate::storage::{open_database_read_only, StorageError, DEFAULT_BUSY_TIMEOUT};
use crate::v2_storage::initialize_v2_extension;
use crate::BUILD_INFO;
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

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

pub fn run_doctor(database_path: &Path) -> Result<DoctorReport, DoctorError> {
    let mut checks = Vec::new();
    let mut has_error = false;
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

    // 2. Database existence
    if !database_path.is_file() {
        checks.push(DoctorCheck {
            name: "database_exists".to_string(),
            status: "error".to_string(),
            details: format!("database file not found at {}", database_path.display()),
        });
        has_error = true;
    } else {
        checks.push(DoctorCheck {
            name: "database_exists".to_string(),
            status: "ok".to_string(),
            details: format!("found database at {}", database_path.display()),
        });

        // 3. Database permissions
        #[cfg(unix)]
        if let Ok(metadata) = database_path.metadata() {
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

        // 4. PRAGMA integrity_check
        match open_database_read_only(database_path) {
            Ok(conn) => {
                let integrity: Result<String, rusqlite::Error> =
                    conn.query_row("PRAGMA integrity_check;", [], |row| row.get(0));
                match integrity {
                    Ok(val) if val == "ok" => {
                        checks.push(DoctorCheck {
                            name: "sqlite_integrity".to_string(),
                            status: "ok".to_string(),
                            details: "PRAGMA integrity_check passed".to_string(),
                        });
                    }
                    Ok(val) => {
                        checks.push(DoctorCheck {
                            name: "sqlite_integrity".to_string(),
                            status: "error".to_string(),
                            details: format!("PRAGMA integrity_check returned '{val}'"),
                        });
                        has_error = true;
                    }
                    Err(e) => {
                        checks.push(DoctorCheck {
                            name: "sqlite_integrity".to_string(),
                            status: "error".to_string(),
                            details: format!("failed to run integrity check: {e}"),
                        });
                        has_error = true;
                    }
                }

                // 5. Schema versions
                let v1_version: Result<i64, _> =
                    conn.query_row("SELECT version FROM schema_version LIMIT 1;", [], |row| {
                        row.get(0)
                    });
                match v1_version {
                    Ok(3) | Ok(4) => {
                        let v = v1_version.unwrap_or(4);
                        checks.push(DoctorCheck {
                            name: "v1_schema_version".to_string(),
                            status: "ok".to_string(),
                            details: format!("V1 schema_version is {v}"),
                        });
                    }
                    Ok(v) => {
                        checks.push(DoctorCheck {
                            name: "v1_schema_version".to_string(),
                            status: "error".to_string(),
                            details: format!("unexpected V1 schema version {v}, expected 3 or 4"),
                        });
                        has_error = true;
                    }
                    Err(e) => {
                        checks.push(DoctorCheck {
                            name: "v1_schema_version".to_string(),
                            status: "error".to_string(),
                            details: format!("failed to query schema_version: {e}"),
                        });
                        has_error = true;
                    }
                }

                // V2 schema version
                let v2_version: Result<i64, _> = conn.query_row(
                    "SELECT version FROM v2_schema_version LIMIT 1;",
                    [],
                    |row| row.get(0),
                );
                match v2_version {
                    Ok(v) if (1..=4).contains(&v) => {
                        checks.push(DoctorCheck {
                            name: "v2_schema_version".to_string(),
                            status: "ok".to_string(),
                            details: format!("V2 extension schema version is {v}"),
                        });
                    }
                    Ok(v) => {
                        checks.push(DoctorCheck {
                            name: "v2_schema_version".to_string(),
                            status: "warning".to_string(),
                            details: format!("unexpected V2 schema version {v}"),
                        });
                        has_warning = true;
                    }
                    Err(e) => {
                        checks.push(DoctorCheck {
                            name: "v2_schema_version".to_string(),
                            status: "warning".to_string(),
                            details: format!(
                                "V2 extension schema table not found or uninitialized: {e}"
                            ),
                        });
                        has_warning = true;
                    }
                }
            }
            Err(e) => {
                checks.push(DoctorCheck {
                    name: "sqlite_open".to_string(),
                    status: "error".to_string(),
                    details: format!("failed to open database read-only: {e}"),
                });
                has_error = true;
            }
        }
    }

    // 6. Runtime directory permissions
    if let Ok(runtime_dir) = secure_runtime_directory(None) {
        #[cfg(unix)]
        if let Ok(metadata) = runtime_dir.metadata() {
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

pub fn backup_database(
    database_path: &Path,
    destination_path: &Path,
    allow_replace: bool,
) -> Result<Value, DoctorError> {
    let _op_lock = crate::database_lock::acquire_operation_lock(database_path)
        .map_err(|e| DoctorError::InvalidBackup(e.to_string()))?;

    backup_database_internal(database_path, destination_path, allow_replace)
}

pub fn backup_database_internal(
    database_path: &Path,
    destination_path: &Path,
    allow_replace: bool,
) -> Result<Value, DoctorError> {
    if !database_path.is_file() {
        return Err(DoctorError::Storage(StorageError::Invalid(
            "database file not found",
        )));
    }

    if database_path == destination_path
        || (database_path.exists()
            && destination_path.exists()
            && fs::canonicalize(database_path).ok() == fs::canonicalize(destination_path).ok())
    {
        return Err(DoctorError::InvalidBackup(
            "cannot backup database onto itself".to_string(),
        ));
    }

    if destination_path.exists() && !allow_replace {
        return Err(DoctorError::InvalidBackup(format!(
            "destination path '{}' already exists; specify allow_replace to overwrite",
            destination_path.display()
        )));
    }

    let parent = destination_path.parent().ok_or_else(|| {
        DoctorError::InvalidBackup("destination path has no parent directory".to_string())
    })?;
    fs::create_dir_all(parent)?;

    // Unique temporary path in the same filesystem directory to enable atomic rename
    let pid = std::process::id();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_destination = parent.join(format!(".statememory-backup-tmp-{pid}-{nonce}.db"));

    if temp_destination.exists() {
        let _ = fs::remove_file(&temp_destination);
    }

    let src = Connection::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    src.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;
    let temp_dest_str = temp_destination.to_str().ok_or_else(|| {
        DoctorError::InvalidBackup(
            "temporary destination path cannot convert to string".to_string(),
        )
    })?;

    let backup_res = src.execute("VACUUM INTO ?;", [temp_dest_str]);
    drop(src);
    if let Err(err) = backup_res {
        let _ = fs::remove_file(&temp_destination);
        return Err(DoctorError::Sqlite(err));
    }

    #[cfg(unix)]
    let _ = fs::set_permissions(&temp_destination, fs::Permissions::from_mode(0o600));

    // Verify integrity of created backup in temp location
    let dst = Connection::open_with_flags(&temp_destination, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    dst.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;
    let integrity: String = dst.query_row("PRAGMA integrity_check;", [], |r| r.get(0))?;
    drop(dst);

    if integrity != "ok" {
        let _ = fs::remove_file(&temp_destination);
        return Err(DoctorError::InvalidBackup(format!(
            "backup integrity check failed: {integrity}"
        )));
    }

    // Atomic publication
    fs::rename(&temp_destination, destination_path).map_err(|e| {
        let _ = fs::remove_file(&temp_destination);
        DoctorError::Io(e)
    })?;

    #[cfg(unix)]
    let _ = fs::set_permissions(destination_path, fs::Permissions::from_mode(0o600));

    // Call fsync on destination before reporting success
    if let Ok(file) = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(destination_path)
    {
        let _ = file.sync_all();
    }

    let bytes = fs::metadata(destination_path).map(|m| m.len()).unwrap_or(0);

    Ok(json!({
        "status": "success",
        "source": database_path.to_string_lossy(),
        "destination": destination_path.to_string_lossy(),
        "bytes": bytes,
        "integrity": integrity,
    }))
}

pub fn restore_database(
    backup_path: &Path,
    target_database_path: &Path,
    allow_replace: bool,
) -> Result<Value, DoctorError> {
    // Assert isolation: never restore over protected production path
    crate::config::assert_dev_isolation(target_database_path)
        .map_err(|e| DoctorError::InvalidBackup(e.to_string()))?;

    if !backup_path.is_file() {
        return Err(DoctorError::InvalidBackup(format!(
            "backup file not found at {}",
            backup_path.display()
        )));
    }

    if backup_path == target_database_path
        || (backup_path.exists()
            && target_database_path.exists()
            && fs::canonicalize(backup_path).ok() == fs::canonicalize(target_database_path).ok())
    {
        return Err(DoctorError::InvalidBackup(
            "cannot restore database onto backup file itself".to_string(),
        ));
    }

    if target_database_path.exists() && !allow_replace {
        return Err(DoctorError::InvalidBackup(format!(
            "target database path '{}' already exists; specify allow_replace to overwrite",
            target_database_path.display()
        )));
    }

    // Pre-validate backup
    let src = Connection::open_with_flags(backup_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    src.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;
    let integrity: String = src.query_row("PRAGMA integrity_check;", [], |r| r.get(0))?;
    if integrity != "ok" {
        return Err(DoctorError::InvalidBackup(format!(
            "backup failed PRAGMA integrity_check: {integrity}"
        )));
    }

    let v1_version: i64 =
        src.query_row("SELECT version FROM schema_version LIMIT 1;", [], |r| {
            r.get(0)
        })?;
    if !matches!(v1_version, 3 | 4) {
        return Err(DoctorError::InvalidBackup(format!(
            "unexpected v1 schema version {v1_version}; expected 3 or 4"
        )));
    }

    let parent = target_database_path.parent().ok_or_else(|| {
        DoctorError::InvalidBackup("target database path has no parent directory".to_string())
    })?;
    fs::create_dir_all(parent)?;

    // Acquire exclusive maintenance lock before touching target database
    let _maint_lock = crate::database_lock::acquire_maintenance_lock(target_database_path, true)
        .map_err(|e| DoctorError::InvalidBackup(e.to_string()))?;

    // Unique temporary path for atomic restore
    let pid = std::process::id();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    // If target exists, take a consistent SQLite rollback backup before replacing
    let rollback_path = if target_database_path.exists() {
        let rollback_dest = parent.join(format!(".statememory-rollback-{pid}-{nonce}.db"));
        backup_database_internal(target_database_path, &rollback_dest, true)?;
        #[cfg(unix)]
        let _ = fs::set_permissions(&rollback_dest, fs::Permissions::from_mode(0o600));
        Some(rollback_dest)
    } else {
        None
    };

    let temp_target = parent.join(format!(".statememory-restore-tmp-{pid}-{nonce}.db"));

    if temp_target.exists() {
        let _ = fs::remove_file(&temp_target);
    }

    let temp_target_str = temp_target.to_str().ok_or_else(|| {
        DoctorError::InvalidBackup(
            "temporary restore target path cannot convert to string".to_string(),
        )
    })?;

    let restore_res = src.execute("VACUUM INTO ?;", [temp_target_str]);
    drop(src);
    if let Err(err) = restore_res {
        let _ = fs::remove_file(&temp_target);
        return Err(DoctorError::Sqlite(err));
    }

    #[cfg(unix)]
    let _ = fs::set_permissions(&temp_target, fs::Permissions::from_mode(0o600));

    if let Err(err) = initialize_v2_extension(&temp_target) {
        let _ = fs::remove_file(&temp_target);
        return Err(DoctorError::Storage(err));
    }

    // Checkpoint and clean up any stale WAL/SHM sidecars of target database before replacement
    if target_database_path.exists() {
        if let Ok(conn) =
            Connection::open_with_flags(target_database_path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }
    let wal_path = PathBuf::from(format!("{}-wal", target_database_path.to_string_lossy()));
    let shm_path = PathBuf::from(format!("{}-shm", target_database_path.to_string_lossy()));
    if wal_path.exists() {
        let _ = fs::remove_file(&wal_path);
    }
    if shm_path.exists() {
        let _ = fs::remove_file(&shm_path);
    }

    // Atomic publication to target
    fs::rename(&temp_target, target_database_path).map_err(|e| {
        let _ = fs::remove_file(&temp_target);
        DoctorError::Io(e)
    })?;

    #[cfg(unix)]
    let _ = fs::set_permissions(target_database_path, fs::Permissions::from_mode(0o600));

    // Call fsync on restored database
    if let Ok(file) = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(target_database_path)
    {
        let _ = file.sync_all();
    }

    // Call fsync on parent directory to ensure directory entry durability
    if let Ok(dir_file) = fs::File::open(parent) {
        let _ = dir_file.sync_all();
    }

    let bytes = fs::metadata(target_database_path)
        .map(|m| m.len())
        .unwrap_or(0);

    let mut res_map = json!({
        "status": "success",
        "restored_from": backup_path.to_string_lossy(),
        "database": target_database_path.to_string_lossy(),
        "bytes": bytes,
    });
    if let Some(rb) = rollback_path {
        res_map["rollback_path"] = json!(rb.to_string_lossy());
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
