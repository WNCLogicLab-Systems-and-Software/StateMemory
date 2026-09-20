use std::collections::HashMap;
use std::ffi::CString;
use std::io;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub const IN_ACCESS: u32 = 0x0000_0001;
pub const IN_MODIFY: u32 = 0x0000_0002;
pub const IN_ATTRIB: u32 = 0x0000_0004;
pub const IN_CLOSE_WRITE: u32 = 0x0000_0008;
pub const IN_MOVED_FROM: u32 = 0x0000_0040;
pub const IN_MOVED_TO: u32 = 0x0000_0080;
pub const IN_CREATE: u32 = 0x0000_0100;
pub const IN_DELETE: u32 = 0x0000_0200;
pub const IN_DELETE_SELF: u32 = 0x0000_0400;
pub const IN_MOVE_SELF: u32 = 0x0000_0800;
pub const IN_IGNORED: u32 = 0x0000_8000;

pub const DEFAULT_WATCH_MASK: u32 = IN_CLOSE_WRITE
    | IN_ATTRIB
    | IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_CREATE
    | IN_DELETE
    | IN_DELETE_SELF
    | IN_MOVE_SELF;

const HEADER_BYTES: usize = 16;
const READ_BUFFER_BYTES: usize = 65_536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InotifyEvent {
    pub wd: i32,
    pub mask: u32,
    pub cookie: u32,
    pub name: String,
    pub path: PathBuf,
}

pub struct LinuxInotify {
    fd: RawFd,
    paths: HashMap<i32, PathBuf>,
}

impl LinuxInotify {
    #[cfg(target_os = "linux")]
    pub fn new() -> io::Result<Self> {
        let fd = unsafe { libc::inotify_init1(libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            fd,
            paths: HashMap::new(),
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn new() -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unsupported_platform",
        ))
    }

    #[cfg(target_os = "linux")]
    pub fn add_watch(&mut self, path: &Path, mask: u32) -> io::Result<i32> {
        let encoded = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
        let wd = unsafe { libc::inotify_add_watch(self.fd, encoded.as_ptr(), mask) };
        if wd < 0 {
            return Err(io::Error::last_os_error());
        }
        self.paths.insert(wd, path.to_path_buf());
        Ok(wd)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn add_watch(&mut self, _path: &Path, _mask: u32) -> io::Result<i32> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unsupported_platform",
        ))
    }

    #[cfg(target_os = "linux")]
    pub fn read(&mut self, timeout_ms: i32) -> io::Result<Vec<InotifyEvent>> {
        if self.fd < 0 {
            return Ok(Vec::new());
        }

        let mut descriptor = libc::pollfd {
            fd: self.fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let poll_result =
            unsafe { libc::poll(&mut descriptor as *mut libc::pollfd, 1, timeout_ms.max(0)) };
        if poll_result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(Vec::new());
            }
            return Err(error);
        }
        if poll_result == 0 || descriptor.revents & libc::POLLIN == 0 {
            return Ok(Vec::new());
        }

        let mut buffer = vec![0_u8; READ_BUFFER_BYTES];
        let read = unsafe {
            libc::read(
                self.fd,
                buffer.as_mut_ptr() as *mut libc::c_void,
                buffer.len(),
            )
        };
        if read < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(Vec::new());
            }
            return Err(error);
        }

        let mut events = Vec::new();
        let mut offset = 0usize;
        let length = read as usize;
        while offset + HEADER_BYTES <= length {
            let wd = i32::from_ne_bytes(buffer[offset..offset + 4].try_into().unwrap());
            let mask = u32::from_ne_bytes(buffer[offset + 4..offset + 8].try_into().unwrap());
            let cookie =
                u32::from_ne_bytes(buffer[offset + 8..offset + 12].try_into().unwrap());
            let name_length =
                u32::from_ne_bytes(buffer[offset + 12..offset + 16].try_into().unwrap()) as usize;
            offset += HEADER_BYTES;

            let end = offset.saturating_add(name_length);
            if end > length {
                break;
            }

            let raw_name = &buffer[offset..end];
            offset = end;
            let name_bytes = raw_name
                .split(|byte| *byte == 0)
                .next()
                .unwrap_or_default();
            let name = String::from_utf8_lossy(name_bytes).into_owned();
            let root = self
                .paths
                .get(&wd)
                .cloned()
                .unwrap_or_else(|| PathBuf::from("."));
            let path = if name.is_empty() {
                root
            } else {
                root.join(&name)
            };

            events.push(InotifyEvent {
                wd,
                mask,
                cookie,
                name,
                path,
            });
        }

        Ok(events)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn read(&mut self, _timeout_ms: i32) -> io::Result<Vec<InotifyEvent>> {
        Ok(Vec::new())
    }

    pub fn close(&mut self) {
        if self.fd < 0 {
            return;
        }
        unsafe {
            libc::close(self.fd);
        }
        self.fd = -1;
        self.paths.clear();
    }
}

impl Drop for LinuxInotify {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn reports_bounded_created_file_path() {
        let root = tempdir().unwrap();
        let mut watcher = LinuxInotify::new().unwrap();
        watcher
            .add_watch(root.path(), IN_CREATE | IN_CLOSE_WRITE)
            .unwrap();

        let target = root.path().join("changed.txt");
        fs::write(&target, "changed").unwrap();
        let events = watcher.read(1_000).unwrap();

        assert!(events.iter().any(|event| event.path == target));
    }
}
