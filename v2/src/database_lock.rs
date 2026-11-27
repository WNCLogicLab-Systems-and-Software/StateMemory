use std::fmt;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum DatabaseLockError {
    ResidentAlreadyRunning(String),
    OperationInProgress(String),
    MaintenanceInProgress(String),
    Io(std::io::Error),
}

impl fmt::Display for DatabaseLockError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ResidentAlreadyRunning(msg) => {
                write!(formatter, "Resident observer already running: {msg}")
            }
            Self::OperationInProgress(msg) => {
                write!(formatter, "Active database operations in progress: {msg}")
            }
            Self::MaintenanceInProgress(msg) => {
                write!(formatter, "Database maintenance in progress: {msg}")
            }
            Self::Io(err) => write!(formatter, "Database lock I/O error: {err}"),
        }
    }
}

impl std::error::Error for DatabaseLockError {}

impl From<std::io::Error> for DatabaseLockError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

fn canonical_lock_base(database_path: &Path) -> PathBuf {
    if let Ok(canon) = database_path.canonicalize() {
        canon
    } else if let Some(parent) = database_path.parent() {
        let canon_parent = parent
            .canonicalize()
            .unwrap_or_else(|_| parent.to_path_buf());
        let file_name = database_path.file_name().unwrap_or_default();
        canon_parent.join(file_name)
    } else {
        database_path.to_path_buf()
    }
}

fn open_and_verify_lockfile(path: &Path) -> Result<File, std::io::Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    loop {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;

        #[cfg(unix)]
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));

        // Inode check to prevent unlinking/replacement race
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let fd_meta = file.metadata()?;
            let path_meta = match std::fs::metadata(path) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            if fd_meta.dev() == path_meta.dev() && fd_meta.ino() == path_meta.ino() {
                return Ok(file);
            }
            // File was replaced underneath; retry open
            continue;
        }

        #[cfg(not(unix))]
        return Ok(file);
    }
}

/// Represents exclusive ownership of the resident observer daemon for a database instance.
#[derive(Debug)]
pub struct ResidentLock {
    _file: File,
    pub path: PathBuf,
}

impl Drop for ResidentLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::flock(self._file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Acquires exclusive resident daemon ownership. Fails immediately if another resident observer is active.
pub fn acquire_resident_lock(database_path: &Path) -> Result<ResidentLock, DatabaseLockError> {
    let base = canonical_lock_base(database_path);
    let lock_path = PathBuf::from(format!("{}.resident.lock", base.to_string_lossy()));
    let file = open_and_verify_lockfile(&lock_path)?;

    #[cfg(unix)]
    unsafe {
        let fd = file.as_raw_fd();
        let ret = libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB);
        if ret != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                || err.raw_os_error() == Some(libc::EAGAIN)
            {
                return Err(DatabaseLockError::ResidentAlreadyRunning(format!(
                    "lockfile at {} is held by another process",
                    lock_path.display()
                )));
            }
            return Err(DatabaseLockError::Io(err));
        }
    }

    use std::io::Write;
    let mut file_mut = &file;
    let _ = writeln!(file_mut, "{}", std::process::id());
    let _ = file.sync_all();

    Ok(ResidentLock {
        _file: file,
        path: lock_path,
    })
}

/// Shared lock representing an active coordinated operation (scan, reconcile, observer round).
#[derive(Debug)]
pub struct OperationLock {
    _file: File,
    pub path: PathBuf,
}

impl Drop for OperationLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::flock(self._file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Acquires a shared operation lock. Fails if exclusive maintenance is currently active.
pub fn acquire_operation_lock(database_path: &Path) -> Result<OperationLock, DatabaseLockError> {
    let base = canonical_lock_base(database_path);
    let lock_path = PathBuf::from(format!("{}.maint.lock", base.to_string_lossy()));
    let file = open_and_verify_lockfile(&lock_path)?;

    #[cfg(unix)]
    unsafe {
        let fd = file.as_raw_fd();
        let ret = libc::flock(fd, libc::LOCK_SH | libc::LOCK_NB);
        if ret != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                || err.raw_os_error() == Some(libc::EAGAIN)
            {
                return Err(DatabaseLockError::MaintenanceInProgress(format!(
                    "exclusive maintenance lock is held at {}",
                    lock_path.display()
                )));
            }
            return Err(DatabaseLockError::Io(err));
        }
    }

    Ok(OperationLock {
        _file: file,
        path: lock_path,
    })
}

