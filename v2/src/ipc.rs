use std::env;
use std::fmt;
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerCredentials {
    pub pid: i32,
    pub uid: u32,
    pub gid: u32,
}

#[derive(Debug)]
pub struct IpcSecurityError {
    pub code: &'static str,
}

impl IpcSecurityError {
    fn new(code: &'static str) -> Self {
        Self { code }
    }
}

impl fmt::Display for IpcSecurityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code)
    }
}

impl std::error::Error for IpcSecurityError {}

pub fn secure_runtime_directory(
    base_runtime_dir: Option<&Path>,
) -> Result<PathBuf, IpcSecurityError> {
    let base = match base_runtime_dir {
        Some(path) => path.to_path_buf(),
        None => {
            let raw = env::var("XDG_RUNTIME_DIR")
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| IpcSecurityError::new("xdg_runtime_dir_unavailable"))?;
            PathBuf::from(raw)
        }
    };

    let logiclab = base.join("logiclab");
    let root = logiclab.join("statememory");
    for path in [&logiclab, &root] {
        if is_symlink(path)? {
            return Err(IpcSecurityError::new("runtime_directory_symlink"));
        }
        fs::create_dir_all(path).map_err(|_| IpcSecurityError::new("runtime_directory_invalid"))?;
        if is_symlink(path)? || !path.is_dir() {
            return Err(IpcSecurityError::new("runtime_directory_invalid"));
        }
        let metadata =
            fs::metadata(path).map_err(|_| IpcSecurityError::new("runtime_directory_invalid"))?;
        if metadata.uid() != current_uid() {
            return Err(IpcSecurityError::new("runtime_directory_wrong_owner"));
        }
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|_| IpcSecurityError::new("runtime_directory_invalid"))?;
    }

    Ok(root)
}

pub fn ensure_secure_socket_parent(socket_path: &Path) -> Result<PathBuf, IpcSecurityError> {
    let parent = socket_path
        .parent()
        .ok_or_else(|| IpcSecurityError::new("runtime_directory_invalid"))?;

    if is_symlink(parent)? {
        return Err(IpcSecurityError::new("runtime_directory_symlink"));
    }
    fs::create_dir_all(parent).map_err(|_| IpcSecurityError::new("runtime_directory_invalid"))?;

    if is_symlink(parent)? || !parent.is_dir() {
        return Err(IpcSecurityError::new("runtime_directory_invalid"));
    }

    let metadata =
        fs::metadata(parent).map_err(|_| IpcSecurityError::new("runtime_directory_invalid"))?;
    if metadata.uid() != current_uid() {
        return Err(IpcSecurityError::new("runtime_directory_wrong_owner"));
    }

    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
        .map_err(|_| IpcSecurityError::new("runtime_directory_invalid"))?;
    Ok(parent.to_path_buf())
}

pub fn remove_stale_socket(socket_path: &Path) -> Result<(), IpcSecurityError> {
    let metadata = match fs::symlink_metadata(socket_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(IpcSecurityError::new("socket_path_not_socket")),
    };

    if !metadata.file_type().is_socket() {
        return Err(IpcSecurityError::new("socket_path_not_socket"));
    }
    if metadata.uid() != current_uid() {
        return Err(IpcSecurityError::new("socket_wrong_owner"));
    }

    // Attempt connecting to the socket to check if a process is actively listening.
    // If connection succeeds, the socket is NOT stale; another instance is alive.
    if UnixStream::connect(socket_path).is_ok() {
        return Err(IpcSecurityError::new("instance_already_running"));
    }

    fs::remove_file(socket_path).map_err(|_| IpcSecurityError::new("socket_path_not_socket"))?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn peer_credentials(stream: &UnixStream) -> Result<PeerCredentials, IpcSecurityError> {
    let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;

    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut credentials as *mut _ as *mut libc::c_void,
            &mut length,
        )
    };

    if result != 0 || length as usize != std::mem::size_of::<libc::ucred>() {
        return Err(IpcSecurityError::new("peer_credentials_unavailable"));
    }

    Ok(PeerCredentials {
        pid: credentials.pid,
        uid: credentials.uid,
        gid: credentials.gid,
    })
}

#[cfg(not(target_os = "linux"))]
pub fn peer_credentials(_stream: &UnixStream) -> Result<PeerCredentials, IpcSecurityError> {
    Err(IpcSecurityError::new("unsupported_platform"))
}

pub fn current_uid() -> u32 {
    unsafe { libc::geteuid() }
}

fn is_symlink(path: &Path) -> Result<bool, IpcSecurityError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.file_type().is_symlink()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(IpcSecurityError::new("runtime_directory_invalid")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;
    use tempfile::tempdir;

    #[test]
    fn secure_runtime_directory_is_user_only() {
        let root_dir = tempdir().unwrap();
        let runtime = secure_runtime_directory(Some(root_dir.path())).unwrap();
        assert_eq!(
            runtime,
            root_dir.path().join("logiclab").join("statememory")
        );
        assert_eq!(
            fs::metadata(&runtime).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(fs::metadata(&runtime).unwrap().uid(), current_uid());
    }

    #[test]
    fn secure_runtime_directory_rejects_symlink() {
        let root_dir = tempdir().unwrap();
        let logiclab = root_dir.path().join("logiclab");
        let target = root_dir.path().join("elsewhere");
        fs::create_dir(&logiclab).unwrap();
        fs::create_dir(&target).unwrap();
        symlink(&target, logiclab.join("statememory")).unwrap();

        let error = secure_runtime_directory(Some(root_dir.path())).unwrap_err();
        assert_eq!(error.code, "runtime_directory_symlink");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn peer_credentials_are_kernel_reported_for_local_unix_client() {
        let root_dir = tempdir().unwrap();
        let path = root_dir.path().join("peer.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let client = UnixStream::connect(&path).unwrap();
        let (accepted, _) = listener.accept().unwrap();

        let credentials = peer_credentials(&accepted).unwrap();
        assert_eq!(credentials.uid, current_uid());
        assert_eq!(credentials.pid, std::process::id() as i32);

        drop(client);
    }

    #[test]
    fn remove_stale_socket_distinguishes_active_from_dead_sockets() {
        let root_dir = tempdir().unwrap();
        let path = root_dir.path().join("active.sock");
        let listener = UnixListener::bind(&path).unwrap();

        // Active listener prevents deletion
        let err = remove_stale_socket(&path).unwrap_err();
        assert_eq!(err.code, "instance_already_running");
        assert!(path.exists());

        // Once listener is dropped, socket is dead and safely removed
        drop(listener);
        remove_stale_socket(&path).unwrap();
        assert!(!path.exists());

        // Removing non-existent socket is a safe no-op
        remove_stale_socket(&path).unwrap();

        // Reject regular files as sockets
        let reg_file = root_dir.path().join("regular.txt");
        fs::write(&reg_file, "data").unwrap();
        let err = remove_stale_socket(&reg_file).unwrap_err();
        assert_eq!(err.code, "socket_path_not_socket");
    }
}
