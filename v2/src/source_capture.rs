//! Bounded, descriptor-relative observation of regular files only.
use std::{
    fs::{File, Metadata},
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::MetadataExt,
    },
    path::{Component, Path},
};
fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "source-boundary-invalid")
}
fn same(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino() && a.mode() == b.mode()
}
fn open(parent: &File, name: &std::ffi::OsStr, dir: bool) -> io::Result<File> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(name.as_bytes()).map_err(|_| denied())?;
    let flags = libc::O_RDONLY
        | libc::O_NOFOLLOW
        | libc::O_CLOEXEC
        | libc::O_NONBLOCK
        | if dir { libc::O_DIRECTORY } else { 0 };
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}
fn walk_from(mut current: File, relative: &Path) -> io::Result<File> {
    for part in relative.components() {
        match part {
            Component::Normal(name) => current = open(&current, name, true)?,
            _ => return Err(denied()),
        }
    }
    Ok(current)
}
fn walk(root: &Path, relative: &Path) -> io::Result<File> {
    if !root.is_absolute() || relative.is_absolute() {
        return Err(denied());
    }
    let absolute_relative = root.strip_prefix("/").map_err(|_| denied())?;
    let root_fd = walk_from(File::open("/")?, absolute_relative)?;
    walk_from(root_fd, relative)
}
pub fn open_directory(root: &Path, relative: &Path) -> io::Result<File> {
    walk(root, relative)
}
pub fn validate_directory(root: &Path, relative: &Path) -> io::Result<()> {
    walk(root, relative).map(|_| ())
}
pub fn capture(root: &Path, relative: &Path, cap: u64) -> io::Result<Vec<u8>> {
    capture_hook(root, relative, cap, || {})
}
fn capture_hook(
    root: &Path,
    relative: &Path,
    cap: u64,
    hook: impl FnOnce(),
) -> io::Result<Vec<u8>> {
    if !root.is_absolute() || relative.is_absolute() {
        return Err(denied());
    }
    let root_fd = walk(root, Path::new(""))?;
    capture_directory_hook(&root_fd, relative, cap, hook, || walk(root, Path::new("")))
}
/// Capture through a directory already admitted and pinned by the caller. This
/// grants no new roots and never follows relative symlinks.
pub fn capture_from_directory(root: &File, relative: &Path, cap: u64) -> io::Result<Vec<u8>> {
    capture_directory_hook(root, relative, cap, || {}, || root.try_clone())
}
fn capture_directory_hook(
    root_fd: &File,
    relative: &Path,
    cap: u64,
    hook: impl FnOnce(),
    reopen_root: impl Fn() -> io::Result<File>,
) -> io::Result<Vec<u8>> {
    if relative.is_absolute() {
        return Err(denied());
    }
    let parent = relative.parent().unwrap_or(Path::new(""));
    let name = relative.file_name().ok_or_else(denied)?;
    let directory = walk_from(root_fd.try_clone()?, parent)?;
    let directory_before = directory.metadata()?;
    let mut file = open(&directory, name, false)?;
    let before = file.metadata()?;
    if !before.is_file() {
        return Err(denied());
    }
    if before.len() > cap {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    hook();
    let mut bytes = Vec::new();
    (&mut file).take(cap + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    let reopened_dir = walk_from(reopen_root()?, parent).map_err(|_| denied())?;
    let reopened = open(&reopened_dir, name, false).map_err(|_| denied())?;
    if bytes.len() as u64 > cap
        || bytes.len() as u64 != before.len()
        || before.len() != after.len()
        || before.mtime() != after.mtime()
        || before.mtime_nsec() != after.mtime_nsec()
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
        || !same(&before, &after)
        || !same(&before, &reopened.metadata()?)
        || !same(&directory_before, &reopened_dir.metadata()?)
        || !same(&root_fd.metadata()?, &reopen_root()?.metadata()?)
    {
        return Err(denied());
    }
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn root_replacement_and_invalid_directory_boundaries_fail_closed() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("root");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("f"), b"old").unwrap();
        let result = capture_hook(&root, Path::new("f"), 8, || {
            std::fs::rename(&root, base.path().join("old")).unwrap();
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join("f"), b"new").unwrap();
        });
        assert!(result.is_err());
        assert!(open_directory(Path::new("relative"), Path::new("")).is_err());
        assert!(open_directory(&root, Path::new("/etc")).is_err());
    }
    #[test]
    fn replacement_and_growth_fail_closed() {
        for action in 0..3 {
            let root = tempfile::tempdir().unwrap();
            std::fs::create_dir(root.path().join("d")).unwrap();
            let p = root.path().join("d/f");
            std::fs::write(&p, b"old").unwrap();
            let result = capture_hook(root.path(), Path::new("d/f"), 8, || match action {
                0 => {
                    std::fs::rename(&p, root.path().join("old")).unwrap();
                    std::fs::write(&p, b"new").unwrap();
                }
                1 => {
                    std::fs::write(&p, b"growing").unwrap();
                }
                _ => {
                    std::fs::rename(root.path().join("d"), root.path().join("old")).unwrap();
                    std::fs::create_dir(root.path().join("d")).unwrap();
                    std::fs::write(&p, b"new").unwrap();
                }
            });
            assert!(result.is_err());
        }
    }
    #[test]
    fn fifo_rejected_without_waiting() {
        use std::os::unix::ffi::OsStrExt;
        let r = tempfile::tempdir().unwrap();
        let p = r.path().join("fifo");
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(capture(r.path(), Path::new("fifo"), 8).is_err());
    }
}