/// Exclusive lock representing maintenance operations (restore, migration, purge).
#[derive(Debug)]
pub struct MaintenanceLock {
    _maint_file: File,
    _resident_file: Option<File>,
    pub path: PathBuf,
}

impl Drop for MaintenanceLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            if let Some(ref res) = self._resident_file {
                libc::flock(res.as_raw_fd(), libc::LOCK_UN);
            }
            libc::flock(self._maint_file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Acquires exclusive maintenance ownership.
/// If `require_resident_inactive` is true, acquires and HOLDS the exclusive resident lock
/// throughout maintenance to prevent resident observers from starting.
pub fn acquire_maintenance_lock(
    database_path: &Path,
    require_resident_inactive: bool,
) -> Result<MaintenanceLock, DatabaseLockError> {
    let base = canonical_lock_base(database_path);

    let resident_file = if require_resident_inactive {
        let resident_lock_path = PathBuf::from(format!("{}.resident.lock", base.to_string_lossy()));
        let res_file = open_and_verify_lockfile(&resident_lock_path)?;
        #[cfg(unix)]
        unsafe {
            let fd = res_file.as_raw_fd();
            let ret = libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB);
            if ret != 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                    || err.raw_os_error() == Some(libc::EAGAIN)
                {
                    return Err(DatabaseLockError::ResidentAlreadyRunning(format!(
                        "cannot perform maintenance: resident observer is actively running on {}",
                        base.display()
                    )));
                }
                return Err(DatabaseLockError::Io(err));
            }
        }
        Some(res_file)
    } else {
        None
    };

    let lock_path = PathBuf::from(format!("{}.maint.lock", base.to_string_lossy()));
    let file = open_and_verify_lockfile(&lock_path)?;

    #[cfg(unix)]
    unsafe {
        let fd = file.as_raw_fd();
        let ret = libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB);
        if ret != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                || err.raw_os_error() == Some(libc::EAGAIN)
            {
                return Err(DatabaseLockError::OperationInProgress(format!(
                    "cannot acquire exclusive maintenance lock: active operations running at {}",
                    lock_path.display()
                )));
            }
            return Err(DatabaseLockError::Io(err));
        }
    }

    Ok(MaintenanceLock {
        _maint_file: file,
        _resident_file: resident_file,
        path: lock_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn resident_lock_rejects_duplicate_instance() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("test.db");

        let lock1 = acquire_resident_lock(&db).expect("first resident lock should succeed");
        let lock2_res = acquire_resident_lock(&db);
        assert!(
            lock2_res.is_err(),
            "second resident lock on same db must fail"
        );
        match lock2_res.unwrap_err() {
            DatabaseLockError::ResidentAlreadyRunning(_) => {}
            other => panic!("expected ResidentAlreadyRunning, got {other:?}"),
        }

        drop(lock1);
        let lock3 = acquire_resident_lock(&db).expect("after drop, resident lock should succeed");
        drop(lock3);
    }

    #[test]
    fn operations_coexist_with_each_other_and_resident() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("test.db");

        let _res_lock = acquire_resident_lock(&db).unwrap();
        let op1 =
            acquire_operation_lock(&db).expect("op1 should succeed while resident is running");
        let op2 = acquire_operation_lock(&db).expect("op2 should coexist with op1 and resident");

        drop(op1);
        drop(op2);
    }

    #[test]
    fn maintenance_lock_conflicts_with_active_operations() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("test.db");

        let op = acquire_operation_lock(&db).unwrap();
        let maint_res = acquire_maintenance_lock(&db, false);
        assert!(maint_res.is_err());
        match maint_res.unwrap_err() {
            DatabaseLockError::OperationInProgress(_) => {}
            other => panic!("expected OperationInProgress, got {other:?}"),
        }

        drop(op);
        let maint = acquire_maintenance_lock(&db, false).unwrap();
        let op_after = acquire_operation_lock(&db);
        assert!(op_after.is_err());
        match op_after.unwrap_err() {
            DatabaseLockError::MaintenanceInProgress(_) => {}
            other => panic!("expected MaintenanceInProgress, got {other:?}"),
        }
        drop(maint);
    }

    #[test]
    fn maintenance_verifies_resident_inactivity_when_requested() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("test.db");

        let _res = acquire_resident_lock(&db).unwrap();
        let maint_res = acquire_maintenance_lock(&db, true);
        assert!(maint_res.is_err());
        match maint_res.unwrap_err() {
            DatabaseLockError::ResidentAlreadyRunning(_) => {}
            other => panic!("expected ResidentAlreadyRunning, got {other:?}"),
        }
    }
}
