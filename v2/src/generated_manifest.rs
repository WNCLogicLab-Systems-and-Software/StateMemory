use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(unix)]
use std::ffi::CString;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MANIFEST_FILENAME: &str = ".statememory-manifest.json";
pub const MANIFEST_LOCK_FILENAME: &str = ".statememory-manifest.lock";
pub const TEMP_FILE_PREFIX: &str = ".statememory-tmp-";
pub const CURRENT_MANIFEST_VERSION: u32 = 1;

static TEMP_NONCE_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum GeneratedError {
    IsolationViolation(String),
    UnsafePath { path: PathBuf, reason: String },
    SymlinkEscape { path: PathBuf },
    CorruptManifest { path: PathBuf, reason: String },
    Io(std::io::Error),
}

impl fmt::Display for GeneratedError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsolationViolation(msg) => write!(formatter, "isolation violation: {msg}"),
            Self::UnsafePath { path, reason } => {
                write!(
                    formatter,
                    "unsafe generated path '{}': {reason}",
                    path.display()
                )
            }
            Self::SymlinkEscape { path } => {
                write!(
                    formatter,
                    "symbolic-link escape rejected at '{}'",
                    path.display()
                )
            }
            Self::CorruptManifest { path, reason } => {
                write!(
                    formatter,
                    "corrupt generated manifest '{}': {reason}",
                    path.display()
                )
            }
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for GeneratedError {}

impl From<std::io::Error> for GeneratedError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<GeneratedError> for std::io::Error {
    fn from(value: GeneratedError) -> Self {
        match value {
            GeneratedError::IsolationViolation(msg) => {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, msg)
            }
            GeneratedError::UnsafePath { .. } | GeneratedError::SymlinkEscape { .. } => {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, value.to_string())
            }
            GeneratedError::CorruptManifest { .. } => {
                std::io::Error::new(std::io::ErrorKind::InvalidData, value.to_string())
            }
            GeneratedError::Io(err) => err,
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestFileEntry {
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub uncommitted_create: bool,
    pub generated_at: String,
    pub resource_identity: String,
    pub profile: String,
    pub schema_version: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StagedTempPhase {
    Proposed,
    Created,
    Synced,
}

fn default_temp_phase() -> StagedTempPhase {
    StagedTempPhase::Proposed
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StagedTempEntry {
    pub target_key: String,
    pub expected_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staging_nonce: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dev: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ino: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_dev: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_ino: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ctime_sec: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ctime_nsec: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_partial_sha256: Option<String>,
    #[serde(default = "default_temp_phase")]
    pub phase: StagedTempPhase,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PreservedTempArtifact {
    pub target_key: String,
    pub reason: String,
    pub detected_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dev: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ino: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeneratedManifest {
    pub manifest_version: u32,
    pub generator: String,
    pub updated_at: String,
    pub files: BTreeMap<String, ManifestFileEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub staged_temps: BTreeMap<String, StagedTempEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved_temp_artifacts: BTreeMap<String, PreservedTempArtifact>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    Written,
    Unchanged,
    PreservedUserModification,
    PreservedUnmanifested,
}

impl WriteOutcome {
    pub fn is_managed(self) -> bool {
        matches!(self, Self::Written | Self::Unchanged)
    }

    pub fn is_conflict(self) -> bool {
        matches!(
            self,
            Self::PreservedUserModification | Self::PreservedUnmanifested
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    HumanModifiedGeneratedFile,
    UnmanifestedExistingFile,
    AmbiguousStagedTempFile,
    DisabledProfilePreservedInHumanFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnershipConflict {
    pub relative_path: String,
    pub full_path: PathBuf,
    pub kind: ConflictKind,
    pub reason: Option<String>,
}

pub fn exclude_conflicted_paths(
    generated_root: &Path,
    paths: &mut Vec<PathBuf>,
    conflicts: &[OwnershipConflict],
) {
    if conflicts.is_empty() {
        return;
    }
    let conflict_keys: BTreeSet<&str> = conflicts
        .iter()
        .filter(|conflict| {
            matches!(
                conflict.kind,
                ConflictKind::HumanModifiedGeneratedFile | ConflictKind::UnmanifestedExistingFile
            )
        })
        .map(|conflict| conflict.relative_path.as_str())
        .collect();
    if conflict_keys.is_empty() {
        return;
    }
    paths.retain(|path| {
        let Ok(rel) = path.strip_prefix(generated_root) else {
            return true;
        };
        let key = normalize_rel_path(rel);
        !conflict_keys.contains(key.as_str())
    });
}

pub fn utc_now() -> String {
    let now: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
    now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl Default for GeneratedManifest {
    fn default() -> Self {
        Self {
            manifest_version: CURRENT_MANIFEST_VERSION,
            generator: "statememory-v2".to_owned(),
            updated_at: utc_now(),
            files: BTreeMap::new(),
            staged_temps: BTreeMap::new(),
            preserved_temp_artifacts: BTreeMap::new(),
        }
    }
}

pub fn normalize_rel_path(path: &Path) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        if let Component::Normal(p) = comp {
            parts.push(p.to_string_lossy().into_owned());
        }
    }
    parts.join("/")
}

pub fn compute_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn open_regular_file_nofollow(path: &Path) -> std::io::Result<File> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "path is not a regular non-symlink file",
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let file = opts.open(path)?;
    let fd_meta = file.metadata()?;
    if !fd_meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "opened handle is not a regular file",
        ));
    }
    #[cfg(unix)]
    if meta.dev() != fd_meta.dev() || meta.ino() != fd_meta.ino() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "file identity changed during open",
        ));
    }
    Ok(file)
}

fn read_regular_bytes_nofollow(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = open_regular_file_nofollow(path)?;
    let mut buffer = Vec::new();
    file.read_to_end(&mut buffer)?;
    Ok(buffer)
}

pub fn compute_file_sha256(path: &Path) -> std::io::Result<String> {
    let mut file = open_regular_file_nofollow(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 16384];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn check_no_parent_dir(path: &Path) -> Result<(), GeneratedError> {
    if path.as_os_str().is_empty() {
        return Err(GeneratedError::UnsafePath {
            path: path.to_path_buf(),
            reason: "path must not be empty".to_owned(),
        });
    }
    for component in path.components() {
        if matches!(component, Component::ParentDir) {
            return Err(GeneratedError::UnsafePath {
                path: path.to_path_buf(),
                reason: "parent directory traversal ('..') is forbidden".to_owned(),
            });
        }
    }
    Ok(())
}

fn normalize_absolute_without_parent_dirs(path: &Path) -> Result<PathBuf, GeneratedError> {
    check_no_parent_dir(path)?;
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut clean = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::Prefix(p) => clean.push(p.as_os_str()),
            Component::RootDir => clean.push(Component::RootDir.as_os_str()),
            Component::Normal(p) => clean.push(p),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(GeneratedError::UnsafePath {
                    path: path.to_path_buf(),
                    reason: "parent directory traversal ('..') is forbidden".to_owned(),
                });
            }
        }
    }
    Ok(clean)
}

fn is_reserved_generated_leaf(name: &str) -> bool {
    name == MANIFEST_FILENAME
        || name == MANIFEST_LOCK_FILENAME
        || name.starts_with(TEMP_FILE_PREFIX)
}

pub fn validate_generated_root(
    generated_root: &Path,
    create_if_missing: bool,
) -> Result<Option<(PathBuf, PathBuf)>, GeneratedError> {
    crate::config::assert_dev_isolation(generated_root)
        .map_err(|e| GeneratedError::IsolationViolation(e.to_string()))?;

    let abs_root = normalize_absolute_without_parent_dirs(generated_root)?;

    // Determine trusted base prefix for temp directories while still checking
    // every component created/traversed under it.
    let temp_base = std::env::temp_dir();
    let norm_temp = normalize_absolute_without_parent_dirs(&temp_base).ok();
    let var_tmp = PathBuf::from("/var/tmp");

    let (mut cur, remainder) = if let Some(ref nt) = norm_temp {
        if let Ok(rem) = abs_root.strip_prefix(nt) {
            let canon_temp = fs::canonicalize(nt).unwrap_or_else(|_| nt.clone());
            (canon_temp, rem.to_path_buf())
        } else if let Ok(rem) = abs_root.strip_prefix(&var_tmp) {
            let canon_vt = fs::canonicalize(&var_tmp).unwrap_or_else(|_| var_tmp.clone());
            (canon_vt, rem.to_path_buf())
        } else {
            (
                PathBuf::from("/"),
                abs_root
                    .strip_prefix("/")
                    .unwrap_or(&abs_root)
                    .to_path_buf(),
            )
        }
    } else if let Ok(rem) = abs_root.strip_prefix(&var_tmp) {
        let canon_vt = fs::canonicalize(&var_tmp).unwrap_or_else(|_| var_tmp.clone());
        (canon_vt, rem.to_path_buf())
    } else {
        (
            PathBuf::from("/"),
            abs_root
                .strip_prefix("/")
                .unwrap_or(&abs_root)
                .to_path_buf(),
        )
    };

    for comp in remainder.components() {
        let Component::Normal(seg) = comp else {
            continue;
        };
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(GeneratedError::SymlinkEscape { path: cur });
                }
                if !meta.is_dir() {
                    return Err(GeneratedError::UnsafePath {
                        path: cur,
                        reason: "path component is not a directory".to_owned(),
                    });
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if !create_if_missing {
                    return Ok(None);
                }
                match fs::create_dir(&cur) {
                    Ok(()) => {}
                    Err(create_err) if create_err.kind() == std::io::ErrorKind::AlreadyExists => {
                        let meta = fs::symlink_metadata(&cur)?;
                        if meta.file_type().is_symlink() {
                            return Err(GeneratedError::SymlinkEscape { path: cur });
                        }
                        if !meta.is_dir() {
                            return Err(GeneratedError::UnsafePath {
                                path: cur,
                                reason: "path component is not a directory".to_owned(),
                            });
                        }
                    }
                    Err(create_err) => return Err(GeneratedError::Io(create_err)),
                }
            }
            Err(err) => return Err(GeneratedError::Io(err)),
        }
    }

    let root_meta = fs::symlink_metadata(&cur)?;
    if root_meta.file_type().is_symlink() {
        return Err(GeneratedError::SymlinkEscape { path: cur });
    }
    if !root_meta.is_dir() {
        return Err(GeneratedError::UnsafePath {
            path: cur,
            reason: "generated root is not a directory".to_owned(),
        });
    }

    let canonical_root = fs::canonicalize(&cur)?;
    #[cfg(unix)]
    {
        let canon_meta = fs::metadata(&canonical_root)?;
        if root_meta.dev() != canon_meta.dev() || root_meta.ino() != canon_meta.ino() {
            return Err(GeneratedError::SymlinkEscape { path: cur });
        }
    }

    Ok(Some((cur, canonical_root)))
}

fn validate_relative_target(
    abs_root: &Path,
    raw_root: &Path,
    target: &Path,
) -> Result<(PathBuf, String), GeneratedError> {
    check_no_parent_dir(target)?;

    let rel_candidate = if target.is_absolute() {
        if let Ok(stripped) = target.strip_prefix(raw_root) {
            stripped.to_path_buf()
        } else if let Ok(stripped) = target.strip_prefix(abs_root) {
            stripped.to_path_buf()
        } else {
            let norm_raw = normalize_absolute_without_parent_dirs(raw_root)?;
            if let Ok(stripped) = target.strip_prefix(&norm_raw) {
                stripped.to_path_buf()
            } else {
                return Err(GeneratedError::UnsafePath {
                    path: target.to_path_buf(),
                    reason: "absolute target escapes generated_root".to_owned(),
                });
            }
        }
    } else {
        target.to_path_buf()
    };

    let mut clean_rel = PathBuf::new();
    let mut parts = Vec::new();
    for comp in rel_candidate.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str().ok_or_else(|| GeneratedError::UnsafePath {
                    path: target.to_path_buf(),
                    reason: "non-UTF8 path segment".to_owned(),
                })?;
                if s.is_empty() || s.contains('/') || s.contains('\\') || s.contains('\0') {
                    return Err(GeneratedError::UnsafePath {
                        path: target.to_path_buf(),
                        reason: "illegal character in path segment".to_owned(),
                    });
                }
                clean_rel.push(s);
                parts.push(s.to_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(GeneratedError::UnsafePath {
                    path: target.to_path_buf(),
                    reason: "illegal relative path component".to_owned(),
                });
            }
        }
    }

    if parts.is_empty() {
        return Err(GeneratedError::UnsafePath {
            path: target.to_path_buf(),
            reason: "target path must name a file inside generated_root".to_owned(),
        });
    }

    if let Some(leaf) = parts.last() {
        if is_reserved_generated_leaf(leaf) {
            return Err(GeneratedError::UnsafePath {
                path: target.to_path_buf(),
                reason: "target uses a reserved StateMemory manifest/lock/temp filename".to_owned(),
            });
        }
    }

    Ok((clean_rel, parts.join("/")))
}

fn ensure_confined_parent_dirs(
    abs_root: &Path,
    canonical_root: &Path,
    rel_path: &Path,
    create_if_missing: bool,
) -> Result<Option<PathBuf>, GeneratedError> {
    let mut cur = abs_root.to_path_buf();
    let parent_rel = rel_path.parent().unwrap_or_else(|| Path::new(""));

    for comp in parent_rel.components() {
        let Component::Normal(seg) = comp else {
            return Err(GeneratedError::UnsafePath {
                path: rel_path.to_path_buf(),
                reason: "invalid parent component".to_owned(),
            });
        };
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(GeneratedError::SymlinkEscape { path: cur });
                }
                if !meta.is_dir() {
                    return Err(GeneratedError::UnsafePath {
                        path: cur,
                        reason: "parent path is not a directory".to_owned(),
                    });
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if !create_if_missing {
                    return Ok(None);
                }
                match fs::create_dir(&cur) {
                    Ok(()) => {}
                    Err(create_err) if create_err.kind() == std::io::ErrorKind::AlreadyExists => {
                        let meta = fs::symlink_metadata(&cur)?;
                        if meta.file_type().is_symlink() {
                            return Err(GeneratedError::SymlinkEscape { path: cur });
                        }
                        if !meta.is_dir() {
                            return Err(GeneratedError::UnsafePath {
                                path: cur,
                                reason: "parent path is not a directory".to_owned(),
                            });
                        }
                    }
                    Err(create_err) => return Err(GeneratedError::Io(create_err)),
                }
            }
            Err(err) => return Err(GeneratedError::Io(err)),
        }

        let canon_dir = fs::canonicalize(&cur)?;
        if !canon_dir.starts_with(canonical_root) {
            return Err(GeneratedError::SymlinkEscape { path: cur });
        }
    }

    let leaf = rel_path
        .file_name()
        .ok_or_else(|| GeneratedError::UnsafePath {
            path: rel_path.to_path_buf(),
            reason: "missing leaf filename".to_owned(),
        })?;
    let full_path = cur.join(leaf);

    match fs::symlink_metadata(&full_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(GeneratedError::SymlinkEscape { path: full_path });
            }
            if !meta.is_file() {
                return Err(GeneratedError::UnsafePath {
                    path: full_path,
                    reason: "target exists and is not a regular file".to_owned(),
                });
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(GeneratedError::Io(err)),
    }

    Ok(Some(full_path))
}

#[cfg(target_os = "linux")]
const CONFINED_DIR_OPEN_FLAGS: libc::c_int =
    libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
#[cfg(all(unix, not(target_os = "linux")))]
const CONFINED_DIR_OPEN_FLAGS: libc::c_int =
    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;

#[cfg(unix)]
fn cstring_for_path(path: &Path) -> Result<CString, std::io::Error> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL byte in path"))
}

#[cfg(unix)]
fn cstring_for_segment(seg: &str) -> Result<CString, std::io::Error> {
    CString::new(seg.as_bytes()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL byte in path segment")
    })
}

#[cfg(unix)]
#[derive(Debug)]
struct ConfinedDir {
    fd: OwnedFd,
    path: PathBuf,
    dev: u64,
    ino: u64,
}

#[cfg(unix)]
impl ConfinedDir {
    fn open_root(abs_root: &Path, canonical_root: &Path) -> Result<Self, GeneratedError> {
        let c_root = cstring_for_path(abs_root)?;
        let raw_fd = unsafe { libc::open(c_root.as_ptr(), CONFINED_DIR_OPEN_FLAGS) };
        if raw_fd < 0 {
            let err = std::io::Error::last_os_error();
            return Err(match err.raw_os_error() {
                Some(libc::ELOOP) => GeneratedError::SymlinkEscape {
                    path: abs_root.to_path_buf(),
                },
                Some(libc::ENOTDIR) => GeneratedError::UnsafePath {
                    path: abs_root.to_path_buf(),
                    reason: "generated root is not a directory".to_owned(),
                },
                _ => GeneratedError::Io(err),
            });
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
            return Err(GeneratedError::Io(std::io::Error::last_os_error()));
        }
        if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR {
            return Err(GeneratedError::UnsafePath {
                path: abs_root.to_path_buf(),
                reason: "generated root is not a directory".to_owned(),
            });
        }
        let canon_meta = fs::metadata(canonical_root)?;
        let dev = st.st_dev;
        let ino = st.st_ino;
        if dev != canon_meta.dev() || ino != canon_meta.ino() {
            return Err(GeneratedError::SymlinkEscape {
                path: abs_root.to_path_buf(),
            });
        }
        Ok(Self {
            fd,
            path: abs_root.to_path_buf(),
            dev,
            ino,
        })
    }

    fn open_child(
        &self,
        segment: &str,
        create_if_missing: bool,
    ) -> Result<Option<Self>, GeneratedError> {
        if segment.is_empty()
            || matches!(segment, "." | "..")
            || segment.contains('/')
            || segment.contains('\\')
            || segment.contains('\0')
        {
            return Err(GeneratedError::UnsafePath {
                path: self.path.join(segment),
                reason: "illegal directory component".to_owned(),
            });
        }
        let c_seg = cstring_for_segment(segment)?;
        let child_path = self.path.join(segment);

        let mut raw_fd =
            unsafe { libc::openat(self.fd.as_raw_fd(), c_seg.as_ptr(), CONFINED_DIR_OPEN_FLAGS) };
        if raw_fd < 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ENOENT) {
                if !create_if_missing {
                    return Ok(None);
                }
                if unsafe { libc::mkdirat(self.fd.as_raw_fd(), c_seg.as_ptr(), 0o700) } != 0 {
                    let mkdir_err = std::io::Error::last_os_error();
                    if mkdir_err.raw_os_error() != Some(libc::EEXIST) {
                        return Err(GeneratedError::Io(mkdir_err));
                    }
                }
                raw_fd = unsafe {
                    libc::openat(self.fd.as_raw_fd(), c_seg.as_ptr(), CONFINED_DIR_OPEN_FLAGS)
                };
            }
        }

        if raw_fd < 0 {
            let err = std::io::Error::last_os_error();
            return Err(match err.raw_os_error() {
                Some(libc::ELOOP) => GeneratedError::SymlinkEscape { path: child_path },
                Some(libc::ENOTDIR) => match self.fstatat_nofollow(segment)? {
                    Some(st) if (st.st_mode & libc::S_IFMT) == libc::S_IFLNK => {
                        GeneratedError::SymlinkEscape { path: child_path }
                    }
                    _ => GeneratedError::UnsafePath {
                        path: child_path,
                        reason: "parent path is not a directory".to_owned(),
                    },
                },
                Some(libc::ENOENT) if !create_if_missing => return Ok(None),
                _ => GeneratedError::Io(err),
            });
        }

        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
            return Err(GeneratedError::Io(std::io::Error::last_os_error()));
        }
        if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR {
            return Err(GeneratedError::UnsafePath {
                path: child_path,
                reason: "parent path is not a directory".to_owned(),
            });
        }
        Ok(Some(Self {
            fd,
            path: child_path,
            dev: st.st_dev,
            ino: st.st_ino,
        }))
    }

    fn fstatat_nofollow(&self, leaf: &str) -> Result<Option<libc::stat>, GeneratedError> {
        let c_leaf = cstring_for_segment(leaf)?;
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe {
            libc::fstatat(
                self.fd.as_raw_fd(),
                c_leaf.as_ptr(),
                &mut st,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        } != 0
        {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ENOENT) {
                return Ok(None);
            }
            return Err(GeneratedError::Io(err));
        }
        Ok(Some(st))
    }

    fn open_regular_read_at(
        &self,
        leaf: &str,
    ) -> Result<Option<(File, libc::stat)>, GeneratedError> {
        let c_leaf = cstring_for_segment(leaf)?;
        let leaf_path = self.path.join(leaf);
        let raw_fd = unsafe {
            libc::openat(
                self.fd.as_raw_fd(),
                c_leaf.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if raw_fd < 0 {
            let err = std::io::Error::last_os_error();
            return match err.raw_os_error() {
                Some(libc::ENOENT) => Ok(None),
                Some(libc::ELOOP) => Err(GeneratedError::SymlinkEscape { path: leaf_path }),
                _ => Err(GeneratedError::Io(err)),
            };
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
            return Err(GeneratedError::Io(std::io::Error::last_os_error()));
        }
        if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
            return Err(GeneratedError::UnsafePath {
                path: leaf_path,
                reason: "target is not a regular file".to_owned(),
            });
        }
        Ok(Some((File::from(fd), st)))
    }

    fn create_exclusive_at(
        &self,
        leaf: &str,
        mode: u32,
    ) -> Result<(File, libc::stat), std::io::Error> {
        let c_leaf = cstring_for_segment(leaf)?;
        let raw_fd = unsafe {
            libc::openat(
                self.fd.as_raw_fd(),
                c_leaf.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                mode as libc::c_uint,
            )
        };
        if raw_fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((File::from(fd), st))
    }

    fn unlink_at(&self, leaf: &str) -> Result<(), std::io::Error> {
        let c_leaf = cstring_for_segment(leaf)?;
        if unsafe { libc::unlinkat(self.fd.as_raw_fd(), c_leaf.as_ptr(), 0) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn rename_at(&self, old_leaf: &str, new_leaf: &str) -> Result<(), std::io::Error> {
        let c_old = cstring_for_segment(old_leaf)?;
        let c_new = cstring_for_segment(new_leaf)?;
        if unsafe {
            libc::renameat(
                self.fd.as_raw_fd(),
                c_old.as_ptr(),
                self.fd.as_raw_fd(),
                c_new.as_ptr(),
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn rename_noreplace_at(&self, old_leaf: &str, new_leaf: &str) -> Result<(), std::io::Error> {
        let c_old = cstring_for_segment(old_leaf)?;
        let c_new = cstring_for_segment(new_leaf)?;
        #[cfg(target_os = "linux")]
        {
            let rc = unsafe {
                libc::syscall(
                    libc::SYS_renameat2,
                    self.fd.as_raw_fd(),
                    c_old.as_ptr(),
                    self.fd.as_raw_fd(),
                    c_new.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            };
            if rc == 0 {
                return Ok(());
            }
            let err = std::io::Error::last_os_error();
            if !matches!(err.raw_os_error(), Some(libc::ENOSYS | libc::EINVAL)) {
                return Err(err);
            }
        }
        if unsafe {
            libc::linkat(
                self.fd.as_raw_fd(),
                c_old.as_ptr(),
                self.fd.as_raw_fd(),
                c_new.as_ptr(),
                0,
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let _ = unsafe { libc::unlinkat(self.fd.as_raw_fd(), c_old.as_ptr(), 0) };
        Ok(())
    }

    fn sync(&self) -> Result<(), GeneratedError> {
        #[cfg(test)]
        tests::check_injected_sync_dir_error()?;

        let dot = cstring_for_segment(".")?;
        let raw_fd = unsafe {
            libc::openat(
                self.fd.as_raw_fd(),
                dot.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if raw_fd < 0 {
            return Err(GeneratedError::Io(std::io::Error::last_os_error()));
        }
        let handle = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        #[cfg(test)]
        tests::check_injected_sync_all_error()?;
        if unsafe { libc::fsync(handle.as_raw_fd()) } != 0 {
            return Err(GeneratedError::Io(std::io::Error::last_os_error()));
        }
        Ok(())
    }
}

#[cfg(unix)]
fn open_confined_parent_dir(
    abs_root: &Path,
    canonical_root: &Path,
    rel_path: &Path,
    create_if_missing: bool,
) -> Result<Option<(ConfinedDir, String)>, GeneratedError> {
    let mut cur = ConfinedDir::open_root(abs_root, canonical_root)?;
    let parent_rel = rel_path.parent().unwrap_or_else(|| Path::new(""));
    for comp in parent_rel.components() {
        let Component::Normal(seg) = comp else {
            return Err(GeneratedError::UnsafePath {
                path: rel_path.to_path_buf(),
                reason: "invalid parent component".to_owned(),
            });
        };
        let seg_str = seg.to_str().ok_or_else(|| GeneratedError::UnsafePath {
            path: rel_path.to_path_buf(),
            reason: "non-UTF8 parent segment".to_owned(),
        })?;
        let Some(next) = cur.open_child(seg_str, create_if_missing)? else {
            return Ok(None);
        };
        cur = next;
    }
    let leaf = rel_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| GeneratedError::UnsafePath {
            path: rel_path.to_path_buf(),
            reason: "missing or non-UTF8 leaf filename".to_owned(),
        })?
        .to_owned();
    Ok(Some((cur, leaf)))
}

#[cfg(unix)]
fn compute_reader_sha256(file: &mut File) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 16384];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn sync_dir(dir: &Path) -> Result<(), GeneratedError> {
    #[cfg(test)]
    tests::check_injected_sync_dir_error()?;

    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY);
    }
    let handle = opts.open(dir)?;
    #[cfg(test)]
    tests::check_injected_sync_all_error()?;
    handle.sync_all()?;
    Ok(())
}

fn allocate_temp_name(leaf_hint: &str) -> (String, String) {
    let pid = std::process::id();
    let epoch_nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_NONCE_SEQ.fetch_add(1, Ordering::Relaxed);
    let sanitized_hint: String = leaf_hint
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(32)
        .collect();
    let nonce = format!("{pid}-{epoch_nanos}-{seq}");
    let temp_name = format!("{TEMP_FILE_PREFIX}{sanitized_hint}-{nonce}");
    (nonce, temp_name)
}

#[cfg(unix)]
fn allocate_uncolliding_temp_name(
    dir: &ConfinedDir,
    leaf_hint: &str,
) -> Result<(String, String), GeneratedError> {
    #[cfg(test)]
    if let Some((forced_nonce, forced_name)) = tests::take_forced_temp_name() {
        return Ok((forced_nonce, forced_name));
    }
    loop {
        let (nonce, temp_name) = allocate_temp_name(leaf_hint);
        if dir.fstatat_nofollow(&temp_name)?.is_none() {
            return Ok((nonce, temp_name));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExclusiveCreationState {
    NotCreated,
    Created {
        dev: u64,
        ino: u64,
        parent_dev: u64,
        parent_ino: u64,
    },
    Disposed,
}

#[cfg(unix)]
fn safe_unlink_created_temp(
    abs_root: &Path,
    canonical_root: &Path,
    temp_rel: &Path,
    temp_leaf: &str,
    expected_sha256: &str,
    creation_state: &mut ExclusiveCreationState,
) -> Result<bool, GeneratedError> {
    let ExclusiveCreationState::Created {
        dev,
        ino,
        parent_dev,
        parent_ino,
    } = *creation_state
    else {
        return Ok(false);
    };
    let Some((dir, resolved_leaf)) =
        open_confined_parent_dir(abs_root, canonical_root, temp_rel, false)?
    else {
        return Ok(false);
    };
    if dir.dev != parent_dev || dir.ino != parent_ino || resolved_leaf != temp_leaf {
        return Ok(false);
    }
    let Some(st) = dir.fstatat_nofollow(temp_leaf)? else {
        *creation_state = ExclusiveCreationState::Disposed;
        return Ok(false);
    };
    if (st.st_mode & libc::S_IFMT) != libc::S_IFREG || st.st_dev != dev || st.st_ino != ino {
        return Ok(false);
    }
    // Exclusive creation identifies the inode, but does not establish that its current
    // content is still ours. Preserve even a partial write when its content is uncertain.
    let Some((mut file, opened)) = dir.open_regular_read_at(temp_leaf)? else {
        return Ok(false);
    };
    if opened.st_dev != dev
        || opened.st_ino != ino
        || compute_reader_sha256(&mut file)? != expected_sha256
    {
        return Ok(false);
    }
    dir.unlink_at(temp_leaf)?;
    *creation_state = ExclusiveCreationState::Disposed;
    Ok(true)
}

fn open_lockfile(path: &Path) -> Result<File, GeneratedError> {
    loop {
        if let Ok(meta) = fs::symlink_metadata(path) {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(GeneratedError::SymlinkEscape {
                    path: path.to_path_buf(),
                });
            }
        }

        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            opts.mode(0o600);
            opts.custom_flags(libc::O_NOFOLLOW);
        }
        let file = opts.open(path)?;

        #[cfg(unix)]
        {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
            let fd_meta = file.metadata()?;
            let path_meta = match fs::symlink_metadata(path) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(GeneratedError::Io(e)),
            };
            if path_meta.file_type().is_symlink() {
                return Err(GeneratedError::SymlinkEscape {
                    path: path.to_path_buf(),
                });
            }
            if fd_meta.dev() == path_meta.dev() && fd_meta.ino() == path_meta.ino() {
                return Ok(file);
            }
            continue;
        }

        #[cfg(not(unix))]
        return Ok(file);
    }
}

struct ManifestLockGuard {
    file: File,
}

impl ManifestLockGuard {
    fn acquire(abs_root: &Path) -> Result<Self, GeneratedError> {
        let lock_path = abs_root.join(MANIFEST_LOCK_FILENAME);
        let file = open_lockfile(&lock_path)?;
        #[cfg(unix)]
        unsafe {
            if libc::flock(file.as_raw_fd(), libc::LOCK_EX) != 0 {
                return Err(GeneratedError::Io(std::io::Error::last_os_error()));
            }
        }
        Ok(Self { file })
    }
}

impl Drop for ManifestLockGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

impl GeneratedManifest {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn manifest_path(generated_root: &Path) -> PathBuf {
        generated_root.join(MANIFEST_FILENAME)
    }

    pub fn load_from_root(generated_root: &Path) -> Result<(Self, bool), GeneratedError> {
        let path = Self::manifest_path(generated_root);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Self::new(), false));
            }
            Err(err) => return Err(GeneratedError::Io(err)),
        };

        if meta.file_type().is_symlink() {
            return Err(GeneratedError::SymlinkEscape { path });
        }
        if !meta.is_file() {
            return Err(GeneratedError::CorruptManifest {
                path,
                reason: "manifest path is not a regular file".to_owned(),
            });
        }

        let bytes =
            read_regular_bytes_nofollow(&path).map_err(|err| GeneratedError::CorruptManifest {
                path: path.clone(),
                reason: format!("failed to read manifest: {err}"),
            })?;

        let manifest: GeneratedManifest =
            serde_json::from_slice(&bytes).map_err(|err| GeneratedError::CorruptManifest {
                path: path.clone(),
                reason: format!("invalid JSON: {err}"),
            })?;

        manifest.validate(&path)?;
        Ok((manifest, true))
    }

    pub fn load(generated_root: &Path) -> Result<Self, GeneratedError> {
        let (manifest, _) = Self::load_from_root(generated_root)?;
        Ok(manifest)
    }

    fn validate(&self, manifest_path: &Path) -> Result<(), GeneratedError> {
        if self.manifest_version != CURRENT_MANIFEST_VERSION {
            return Err(GeneratedError::CorruptManifest {
                path: manifest_path.to_path_buf(),
                reason: format!(
                    "unsupported manifest_version {}, expected {}",
                    self.manifest_version, CURRENT_MANIFEST_VERSION
                ),
            });
        }

        for (key, entry) in &self.files {
            let valid_key = !key.is_empty()
                && !key.starts_with('/')
                && !key.contains('\\')
                && !key.contains('\0')
                && !key
                    .split('/')
                    .any(|seg| seg.is_empty() || seg == "." || seg == "..")
                && !key
                    .rsplit('/')
                    .next()
                    .is_some_and(is_reserved_generated_leaf);
            if !valid_key {
                return Err(GeneratedError::CorruptManifest {
                    path: manifest_path.to_path_buf(),
                    reason: format!("unsafe manifest file key '{key}'"),
                });
            }
            if !is_valid_sha256_hex(&entry.sha256) {
                return Err(GeneratedError::CorruptManifest {
                    path: manifest_path.to_path_buf(),
                    reason: format!("invalid sha256 digest for '{key}'"),
                });
            }
            if let Some(pending) = entry.pending_sha256.as_deref() {
                if !is_valid_sha256_hex(pending) {
                    return Err(GeneratedError::CorruptManifest {
                        path: manifest_path.to_path_buf(),
                        reason: format!("invalid pending_sha256 digest for '{key}'"),
                    });
                }
            }
        }

        for (temp_key, temp_entry) in &self.staged_temps {
            let valid_temp_syntax = !temp_key.is_empty()
                && !temp_key.starts_with('/')
                && !temp_key.contains('\\')
                && !temp_key.contains('\0')
                && !temp_key
                    .split('/')
                    .any(|seg| seg.is_empty() || seg == "." || seg == "..");
            let temp_leaf = temp_key.rsplit('/').next().unwrap_or("");
            if !valid_temp_syntax
                || !temp_leaf.starts_with(TEMP_FILE_PREFIX)
                || temp_leaf == MANIFEST_FILENAME
                || temp_leaf == MANIFEST_LOCK_FILENAME
            {
                return Err(GeneratedError::CorruptManifest {
                    path: manifest_path.to_path_buf(),
                    reason: format!("unsafe staged_temps key '{temp_key}'"),
                });
            }
            let target = &temp_entry.target_key;
            let valid_target = !target.is_empty()
                && !target.starts_with('/')
                && !target.contains('\\')
                && !target.contains('\0')
                && !target
                    .split('/')
                    .any(|seg| seg.is_empty() || seg == "." || seg == "..")
                && !target
                    .rsplit('/')
                    .next()
                    .is_some_and(is_reserved_generated_leaf);
            if !valid_target {
                return Err(GeneratedError::CorruptManifest {
                    path: manifest_path.to_path_buf(),
                    reason: format!("unsafe staged_temps target_key '{target}'"),
                });
            }
            if !is_valid_sha256_hex(&temp_entry.expected_sha256) {
                return Err(GeneratedError::CorruptManifest {
                    path: manifest_path.to_path_buf(),
                    reason: format!("invalid staged_temps sha256 digest for '{temp_key}'"),
                });
            }
            if let Some(partial) = temp_entry.observed_partial_sha256.as_deref() {
                if !is_valid_sha256_hex(partial) {
                    return Err(GeneratedError::CorruptManifest {
                        path: manifest_path.to_path_buf(),
                        reason: format!(
                            "invalid staged_temps observed_partial_sha256 digest for '{temp_key}'"
                        ),
                    });
                }
            }
            if let Some(nonce) = temp_entry.staging_nonce.as_deref() {
                if nonce.is_empty()
                    || nonce.contains('/')
                    || nonce.contains('\\')
                    || nonce.contains('\0')
                {
                    return Err(GeneratedError::CorruptManifest {
                        path: manifest_path.to_path_buf(),
                        reason: format!("invalid staged_temps staging_nonce for '{temp_key}'"),
                    });
                }
            }
        }

        for (artifact_key, artifact) in &self.preserved_temp_artifacts {
            let valid_artifact_key = !artifact_key.is_empty()
                && !artifact_key.starts_with('/')
                && !artifact_key.contains('\\')
                && !artifact_key.contains('\0')
                && !artifact_key
                    .split('/')
                    .any(|seg| seg.is_empty() || seg == "." || seg == "..");
            let leaf = artifact_key.rsplit('/').next().unwrap_or("");
            if !valid_artifact_key || leaf == MANIFEST_FILENAME || leaf == MANIFEST_LOCK_FILENAME {
                return Err(GeneratedError::CorruptManifest {
                    path: manifest_path.to_path_buf(),
                    reason: format!("unsafe preserved_temp_artifacts key '{artifact_key}'"),
                });
            }
            let target = &artifact.target_key;
            let valid_target = !target.is_empty()
                && !target.starts_with('/')
                && !target.contains('\\')
                && !target.contains('\0')
                && !target
                    .split('/')
                    .any(|seg| seg.is_empty() || seg == "." || seg == "..")
                && !target
                    .rsplit('/')
                    .next()
                    .is_some_and(is_reserved_generated_leaf);
            if !valid_target {
                return Err(GeneratedError::CorruptManifest {
                    path: manifest_path.to_path_buf(),
                    reason: format!("unsafe preserved_temp_artifacts target_key '{target}'"),
                });
            }
        }

        Ok(())
    }

    pub fn save(&self, generated_root: &Path) -> Result<(), GeneratedError> {
        let Some((abs_root, _)) = validate_generated_root(generated_root, true)? else {
            return Err(GeneratedError::UnsafePath {
                path: generated_root.to_path_buf(),
                reason: "failed to prepare generated root".to_owned(),
            });
        };
        let _lock = ManifestLockGuard::acquire(&abs_root)?;
        self.save_validated(&abs_root)
    }

    fn save_validated(&self, abs_root: &Path) -> Result<(), GeneratedError> {
        let serialized = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        #[cfg(unix)]
        {
            let canonical_root = fs::canonicalize(abs_root)?;
            let root_dir = ConfinedDir::open_root(abs_root, &canonical_root)?;
            if let Some(st) = root_dir.fstatat_nofollow(MANIFEST_FILENAME)? {
                let manifest_path = Self::manifest_path(abs_root);
                if (st.st_mode & libc::S_IFMT) == libc::S_IFLNK {
                    return Err(GeneratedError::SymlinkEscape {
                        path: manifest_path,
                    });
                }
                if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
                    return Err(GeneratedError::CorruptManifest {
                        path: manifest_path,
                        reason: "manifest path is not a regular file".to_owned(),
                    });
                }
            }

            let (_, temp_name) = allocate_uncolliding_temp_name(&root_dir, "manifest.json")?;
            let (mut file, created_stat) = root_dir.create_exclusive_at(&temp_name, 0o600)?;
            let created_dev = created_stat.st_dev;
            let created_ino = created_stat.st_ino;

            if let Err(err) = file.write_all(&serialized).and_then(|()| file.sync_all()) {
                drop(file);
                if let Ok(Some(st)) = root_dir.fstatat_nofollow(&temp_name) {
                    if (st.st_mode & libc::S_IFMT) == libc::S_IFREG
                        && st.st_dev == created_dev
                        && st.st_ino == created_ino
                    {
                        let _ = root_dir.unlink_at(&temp_name);
                    }
                }
                return Err(GeneratedError::Io(err));
            }
            drop(file);

            if let Err(err) = root_dir.rename_at(&temp_name, MANIFEST_FILENAME) {
                if let Ok(Some(st)) = root_dir.fstatat_nofollow(&temp_name) {
                    if (st.st_mode & libc::S_IFMT) == libc::S_IFREG
                        && st.st_dev == created_dev
                        && st.st_ino == created_ino
                    {
                        let _ = root_dir.unlink_at(&temp_name);
                    }
                }
                return Err(GeneratedError::Io(err));
            }
            root_dir.sync()?;
            Ok(())
        }

        #[cfg(not(unix))]
        {
            let manifest_path = Self::manifest_path(abs_root);
            let (_, temp_name) = allocate_temp_name("manifest.json");
            let temp_path = abs_root.join(&temp_name);
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            let mut file = opts.open(&temp_path)?;
            if let Err(err) = file.write_all(&serialized).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = fs::remove_file(&temp_path);
                return Err(GeneratedError::Io(err));
            }
            drop(file);
            if let Err(err) = fs::rename(&temp_path, &manifest_path) {
                let _ = fs::remove_file(&temp_path);
                return Err(GeneratedError::Io(err));
            }
            sync_dir(abs_root)?;
            Ok(())
        }
    }

    pub fn record_file(
        &mut self,
        rel_path: &Path,
        content: &[u8],
        resource_identity: &str,
        profile: &str,
        timestamp: &str,
    ) {
        let key = normalize_rel_path(rel_path);
        let sha256 = compute_sha256(content);
        self.files.insert(
            key,
            ManifestFileEntry {
                sha256,
                pending_sha256: None,
                uncommitted_create: false,
                generated_at: timestamp.to_owned(),
                resource_identity: resource_identity.to_owned(),
                profile: profile.to_owned(),
                schema_version: 1,
            },
        );
        self.updated_at = utc_now();
    }

    pub fn remove_file(&mut self, rel_path: &Path) -> Option<ManifestFileEntry> {
        let key = normalize_rel_path(rel_path);
        let removed = self.files.remove(&key);
        if removed.is_some() {
            self.updated_at = utc_now();
        }
        removed
    }

    pub fn is_file_owned_and_unmodified(&self, generated_root: &Path, rel_path: &Path) -> bool {
        let Ok(Some((abs_root, canonical_root))) = validate_generated_root(generated_root, false)
        else {
            return false;
        };
        let Ok((clean_rel, key)) = validate_relative_target(&abs_root, generated_root, rel_path)
        else {
            return false;
        };
        let Some(entry) = self.files.get(&key) else {
            return false;
        };
        let Ok(Some(full_path)) =
            ensure_confined_parent_dirs(&abs_root, &canonical_root, &clean_rel, false)
        else {
            return false;
        };
        let Ok(disk_sha) = compute_file_sha256(&full_path) else {
            return false;
        };
        disk_sha == entry.sha256
    }

    pub fn can_overwrite_or_write(&self, generated_root: &Path, rel_path: &Path) -> bool {
        let Ok(Some((abs_root, canonical_root))) = validate_generated_root(generated_root, false)
        else {
            return false;
        };
        let Ok((clean_rel, key)) = validate_relative_target(&abs_root, generated_root, rel_path)
        else {
            return false;
        };
        let Ok(Some(full_path)) =
            ensure_confined_parent_dirs(&abs_root, &canonical_root, &clean_rel, false)
        else {
            return true;
        };
        match fs::symlink_metadata(&full_path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
            Ok(meta) if !meta.file_type().is_symlink() && meta.is_file() => {
                let Some(entry) = self.files.get(&key) else {
                    return false;
                };
                compute_file_sha256(&full_path)
                    .map(|sha| sha == entry.sha256)
                    .unwrap_or(false)
            }
            _ => false,
        }
    }
}

#[derive(Debug)]
struct StagedWrite {
    clean_rel: PathBuf,
    key: String,
    full_path: PathBuf,
    content: Vec<u8>,
    new_sha256: String,
    previous_sha256: Option<String>,
    resource_identity: String,
    profile: String,
    generated_at: String,
}

struct PreparedWrite {
    write: StagedWrite,
    staging_nonce: String,
    temp_rel: PathBuf,
    temp_rel_key: String,
    temp_leaf: String,
    parent_dev: u64,
    parent_ino: u64,
    creation_state: ExclusiveCreationState,
}

pub struct GeneratedSession {
    raw_root: PathBuf,
    abs_root: PathBuf,
    canonical_root: PathBuf,
    manifest: GeneratedManifest,
    manifest_existed: bool,
    manifest_dirty: bool,
    staged_writes: Vec<StagedWrite>,
    conflicts: Vec<OwnershipConflict>,
    _lock: ManifestLockGuard,
}

impl GeneratedSession {
    pub fn open(generated_root: &Path) -> Result<Self, GeneratedError> {
        let Some((abs_root, canonical_root)) = validate_generated_root(generated_root, true)?
        else {
            return Err(GeneratedError::UnsafePath {
                path: generated_root.to_path_buf(),
                reason: "failed to initialize generated_root".to_owned(),
            });
        };

        let lock = ManifestLockGuard::acquire(&abs_root)?;
        // Validate manifest strictly before performing any recovery mutations.
        let (mut manifest, mut manifest_existed) = GeneratedManifest::load_from_root(&abs_root)?;
        let mut conflicts = Vec::new();
        let mut manifest_dirty = false;
        if reconcile_interrupted_state(&abs_root, &canonical_root, &mut manifest, &mut conflicts)? {
            manifest.save_validated(&abs_root)?;
            manifest_existed = true;
            manifest_dirty = false;
        }

        Ok(Self {
            raw_root: generated_root.to_path_buf(),
            abs_root,
            canonical_root,
            manifest,
            manifest_existed,
            manifest_dirty,
            staged_writes: Vec::new(),
            conflicts,
            _lock: lock,
        })
    }

    pub fn abs_root(&self) -> &Path {
        &self.abs_root
    }

    pub fn manifest(&self) -> &GeneratedManifest {
        &self.manifest
    }

    pub fn conflicts(&self) -> &[OwnershipConflict] {
        &self.conflicts
    }

    pub fn target_exists(&self, target: &Path) -> Result<bool, GeneratedError> {
        let (clean_rel, _) = validate_relative_target(&self.abs_root, &self.raw_root, target)?;
        let Some(full_path) =
            ensure_confined_parent_dirs(&self.abs_root, &self.canonical_root, &clean_rel, false)?
        else {
            return Ok(false);
        };
        match fs::symlink_metadata(&full_path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    Err(GeneratedError::SymlinkEscape { path: full_path })
                } else {
                    Ok(true)
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(GeneratedError::Io(err)),
        }
    }

    pub fn check_owned_and_unmodified(
        &mut self,
        target: &Path,
    ) -> Result<Option<(PathBuf, String, ManifestFileEntry)>, GeneratedError> {
        let (clean_rel, key) = validate_relative_target(&self.abs_root, &self.raw_root, target)?;
        let Some(full_path) =
            ensure_confined_parent_dirs(&self.abs_root, &self.canonical_root, &clean_rel, false)?
        else {
            return Ok(None);
        };

        let meta = match fs::symlink_metadata(&full_path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(GeneratedError::Io(err)),
        };

        if meta.file_type().is_symlink() {
            return Err(GeneratedError::SymlinkEscape { path: full_path });
        }
        if !meta.is_file() {
            return Err(GeneratedError::UnsafePath {
                path: full_path,
                reason: "target is not a regular file".to_owned(),
            });
        }

        let Some(entry) = self.manifest.files.get(&key).cloned() else {
            self.record_conflict(
                &key,
                &full_path,
                ConflictKind::UnmanifestedExistingFile,
                None,
            );
            return Ok(None);
        };

        let disk_sha = compute_file_sha256(&full_path)?;
        if disk_sha != entry.sha256 {
            self.record_conflict(
                &key,
                &full_path,
                ConflictKind::HumanModifiedGeneratedFile,
                None,
            );
            return Ok(None);
        }

        Ok(Some((full_path, key, entry)))
    }

    pub fn read_owned_file_string(&self, full_path: &Path) -> Result<String, GeneratedError> {
        let bytes = read_regular_bytes_nofollow(full_path)?;
        String::from_utf8(bytes).map_err(|err| {
            GeneratedError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("non-UTF8 generated markdown: {err}"),
            ))
        })
    }

    pub fn stage_file(
        &mut self,
        target: &Path,
        content: &[u8],
        resource_identity: &str,
        profile: &str,
        timestamp: &str,
        preserve_owned_frontmatter_if_body_unchanged: bool,
    ) -> Result<WriteOutcome, GeneratedError> {
        self.stage_file_internal(
            target,
            content,
            resource_identity,
            profile,
            timestamp,
            preserve_owned_frontmatter_if_body_unchanged,
            false,
        )
    }

    pub fn stage_create_only(
        &mut self,
        target: &Path,
        content: &[u8],
        resource_identity: &str,
        profile: &str,
        timestamp: &str,
    ) -> Result<WriteOutcome, GeneratedError> {
        self.stage_file_internal(
            target,
            content,
            resource_identity,
            profile,
            timestamp,
            false,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_file_internal(
        &mut self,
        target: &Path,
        content: &[u8],
        resource_identity: &str,
        profile: &str,
        timestamp: &str,
        preserve_owned_frontmatter_if_body_unchanged: bool,
        create_only: bool,
    ) -> Result<WriteOutcome, GeneratedError> {
        let (clean_rel, key) = validate_relative_target(&self.abs_root, &self.raw_root, target)?;
        let new_sha = compute_sha256(content);

        // If already staged in this same session, replace the buffered payload in memory.
        if let Some(existing_idx) = self.staged_writes.iter().position(|w| w.key == key) {
            if self.staged_writes[existing_idx].new_sha256 == new_sha {
                return Ok(WriteOutcome::Written);
            }
            let old = &mut self.staged_writes[existing_idx];
            old.content = content.to_vec();
            old.new_sha256 = new_sha;
            old.resource_identity = resource_identity.to_owned();
            old.profile = profile.to_owned();
            old.generated_at = timestamp.to_owned();
            return Ok(WriteOutcome::Written);
        }

        let full_path =
            ensure_confined_parent_dirs(&self.abs_root, &self.canonical_root, &clean_rel, true)?
                .expect("create_if_missing=true always yields Some(full_path)");

        let previous_sha256 = match fs::symlink_metadata(&full_path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(GeneratedError::SymlinkEscape { path: full_path });
                }
                if !meta.is_file() {
                    return Err(GeneratedError::UnsafePath {
                        path: full_path,
                        reason: "target exists and is not a regular file".to_owned(),
                    });
                }

                let Some(entry) = self.manifest.files.get(&key) else {
                    self.record_conflict(
                        &key,
                        &full_path,
                        ConflictKind::UnmanifestedExistingFile,
                        None,
                    );
                    return Ok(WriteOutcome::PreservedUnmanifested);
                };

                let disk_bytes = read_regular_bytes_nofollow(&full_path)?;
                let disk_sha = compute_sha256(&disk_bytes);
                if disk_sha != entry.sha256 {
                    self.record_conflict(
                        &key,
                        &full_path,
                        ConflictKind::HumanModifiedGeneratedFile,
                        None,
                    );
                    return Ok(WriteOutcome::PreservedUserModification);
                }

                if create_only || disk_sha == new_sha {
                    return Ok(WriteOutcome::Unchanged);
                }

                if preserve_owned_frontmatter_if_body_unchanged {
                    if let (Ok(existing_str), Ok(new_str)) = (
                        std::str::from_utf8(&disk_bytes),
                        std::str::from_utf8(content),
                    ) {
                        if existing_str.starts_with("---\n")
                            && crate::obsidian_semantics::without_owned_frontmatter(existing_str)
                                == Some(new_str)
                        {
                            return Ok(WriteOutcome::Unchanged);
                        }
                    }
                }

                Some(entry.sha256.clone())
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(GeneratedError::Io(err)),
        };

        if full_path.parent().is_none() {
            return Err(GeneratedError::UnsafePath {
                path: full_path,
                reason: "target has no parent directory".to_owned(),
            });
        }

        self.staged_writes.push(StagedWrite {
            clean_rel,
            key,
            full_path,
            content: content.to_vec(),
            new_sha256: new_sha,
            previous_sha256,
            resource_identity: resource_identity.to_owned(),
            profile: profile.to_owned(),
            generated_at: timestamp.to_owned(),
        });
        Ok(WriteOutcome::Written)
    }

    pub fn prune_unlisted_markdown(
        &mut self,
        rel_dir: &Path,
        expected_targets: &BTreeSet<PathBuf>,
        required_identity_prefix: Option<&str>,
    ) -> Result<Vec<PathBuf>, GeneratedError> {
        let Some(dir_path) = self.resolve_existing_confined_dir(rel_dir)? else {
            return Ok(Vec::new());
        };

        let mut expected_keys = BTreeSet::new();
        for target in expected_targets {
            if let Ok((_, key)) = validate_relative_target(&self.abs_root, &self.raw_root, target) {
                expected_keys.insert(key);
            }
        }

        let mut removed = Vec::new();
        for entry in fs::read_dir(&dir_path)? {
            let entry = entry?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if path.extension().and_then(|v| v.to_str()) != Some("md") {
                continue;
            }
            let Ok((_, key)) = validate_relative_target(&self.abs_root, &self.abs_root, &path)
            else {
                continue;
            };
            if expected_keys.contains(&key) {
                continue;
            }
            if self.try_remove_owned_file(&key, &path, required_identity_prefix)? {
                removed.push(self.raw_root.join(key));
            }
        }

        removed.sort();
        Ok(removed)
    }

    pub fn remove_owned_relative_file(
        &mut self,
        rel_path: &Path,
        required_identity_prefix: Option<&str>,
    ) -> Result<Option<PathBuf>, GeneratedError> {
        self.remove_owned_relative_file_impl(rel_path, required_identity_prefix, None)
    }

    pub fn remove_owned_relative_file_for_disabled_profile(
        &mut self,
        rel_path: &Path,
        required_identity_prefix: Option<&str>,
        disabled_profile: &str,
    ) -> Result<Option<PathBuf>, GeneratedError> {
        self.remove_owned_relative_file_impl(
            rel_path,
            required_identity_prefix,
            Some(disabled_profile),
        )
    }

    fn remove_owned_relative_file_impl(
        &mut self,
        rel_path: &Path,
        required_identity_prefix: Option<&str>,
        disabled_profile: Option<&str>,
    ) -> Result<Option<PathBuf>, GeneratedError> {
        let (clean_rel, key) = validate_relative_target(&self.abs_root, &self.raw_root, rel_path)?;
        let Some(full_path) =
            ensure_confined_parent_dirs(&self.abs_root, &self.canonical_root, &clean_rel, false)?
        else {
            return Ok(None);
        };
        let meta = match fs::symlink_metadata(&full_path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(GeneratedError::Io(err)),
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Ok(None);
        }
        if self.try_remove_owned_file_with_profile(
            &key,
            &full_path,
            required_identity_prefix,
            disabled_profile,
        )? {
            Ok(Some(self.raw_root.join(clean_rel)))
        } else {
            Ok(None)
        }
    }

    pub fn remove_owned_dir_markdown(
        &mut self,
        rel_dir: &Path,
        required_identity_prefix: Option<&str>,
    ) -> Result<Vec<PathBuf>, GeneratedError> {
        self.remove_owned_dir_markdown_impl(rel_dir, required_identity_prefix, None)
    }

    pub fn remove_owned_dir_markdown_for_disabled_profile(
        &mut self,
        rel_dir: &Path,
        required_identity_prefix: Option<&str>,
        disabled_profile: &str,
    ) -> Result<Vec<PathBuf>, GeneratedError> {
        self.remove_owned_dir_markdown_impl(
            rel_dir,
            required_identity_prefix,
            Some(disabled_profile),
        )
    }

    fn remove_owned_dir_markdown_impl(
        &mut self,
        rel_dir: &Path,
        required_identity_prefix: Option<&str>,
        disabled_profile: Option<&str>,
    ) -> Result<Vec<PathBuf>, GeneratedError> {
        let Some(dir_path) = self.resolve_existing_confined_dir(rel_dir)? else {
            return Ok(Vec::new());
        };
        let mut removed = Vec::new();
        for entry in fs::read_dir(&dir_path)? {
            let entry = entry?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if path.extension().and_then(|v| v.to_str()) != Some("md") {
                continue;
            }
            let Ok((_, key)) = validate_relative_target(&self.abs_root, &self.abs_root, &path)
            else {
                continue;
            };
            if self.try_remove_owned_file_with_profile(
                &key,
                &path,
                required_identity_prefix,
                disabled_profile,
            )? {
                removed.push(self.raw_root.join(key));
            }
        }
        if fs::remove_dir(&dir_path).is_ok() {
            if let Some(parent) = dir_path.parent() {
                sync_dir(parent)?;
            }
        }
        removed.sort();
        Ok(removed)
    }

    fn resolve_existing_confined_dir(
        &self,
        rel_dir: &Path,
    ) -> Result<Option<PathBuf>, GeneratedError> {
        check_no_parent_dir(rel_dir)?;
        let mut cur = self.abs_root.clone();
        for comp in rel_dir.components() {
            let Component::Normal(seg) = comp else {
                return Err(GeneratedError::UnsafePath {
                    path: rel_dir.to_path_buf(),
                    reason: "invalid directory component".to_owned(),
                });
            };
            cur.push(seg);
            match fs::symlink_metadata(&cur) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        return Err(GeneratedError::SymlinkEscape { path: cur });
                    }
                    if !meta.is_dir() {
                        return Ok(None);
                    }
                    let canon = fs::canonicalize(&cur)?;
                    if !canon.starts_with(&self.canonical_root) {
                        return Err(GeneratedError::SymlinkEscape { path: cur });
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(err) => return Err(GeneratedError::Io(err)),
            }
        }
        Ok(Some(cur))
    }

    fn try_remove_owned_file(
        &mut self,
        key: &str,
        full_path: &Path,
        required_identity_prefix: Option<&str>,
    ) -> Result<bool, GeneratedError> {
        self.try_remove_owned_file_with_profile(key, full_path, required_identity_prefix, None)
    }

    fn try_remove_owned_file_with_profile(
        &mut self,
        key: &str,
        full_path: &Path,
        required_identity_prefix: Option<&str>,
        disabled_profile: Option<&str>,
    ) -> Result<bool, GeneratedError> {
        let Some(entry) = self.manifest.files.get(key) else {
            if let Some(prof) = disabled_profile {
                self.record_conflict(
                    key,
                    full_path,
                    ConflictKind::DisabledProfilePreservedInHumanFile,
                    Some(format!(
                        "disabled profile '{prof}' view preserved because file is unmanifested"
                    )),
                );
            } else {
                self.record_conflict(key, full_path, ConflictKind::UnmanifestedExistingFile, None);
            }
            return Ok(false);
        };
        if let Some(prefix) = required_identity_prefix {
            if !entry.resource_identity.starts_with(prefix) {
                return Ok(false);
            }
        }
        let disk_sha = compute_file_sha256(full_path)?;
        if disk_sha != entry.sha256 {
            if let Some(prof) = disabled_profile {
                self.record_conflict(
                    key,
                    full_path,
                    ConflictKind::DisabledProfilePreservedInHumanFile,
                    Some(format!(
                        "disabled profile '{prof}' view preserved because file was human-modified"
                    )),
                );
            } else {
                self.record_conflict(
                    key,
                    full_path,
                    ConflictKind::HumanModifiedGeneratedFile,
                    None,
                );
            }
            return Ok(false);
        }
        fs::remove_file(full_path)?;
        self.manifest.files.remove(key);
        self.manifest.updated_at = utc_now();
        self.manifest_dirty = true;
        if let Some(parent) = full_path.parent() {
            sync_dir(parent)?;
        }
        Ok(true)
    }

    fn record_conflict(
        &mut self,
        key: &str,
        full_path: &Path,
        kind: ConflictKind,
        reason: Option<String>,
    ) {
        record_conflict_into(&mut self.conflicts, key, full_path, kind, reason);
    }

    fn cleanup_prepared_temp(&mut self, item: &mut PreparedWrite) {
        #[cfg(unix)]
        {
            let unlinked = safe_unlink_created_temp(
                &self.abs_root,
                &self.canonical_root,
                &item.temp_rel,
                &item.temp_leaf,
                &item.write.new_sha256,
                &mut item.creation_state,
            )
            .unwrap_or(false);
            if !unlinked {
                if let ExclusiveCreationState::Created { .. } = item.creation_state {
                    let reason = "temporary file ownership or content changed during cleanup; inspect manually before removing if unwanted".to_owned();
                    self.manifest.preserved_temp_artifacts.insert(
                        item.temp_rel_key.clone(),
                        PreservedTempArtifact {
                            target_key: item.write.key.clone(),
                            reason: reason.clone(),
                            detected_at: utc_now(),
                            // Cleanup may have found a replacement or failed to inspect it.
                            // Do not label the original creation identity as an observation.
                            dev: None,
                            ino: None,
                        },
                    );
                    self.record_conflict(
                        &item.temp_rel_key,
                        &self.abs_root.join(&item.temp_rel),
                        ConflictKind::AmbiguousStagedTempFile,
                        Some(reason),
                    );
                }
            }
        }
        self.manifest.staged_temps.remove(&item.temp_rel_key);
    }

    fn abort_pending_writes(
        &mut self,
        remaining: &mut [PreparedWrite],
        prior_files: &BTreeMap<String, ManifestFileEntry>,
    ) {
        for item in remaining {
            self.cleanup_prepared_temp(item);
            if let Some(prev) = prior_files.get(&item.write.key) {
                self.manifest
                    .files
                    .insert(item.write.key.clone(), prev.clone());
            } else {
                self.manifest.files.remove(&item.write.key);
            }
        }
        self.manifest.updated_at = utc_now();
        let _ = self.manifest.save_validated(&self.abs_root);
    }

    pub fn flush(&mut self) -> Result<(), GeneratedError> {
        if self.staged_writes.is_empty() {
            if self.manifest_dirty {
                self.manifest.save_validated(&self.abs_root)?;
                self.manifest_existed = true;
                self.manifest_dirty = false;
            }
            return Ok(());
        }

        #[cfg(not(unix))]
        {
            return Err(GeneratedError::UnsafePath {
                path: self.abs_root.clone(),
                reason: "descriptor-relative publication requires Unix".to_owned(),
            });
        }

        #[cfg(unix)]
        {
            let prior_files = self.manifest.files.clone();
            let staged = std::mem::take(&mut self.staged_writes);

            let mut prepared = Vec::with_capacity(staged.len());
            for write in staged {
                let Some((parent_dir, _target_leaf)) = open_confined_parent_dir(
                    &self.abs_root,
                    &self.canonical_root,
                    &write.clean_rel,
                    false,
                )?
                else {
                    return Err(GeneratedError::UnsafePath {
                        path: write.full_path.clone(),
                        reason: "target parent directory removed before staging".to_owned(),
                    });
                };
                let leaf = write
                    .clean_rel
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("generated");
                let (staging_nonce, temp_leaf) = allocate_uncolliding_temp_name(&parent_dir, leaf)?;
                let rel_parent = write.clean_rel.parent().unwrap_or_else(|| Path::new(""));
                let temp_rel = if rel_parent.as_os_str().is_empty() {
                    PathBuf::from(&temp_leaf)
                } else {
                    rel_parent.join(&temp_leaf)
                };
                let temp_rel_key = normalize_rel_path(&temp_rel);
                prepared.push(PreparedWrite {
                    write,
                    staging_nonce,
                    temp_rel,
                    temp_rel_key,
                    temp_leaf,
                    parent_dev: parent_dir.dev,
                    parent_ino: parent_dir.ino,
                    creation_state: ExclusiveCreationState::NotCreated,
                });
            }

            // Phase 1: Write-ahead proposal journal (Proposed) before attempting exclusive creation.
            for item in &prepared {
                self.manifest.staged_temps.insert(
                    item.temp_rel_key.clone(),
                    StagedTempEntry {
                        target_key: item.write.key.clone(),
                        expected_sha256: item.write.new_sha256.clone(),
                        staging_nonce: Some(item.staging_nonce.clone()),
                        expected_size: Some(item.write.content.len() as u64),
                        observed_size: None,
                        dev: None,
                        ino: None,
                        parent_dev: Some(item.parent_dev),
                        parent_ino: Some(item.parent_ino),
                        created_ctime_sec: None,
                        created_ctime_nsec: None,
                        observed_partial_sha256: None,
                        phase: StagedTempPhase::Proposed,
                    },
                );
                let (sha_before, uncommitted_create) = match &item.write.previous_sha256 {
                    Some(prev) => (prev.clone(), false),
                    None => (item.write.new_sha256.clone(), true),
                };
                self.manifest.files.insert(
                    item.write.key.clone(),
                    ManifestFileEntry {
                        sha256: sha_before,
                        pending_sha256: Some(item.write.new_sha256.clone()),
                        uncommitted_create,
                        generated_at: item.write.generated_at.clone(),
                        resource_identity: item.write.resource_identity.clone(),
                        profile: item.write.profile.clone(),
                        schema_version: 1,
                    },
                );
            }
            self.manifest.updated_at = utc_now();
            if let Err(err) = self.manifest.save_validated(&self.abs_root) {
                self.manifest.files = prior_files;
                self.manifest.staged_temps.clear();
                return Err(err);
            }
            self.manifest_existed = true;

            // Phase 2: Exclusive descriptor-relative creation, write, sync, and durable
            // registration of actual (dev, ino, ctime, observed_size, phase: Synced) proof.
            for idx in 0..prepared.len() {
                let (
                    temp_rel,
                    temp_leaf,
                    parent_dev,
                    parent_ino,
                    temp_rel_key,
                    content,
                    target_full_path,
                ) = {
                    let item = &prepared[idx];
                    (
                        item.temp_rel.clone(),
                        item.temp_leaf.clone(),
                        item.parent_dev,
                        item.parent_ino,
                        item.temp_rel_key.clone(),
                        item.write.content.clone(),
                        item.write.full_path.clone(),
                    )
                };

                let parent_dir = match open_confined_parent_dir(
                    &self.abs_root,
                    &self.canonical_root,
                    &temp_rel,
                    false,
                ) {
                    Ok(Some((dir, _))) if dir.dev == parent_dev && dir.ino == parent_ino => dir,
                    Ok(Some(_)) => {
                        let err = GeneratedError::SymlinkEscape {
                            path: target_full_path,
                        };
                        self.abort_pending_writes(&mut prepared, &prior_files);
                        return Err(err);
                    }
                    Ok(None) => {
                        let err = GeneratedError::UnsafePath {
                            path: target_full_path,
                            reason: "target parent directory removed before staging".to_owned(),
                        };
                        self.abort_pending_writes(&mut prepared, &prior_files);
                        return Err(err);
                    }
                    Err(err) => {
                        self.abort_pending_writes(&mut prepared, &prior_files);
                        return Err(err);
                    }
                };

                let (mut file, created_stat) =
                    match parent_dir.create_exclusive_at(&temp_leaf, 0o600) {
                        Ok(res) => res,
                        Err(err) => {
                            // Exclusive creation failed: item's creation_state remains NotCreated so
                            // abort_pending_writes will NOT unlink any colliding file at temp_leaf.
                            self.abort_pending_writes(&mut prepared, &prior_files);
                            return Err(GeneratedError::Io(err));
                        }
                    };
                prepared[idx].creation_state = ExclusiveCreationState::Created {
                    dev: created_stat.st_dev,
                    ino: created_stat.st_ino,
                    parent_dev: parent_dir.dev,
                    parent_ino: parent_dir.ino,
                };

                if let Err(err) = file.write_all(&content).and_then(|()| file.sync_all()) {
                    drop(file);
                    self.abort_pending_writes(&mut prepared, &prior_files);
                    return Err(GeneratedError::Io(err));
                }
                let mut synced_stat: libc::stat = unsafe { std::mem::zeroed() };
                if unsafe { libc::fstat(file.as_raw_fd(), &mut synced_stat) } != 0 {
                    let err = std::io::Error::last_os_error();
                    drop(file);
                    self.abort_pending_writes(&mut prepared, &prior_files);
                    return Err(GeneratedError::Io(err));
                }
                drop(file);

                if let Some(meta_entry) = self.manifest.staged_temps.get_mut(&temp_rel_key) {
                    meta_entry.dev = Some(synced_stat.st_dev);
                    meta_entry.ino = Some(synced_stat.st_ino);
                    meta_entry.observed_size = Some(synced_stat.st_size as u64);
                    meta_entry.created_ctime_sec = Some(synced_stat.st_ctime);
                    meta_entry.created_ctime_nsec = Some(synced_stat.st_ctime_nsec);
                    meta_entry.phase = StagedTempPhase::Synced;
                }
            }

            self.manifest.updated_at = utc_now();
            if let Err(err) = self.manifest.save_validated(&self.abs_root) {
                self.abort_pending_writes(&mut prepared, &prior_files);
                return Err(err);
            }

            // Phase 3: Descriptor-relative revalidation and publication.
            let total = prepared.len();
            for idx in 0..total {
                let (
                    clean_rel,
                    key,
                    full_path,
                    new_sha256,
                    previous_sha256,
                    temp_rel_key,
                    temp_leaf,
                    parent_dev,
                    parent_ino,
                    creation_state,
                ) = {
                    let item = &prepared[idx];
                    (
                        item.write.clean_rel.clone(),
                        item.write.key.clone(),
                        item.write.full_path.clone(),
                        item.write.new_sha256.clone(),
                        item.write.previous_sha256.clone(),
                        item.temp_rel_key.clone(),
                        item.temp_leaf.clone(),
                        item.parent_dev,
                        item.parent_ino,
                        item.creation_state,
                    )
                };

                let (parent_dir, target_leaf) = match open_confined_parent_dir(
                    &self.abs_root,
                    &self.canonical_root,
                    &clean_rel,
                    false,
                ) {
                    Ok(Some((dir, leaf))) if dir.dev == parent_dev && dir.ino == parent_ino => {
                        (dir, leaf)
                    }
                    Ok(Some(_)) => {
                        let err = GeneratedError::SymlinkEscape { path: full_path };
                        self.abort_pending_writes(&mut prepared[idx..], &prior_files);
                        return Err(err);
                    }
                    Ok(None) => {
                        let err = GeneratedError::UnsafePath {
                            path: full_path,
                            reason: "target parent directory disappeared before publication"
                                .to_owned(),
                        };
                        self.abort_pending_writes(&mut prepared[idx..], &prior_files);
                        return Err(err);
                    }
                    Err(err) => {
                        self.abort_pending_writes(&mut prepared[idx..], &prior_files);
                        return Err(err);
                    }
                };

                // Revalidate our staged temp file was not externally replaced prior to publication.
                let ExclusiveCreationState::Created { dev, ino, .. } = creation_state else {
                    let err = GeneratedError::UnsafePath {
                        path: parent_dir.path.join(&temp_leaf),
                        reason: "staged temporary file missing creation identity".to_owned(),
                    };
                    self.abort_pending_writes(&mut prepared[idx..], &prior_files);
                    return Err(err);
                };
                match parent_dir.fstatat_nofollow(&temp_leaf) {
                    Ok(Some(st))
                        if (st.st_mode & libc::S_IFMT) == libc::S_IFREG
                            && st.st_dev == dev
                            && st.st_ino == ino => {}
                    Ok(other) => {
                        let reason = "staged temporary file externally replaced before publication (inspect manually before removing if unwanted)".to_owned();
                        let temp_full = parent_dir.path.join(&temp_leaf);
                        let (obs_dev, obs_ino) = match other {
                            Some(st) => (Some(st.st_dev), Some(st.st_ino)),
                            None => (None, None),
                        };
                        self.manifest.staged_temps.remove(&temp_rel_key);
                        self.manifest.preserved_temp_artifacts.insert(
                            temp_rel_key.clone(),
                            PreservedTempArtifact {
                                target_key: key.clone(),
                                reason: reason.clone(),
                                detected_at: utc_now(),
                                dev: obs_dev,
                                ino: obs_ino,
                            },
                        );
                        self.record_conflict(
                            &temp_rel_key,
                            &temp_full,
                            ConflictKind::AmbiguousStagedTempFile,
                            Some(reason.clone()),
                        );
                        // Leave the externally replaced temp file untouched; dispose remaining items.
                        prepared[idx].creation_state = ExclusiveCreationState::Disposed;
                        self.abort_pending_writes(&mut prepared[idx..], &prior_files);
                        return Err(GeneratedError::UnsafePath {
                            path: temp_full,
                            reason,
                        });
                    }
                    Err(err) => {
                        self.abort_pending_writes(&mut prepared[idx..], &prior_files);
                        return Err(err);
                    }
                }

                match previous_sha256.as_deref() {
                    None => match parent_dir.rename_noreplace_at(&temp_leaf, &target_leaf) {
                        Ok(()) => {
                            prepared[idx].creation_state = ExclusiveCreationState::Disposed;
                            self.manifest.staged_temps.remove(&temp_rel_key);
                            if let Some(entry) = self.manifest.files.get_mut(&key) {
                                entry.sha256 = new_sha256;
                                entry.pending_sha256 = None;
                                entry.uncommitted_create = false;
                            }
                            if let Err(sync_err) = parent_dir.sync() {
                                self.abort_pending_writes(&mut prepared[idx + 1..], &prior_files);
                                return Err(sync_err);
                            }
                            // The successful descriptor-relative publication is the
                            // ownership witness. Persist its committed entry before
                            // publishing another destination. A crash before this save
                            // leaves an ambiguous uncommitted destination to preserve.
                            self.manifest.updated_at = utc_now();
                            if let Err(err) = self.manifest.save_validated(&self.abs_root) {
                                self.abort_pending_writes(&mut prepared[idx + 1..], &prior_files);
                                return Err(err);
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                            self.cleanup_prepared_temp(&mut prepared[idx]);
                            if let Some(prev) = prior_files.get(&key) {
                                self.manifest.files.insert(key.clone(), prev.clone());
                            } else {
                                self.manifest.files.remove(&key);
                            }
                            match parent_dir.fstatat_nofollow(&target_leaf) {
                                Ok(Some(st)) if (st.st_mode & libc::S_IFMT) == libc::S_IFLNK => {
                                    self.abort_pending_writes(
                                        &mut prepared[idx + 1..],
                                        &prior_files,
                                    );
                                    return Err(GeneratedError::SymlinkEscape { path: full_path });
                                }
                                Ok(Some(st)) if (st.st_mode & libc::S_IFMT) != libc::S_IFREG => {
                                    self.abort_pending_writes(
                                        &mut prepared[idx + 1..],
                                        &prior_files,
                                    );
                                    return Err(GeneratedError::UnsafePath {
                                        path: full_path,
                                        reason: "newly created target is not a regular file"
                                            .to_owned(),
                                    });
                                }
                                Ok(_) | Err(_) => {
                                    self.record_conflict(
                                        &key,
                                        &full_path,
                                        ConflictKind::UnmanifestedExistingFile,
                                        None,
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            self.abort_pending_writes(&mut prepared[idx..], &prior_files);
                            return Err(GeneratedError::Io(err));
                        }
                    },
                    Some(expected_prev_sha) => {
                        match parent_dir.open_regular_read_at(&target_leaf) {
                            Ok(Some((mut target_file, _target_st))) => {
                                let current_sha = match compute_reader_sha256(&mut target_file) {
                                    Ok(sha) => sha,
                                    Err(err) => {
                                        self.abort_pending_writes(
                                            &mut prepared[idx..],
                                            &prior_files,
                                        );
                                        return Err(GeneratedError::Io(err));
                                    }
                                };
                                drop(target_file);
                                if current_sha == expected_prev_sha {
                                    if let Err(err) = parent_dir.rename_at(&temp_leaf, &target_leaf)
                                    {
                                        self.abort_pending_writes(
                                            &mut prepared[idx..],
                                            &prior_files,
                                        );
                                        return Err(GeneratedError::Io(err));
                                    }
                                    prepared[idx].creation_state = ExclusiveCreationState::Disposed;
                                    self.manifest.staged_temps.remove(&temp_rel_key);
                                    if let Some(entry) = self.manifest.files.get_mut(&key) {
                                        entry.sha256 = new_sha256;
                                        entry.pending_sha256 = None;
                                        entry.uncommitted_create = false;
                                    }
                                    if let Err(sync_err) = parent_dir.sync() {
                                        self.abort_pending_writes(
                                            &mut prepared[idx + 1..],
                                            &prior_files,
                                        );
                                        return Err(sync_err);
                                    }
                                } else {
                                    self.cleanup_prepared_temp(&mut prepared[idx]);
                                    if let Some(prev) = prior_files.get(&key) {
                                        self.manifest.files.insert(key.clone(), prev.clone());
                                    }
                                    self.record_conflict(
                                        &key,
                                        &full_path,
                                        ConflictKind::HumanModifiedGeneratedFile,
                                        None,
                                    );
                                }
                            }
                            Ok(None) => {
                                self.cleanup_prepared_temp(&mut prepared[idx]);
                                self.manifest.files.remove(&key);
                                self.record_conflict(
                                    &key,
                                    &full_path,
                                    ConflictKind::HumanModifiedGeneratedFile,
                                    None,
                                );
                            }
                            Err(err) => {
                                self.abort_pending_writes(&mut prepared[idx..], &prior_files);
                                return Err(err);
                            }
                        }
                    }
                }
            }

            // Phase 4: Final durable manifest save.
            self.manifest.staged_temps.clear();
            self.manifest.updated_at = utc_now();
            self.manifest.save_validated(&self.abs_root)?;
            self.manifest_dirty = false;
            Ok(())
        }
    }

    pub fn commit(mut self) -> Result<Vec<OwnershipConflict>, GeneratedError> {
        self.flush()?;
        Ok(std::mem::take(&mut self.conflicts))
    }
}

impl Drop for GeneratedSession {
    fn drop(&mut self) {
        self.staged_writes.clear();
    }
}

fn record_conflict_into(
    conflicts: &mut Vec<OwnershipConflict>,
    key: &str,
    full_path: &Path,
    kind: ConflictKind,
    reason: Option<String>,
) {
    if conflicts
        .iter()
        .any(|c| c.relative_path == key && c.kind == kind)
    {
        return;
    }
    match kind {
        ConflictKind::HumanModifiedGeneratedFile => {
            eprintln!(
                "StateMemory safety: Preserving human-modified generated file: {}",
                full_path.display()
            );
        }
        ConflictKind::UnmanifestedExistingFile => {
            eprintln!(
                "StateMemory safety: Preserving unmanifested existing file: {}",
                full_path.display()
            );
        }
        ConflictKind::AmbiguousStagedTempFile => {
            eprintln!(
                "StateMemory safety: Preserving temporary file with ambiguous ownership at {}: {} (inspect non-destructively before removing if unwanted)",
                full_path.display(),
                reason.as_deref().unwrap_or("ownership could not be verified")
            );
        }
        ConflictKind::DisabledProfilePreservedInHumanFile => {
            eprintln!(
                "StateMemory privacy/safety: Preserving human-modified or unmanifested disabled-profile file at {}: {} (stale generated evidence may remain until manually reviewed)",
                full_path.display(),
                reason
                    .as_deref()
                    .unwrap_or("file was modified or not owned cleanly by manifest")
            );
        }
    }
    conflicts.push(OwnershipConflict {
        relative_path: key.to_owned(),
        full_path: full_path.to_path_buf(),
        kind,
        reason,
    });
}

fn reconcile_interrupted_state(
    abs_root: &Path,
    canonical_root: &Path,
    manifest: &mut GeneratedManifest,
    conflicts: &mut Vec<OwnershipConflict>,
) -> Result<bool, GeneratedError> {
    let mut dirty = false;

    // Revalidate previously preserved ambiguous artifacts; prune metadata only if an operator
    // has already removed them on disk.
    let existing_preserved: Vec<String> =
        manifest.preserved_temp_artifacts.keys().cloned().collect();
    for temp_key in existing_preserved {
        #[cfg(unix)]
        {
            match open_confined_parent_dir(abs_root, canonical_root, Path::new(&temp_key), false) {
                Ok(Some((dir, leaf))) => {
                    if let Ok(None) = dir.fstatat_nofollow(&leaf) {
                        manifest.preserved_temp_artifacts.remove(&temp_key);
                        dirty = true;
                    }
                }
                Ok(None) => {
                    manifest.preserved_temp_artifacts.remove(&temp_key);
                    dirty = true;
                }
                Err(err) => return Err(err),
            }
        }
        #[cfg(not(unix))]
        {
            let _ = temp_key;
        }
    }

    let keys: Vec<String> = manifest
        .files
        .iter()
        .filter(|(_, entry)| entry.pending_sha256.is_some())
        .map(|(k, _)| k.clone())
        .collect();

    for key in keys {
        let Some(entry) = manifest.files.get(&key).cloned() else {
            continue;
        };
        let Some(pending) = entry.pending_sha256.as_ref() else {
            continue;
        };
        let rel_path = Path::new(&key);
        let disk_sha = {
            #[cfg(unix)]
            {
                match open_confined_parent_dir(abs_root, canonical_root, rel_path, false)? {
                    Some((parent_dir, target_leaf)) => {
                        match parent_dir.open_regular_read_at(&target_leaf)? {
                            Some((mut file, _)) => Some(compute_reader_sha256(&mut file)?),
                            None => None,
                        }
                    }
                    None => None,
                }
            }
            #[cfg(not(unix))]
            {
                let full_path =
                    ensure_confined_parent_dirs(abs_root, canonical_root, rel_path, false)?;
                match full_path {
                    Some(ref p) => match fs::symlink_metadata(p) {
                        Ok(meta) if !meta.file_type().is_symlink() && meta.is_file() => {
                            Some(compute_file_sha256(p)?)
                        }
                        Ok(meta) if meta.file_type().is_symlink() => {
                            return Err(GeneratedError::SymlinkEscape { path: p.clone() });
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                        Ok(_) => None,
                        Err(err) => return Err(GeneratedError::Io(err)),
                    },
                    None => None,
                }
            }
        };

        if entry.uncommitted_create {
            // A proposal or stale staging identity cannot prove final publication:
            // an unlinked inode may be reused with the same content. Only an entry
            // durably committed by the publisher establishes new-file ownership.
            if disk_sha.is_some() {
                record_conflict_into(
                    conflicts,
                    &key,
                    &abs_root.join(&key),
                    ConflictKind::UnmanifestedExistingFile,
                    Some("interrupted create has insufficient final-destination ownership evidence; existing file preserved".to_owned()),
                );
            }
            manifest.files.remove(&key);
            dirty = true;
        } else {
            match disk_sha {
                Some(ref sha) if sha == pending => {
                    if let Some(m) = manifest.files.get_mut(&key) {
                        m.sha256 = pending.clone();
                        m.pending_sha256 = None;
                    }
                    dirty = true;
                }
                Some(ref sha) if sha == &entry.sha256 => {
                    if let Some(m) = manifest.files.get_mut(&key) {
                        m.pending_sha256 = None;
                    }
                    dirty = true;
                }
                Some(_) => {
                    if let Some(m) = manifest.files.get_mut(&key) {
                        m.pending_sha256 = None;
                    }
                    dirty = true;
                }
                None => {
                    manifest.files.remove(&key);
                    dirty = true;
                }
            }
        }
    }

    // Reconcile manifest-registered temporary files using multi-factor ownership proof.
    if !manifest.staged_temps.is_empty() {
        let tracked = std::mem::take(&mut manifest.staged_temps);
        for (temp_key, temp_entry) in tracked {
            #[cfg(unix)]
            {
                let rel_path = Path::new(&temp_key);
                let Some((parent_dir, temp_leaf)) =
                    open_confined_parent_dir(abs_root, canonical_root, rel_path, false)?
                else {
                    dirty = true;
                    continue;
                };

                if temp_entry.parent_dev.is_some_and(|d| d != parent_dir.dev)
                    || temp_entry.parent_ino.is_some_and(|i| i != parent_dir.ino)
                {
                    let temp_full = parent_dir.path.join(&temp_leaf);
                    let reason = "parent directory identity mismatch for staged temporary file; inspect manually before removing if unwanted".to_owned();
                    let (obs_dev, obs_ino) = match parent_dir.fstatat_nofollow(&temp_leaf)? {
                        Some(st) => (Some(st.st_dev), Some(st.st_ino)),
                        None => (None, None),
                    };
                    manifest.preserved_temp_artifacts.insert(
                        temp_key.clone(),
                        PreservedTempArtifact {
                            target_key: temp_entry.target_key.clone(),
                            reason: reason.clone(),
                            detected_at: utc_now(),
                            dev: obs_dev,
                            ino: obs_ino,
                        },
                    );
                    record_conflict_into(
                        conflicts,
                        &temp_key,
                        &temp_full,
                        ConflictKind::AmbiguousStagedTempFile,
                        Some(reason),
                    );
                    dirty = true;
                    continue;
                }

                let Some((mut file, stat)) = parent_dir.open_regular_read_at(&temp_leaf)? else {
                    dirty = true;
                    continue;
                };

                let actual_size = stat.st_size as u64;
                let actual_dev = stat.st_dev;
                let actual_ino = stat.st_ino;
                let actual_sha256 = compute_reader_sha256(&mut file)?;
                drop(file);

                let temp_full = parent_dir.path.join(&temp_leaf);
                let nonce_matches = temp_entry
                    .staging_nonce
                    .as_deref()
                    .is_some_and(|nonce| !nonce.is_empty() && temp_leaf.ends_with(nonce));
                let id_matches = temp_entry.dev == Some(actual_dev)
                    && temp_entry.ino == Some(actual_ino)
                    && temp_entry.parent_dev == Some(parent_dir.dev)
                    && temp_entry.parent_ino == Some(parent_dir.ino);

                let verdict: Result<(), String> = match temp_entry.phase {
                    StagedTempPhase::Proposed => Err(
                        "uncertain ownership after interruption before durable registration; inspect manually with stat/cat before removing if unwanted".to_owned(),
                    ),
                    StagedTempPhase::Synced => {
                        if !nonce_matches {
                            Err("missing or mismatched staging nonce on temporary file; inspect manually before removing if unwanted".to_owned())
                        } else if !id_matches {
                            Err("externally replaced temporary file (device/inode mismatch); inspect manually before removing if unwanted".to_owned())
                        } else if actual_sha256 != temp_entry.expected_sha256 {
                            Err("registered temporary file content mismatch against expected SHA-256; inspect manually before removing if unwanted".to_owned())
                        } else if temp_entry
                            .expected_size
                            .is_some_and(|expected| expected != actual_size)
                        {
                            Err("registered temporary file size mismatch against expected byte length; inspect manually before removing if unwanted".to_owned())
                        } else {
                            Ok(())
                        }
                    }
                    StagedTempPhase::Created => {
                        let ctime_matches = temp_entry.created_ctime_sec == Some(stat.st_ctime)
                            && temp_entry.created_ctime_nsec == Some(stat.st_ctime_nsec);
                        let mode_matches = (stat.st_mode & 0o777) == 0o600;
                        let size_bounded = temp_entry
                            .expected_size
                            .is_some_and(|expected| actual_size <= expected);
                        let partial_matches = (actual_size == 0
                            && temp_entry.observed_size == Some(0))
                            || (temp_entry.observed_size == Some(actual_size)
                                && temp_entry.observed_partial_sha256.as_deref()
                                    == Some(actual_sha256.as_str()))
                            || actual_sha256 == temp_entry.expected_sha256;

                        if !nonce_matches {
                            Err("missing or mismatched staging nonce on partial temporary file; inspect manually before removing if unwanted".to_owned())
                        } else if !id_matches || !ctime_matches || !mode_matches {
                            Err("partial temporary file identity or creation metadata mismatch; inspect manually before removing if unwanted".to_owned())
                        } else if !size_bounded || !partial_matches {
                            Err("partial temporary file content could not be verified as StateMemory-owned; inspect manually before removing if unwanted".to_owned())
                        } else {
                            Ok(())
                        }
                    }
                };

                match verdict {
                    Ok(()) => {
                        parent_dir.unlink_at(&temp_leaf)?;
                        parent_dir.sync()?;
                        dirty = true;
                    }
                    Err(reason) => {
                        manifest.preserved_temp_artifacts.insert(
                            temp_key.clone(),
                            PreservedTempArtifact {
                                target_key: temp_entry.target_key.clone(),
                                reason: reason.clone(),
                                detected_at: utc_now(),
                                dev: Some(actual_dev),
                                ino: Some(actual_ino),
                            },
                        );
                        record_conflict_into(
                            conflicts,
                            &temp_key,
                            &temp_full,
                            ConflictKind::AmbiguousStagedTempFile,
                            Some(reason),
                        );
                        dirty = true;
                    }
                }
            }
            #[cfg(not(unix))]
            {
                let _ = (temp_key, temp_entry);
                dirty = true;
            }
        }
    }

    if dirty {
        manifest.updated_at = utc_now();
    }
    Ok(dirty)
}

pub fn publish_manifest_file(
    generated_root: &Path,
    rel_path: &Path,
    content: &[u8],
    resource_identity: &str,
    profile: &str,
    timestamp: &str,
) -> Result<WriteOutcome, GeneratedError> {
    let (_, key) = validate_relative_target(generated_root, generated_root, rel_path)?;
    let mut session = GeneratedSession::open(generated_root)?;
    let outcome = session.stage_file(
        rel_path,
        content,
        resource_identity,
        profile,
        timestamp,
        false,
    )?;
    let conflicts = session.commit()?;
    if let Some(conflict) = conflicts
        .into_iter()
        .find(|c| c.relative_path == key && c.kind != ConflictKind::AmbiguousStagedTempFile)
    {
        return Ok(match conflict.kind {
            ConflictKind::HumanModifiedGeneratedFile => WriteOutcome::PreservedUserModification,
            ConflictKind::UnmanifestedExistingFile => WriteOutcome::PreservedUnmanifested,
            ConflictKind::DisabledProfilePreservedInHumanFile => {
                WriteOutcome::PreservedUserModification
            }
            ConflictKind::AmbiguousStagedTempFile => unreachable!(),
        });
    }
    Ok(outcome)
}

pub fn ensure_confined_vault_directory(
    vault_root: &Path,
    rel_dir: &Path,
) -> Result<PathBuf, GeneratedError> {
    let Some((abs_root, canonical_root)) = validate_generated_root(vault_root, true)? else {
        return Err(GeneratedError::UnsafePath {
            path: vault_root.to_path_buf(),
            reason: "failed to prepare vault root".to_owned(),
        });
    };
    check_no_parent_dir(rel_dir)?;
    let mut cur = abs_root;
    for comp in rel_dir.components() {
        let Component::Normal(seg) = comp else {
            return Err(GeneratedError::UnsafePath {
                path: rel_dir.to_path_buf(),
                reason: "invalid directory component".to_owned(),
            });
        };
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(GeneratedError::SymlinkEscape { path: cur });
                }
                if !meta.is_dir() {
                    return Err(GeneratedError::UnsafePath {
                        path: cur,
                        reason: "path component is not a directory".to_owned(),
                    });
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&cur)?;
            }
            Err(err) => return Err(GeneratedError::Io(err)),
        }
        let canon = fs::canonicalize(&cur)?;
        if !canon.starts_with(&canonical_root) {
            return Err(GeneratedError::SymlinkEscape { path: cur });
        }
    }
    Ok(cur)
}

pub fn write_new_confined_vault_file(
    vault_root: &Path,
    rel_path: &Path,
    content: &[u8],
) -> Result<bool, GeneratedError> {
    let Some((abs_root, canonical_root)) = validate_generated_root(vault_root, true)? else {
        return Err(GeneratedError::UnsafePath {
            path: vault_root.to_path_buf(),
            reason: "failed to prepare vault root".to_owned(),
        });
    };
    let (clean_rel, _) = validate_relative_target(&abs_root, vault_root, rel_path)?;
    let _full_path = ensure_confined_parent_dirs(&abs_root, &canonical_root, &clean_rel, true)?
        .expect("create_if_missing=true always yields Some(full_path)");

    #[cfg(unix)]
    {
        let Some((parent_dir, leaf)) =
            open_confined_parent_dir(&abs_root, &canonical_root, &clean_rel, false)?
        else {
            return Err(GeneratedError::UnsafePath {
                path: abs_root.join(&clean_rel),
                reason: "parent directory disappeared before creation".to_owned(),
            });
        };
        if let Some(st) = parent_dir.fstatat_nofollow(&leaf)? {
            if (st.st_mode & libc::S_IFMT) == libc::S_IFLNK {
                return Err(GeneratedError::SymlinkEscape {
                    path: parent_dir.path.join(&leaf),
                });
            }
            return Ok(false);
        }
        match parent_dir.create_exclusive_at(&leaf, 0o600) {
            Ok((mut file, created_st)) => {
                if let Err(err) = file.write_all(content).and_then(|()| file.sync_all()) {
                    drop(file);
                    if let Ok(Some(cur)) = parent_dir.fstatat_nofollow(&leaf) {
                        if (cur.st_mode & libc::S_IFMT) == libc::S_IFREG
                            && cur.st_dev == created_st.st_dev
                            && cur.st_ino == created_st.st_ino
                        {
                            let _ = parent_dir.unlink_at(&leaf);
                        }
                    }
                    return Err(GeneratedError::Io(err));
                }
                drop(file);
                parent_dir.sync()?;
                Ok(true)
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(err) => Err(GeneratedError::Io(err)),
        }
    }

    #[cfg(not(unix))]
    {
        let full_path = _full_path;
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        match opts.open(&full_path) {
            Ok(mut file) => {
                file.write_all(content)?;
                file.sync_all()?;
                if let Some(parent) = full_path.parent() {
                    sync_dir(parent)?;
                }
                Ok(true)
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(err) => Err(GeneratedError::Io(err)),
        }
    }
}

pub(crate) fn safe_purge_generated_root_locked(
    root: &Path,
) -> Result<Vec<PathBuf>, GeneratedError> {
    let Some((abs_root, canonical_root)) = validate_generated_root(root, false)? else {
        return Ok(Vec::new());
    };

    let mut purged = Vec::new();
    let _lock = ManifestLockGuard::acquire(&abs_root)?;
    // Validate the manifest before performing any recovery or purge mutations.
    let (mut manifest, manifest_existed) = GeneratedManifest::load_from_root(&abs_root)?;
    let mut _recovery_conflicts = Vec::new();
    let reconciled_dirty = reconcile_interrupted_state(
        &abs_root,
        &canonical_root,
        &mut manifest,
        &mut _recovery_conflicts,
    )?;

    let mut preserved_entries = false;
    if let Err(err) = purge_recursive(
        &abs_root,
        &abs_root,
        root,
        &mut manifest,
        &mut purged,
        &mut preserved_entries,
    ) {
        if (manifest_existed || reconciled_dirty) && !purged.is_empty() {
            let _ = manifest.save_validated(&abs_root);
        }
        return Err(err);
    }

    if !preserved_entries {
        let manifest_path = GeneratedManifest::manifest_path(&abs_root);
        if manifest_existed || manifest_path.exists() {
            if let Ok(meta) = fs::symlink_metadata(&manifest_path) {
                if !meta.file_type().is_symlink() && meta.is_file() {
                    fs::remove_file(&manifest_path)?;
                    purged.push(root.join(MANIFEST_FILENAME));
                    sync_dir(&abs_root)?;
                }
            }
        } else if reconciled_dirty {
            sync_dir(&abs_root)?;
        }
        // Retain the managed root directory and .statememory-manifest.lock so concurrent
        // lock holders always contend on the same stable lock-file inode.
    } else if manifest_existed || reconciled_dirty {
        manifest.save_validated(&abs_root)?;
    }

    purged.sort();
    Ok(purged)
}

fn purge_recursive(
    dir: &Path,
    abs_root: &Path,
    raw_root: &Path,
    manifest: &mut GeneratedManifest,
    purged: &mut Vec<PathBuf>,
    preserved_entries: &mut bool,
) -> Result<(), GeneratedError> {
    let mut dir_mutated = false;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;

        if meta.file_type().is_symlink() {
            *preserved_entries = true;
            continue;
        }

        if meta.is_dir() {
            let mut sub_preserved = false;
            purge_recursive(
                &path,
                abs_root,
                raw_root,
                manifest,
                purged,
                &mut sub_preserved,
            )?;
            if !sub_preserved && fs::remove_dir(&path).is_ok() {
                let rel = path.strip_prefix(abs_root).unwrap_or(&path);
                purged.push(raw_root.join(rel));
                dir_mutated = true;
            } else {
                *preserved_entries = true;
            }
        } else if meta.is_file() {
            let filename = path.file_name().and_then(|f| f.to_str()).unwrap_or("");
            if filename == MANIFEST_FILENAME || filename == MANIFEST_LOCK_FILENAME {
                continue;
            }

            let rel = path
                .strip_prefix(abs_root)
                .map_err(|_| GeneratedError::UnsafePath {
                    path: path.clone(),
                    reason: "file outside generated_root".to_owned(),
                })?;
            let key = normalize_rel_path(rel);

            let owned = if let Some(m_entry) = manifest.files.get(&key) {
                compute_file_sha256(&path)
                    .map(|sha| sha == m_entry.sha256)
                    .unwrap_or(false)
            } else {
                false
            };

            if owned {
                fs::remove_file(&path)?;
                manifest.files.remove(&key);
                manifest.updated_at = utc_now();
                purged.push(raw_root.join(rel));
                dir_mutated = true;
            } else {
                eprintln!(
                    "StateMemory safety: Preserving user or modified file in purge: {}",
                    path.display()
                );
                *preserved_entries = true;
            }
        } else {
            *preserved_entries = true;
        }
    }
    if dir_mutated {
        sync_dir(dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use tempfile::tempdir;

    type SyncDirObserver = Box<dyn FnMut(usize)>;

    thread_local! {
        static SYNC_DIR_OBSERVER: RefCell<Option<SyncDirObserver>> = RefCell::new(None);
        static INJECTED_SYNC_DIR_CALLS: Cell<usize> = const { Cell::new(0) };
        static FAIL_SYNC_DIR_ON_CALL: Cell<Option<usize>> = const { Cell::new(None) };
        static FAIL_SYNC_ALL_ON_CALL: Cell<Option<usize>> = const { Cell::new(None) };
        static FORCED_TEMP_NAMES: RefCell<VecDeque<Option<(String, String)>>> = const { RefCell::new(VecDeque::new()) };
    }

    pub(super) fn take_forced_temp_name() -> Option<(String, String)> {
        FORCED_TEMP_NAMES.with(|q| q.borrow_mut().pop_front().flatten())
    }

    struct ForcedTempNameGuard;
    impl ForcedTempNameGuard {
        fn push_sequence(items: Vec<Option<(String, String)>>) -> Self {
            FORCED_TEMP_NAMES.with(|q| {
                let mut q = q.borrow_mut();
                q.clear();
                q.extend(items);
            });
            Self
        }
    }
    impl Drop for ForcedTempNameGuard {
        fn drop(&mut self) {
            FORCED_TEMP_NAMES.with(|q| q.borrow_mut().clear());
        }
    }

    pub(super) fn check_injected_sync_dir_error() -> Result<(), GeneratedError> {
        let call = INJECTED_SYNC_DIR_CALLS.with(|c| {
            let next = c.get() + 1;
            c.set(next);
            next
        });
        SYNC_DIR_OBSERVER.with(|observer| {
            if let Some(observer) = observer.borrow_mut().as_mut() {
                observer(call);
            }
        });
        if FAIL_SYNC_DIR_ON_CALL.with(|f| f.get()) == Some(call) {
            return Err(GeneratedError::Io(std::io::Error::other(format!(
                "injected sync_dir open failure on call {call}"
            ))));
        }
        Ok(())
    }

    pub(super) fn check_injected_sync_all_error() -> Result<(), GeneratedError> {
        let call = INJECTED_SYNC_DIR_CALLS.with(|c| c.get());
        if FAIL_SYNC_ALL_ON_CALL.with(|f| f.get()) == Some(call) {
            return Err(GeneratedError::Io(std::io::Error::other(format!(
                "injected sync_dir sync_all failure on call {call}"
            ))));
        }
        Ok(())
    }

    struct SyncInjectionGuard;

    impl SyncInjectionGuard {
        fn fail_sync_dir_on(call: usize) -> Self {
            INJECTED_SYNC_DIR_CALLS.with(|c| c.set(0));
            FAIL_SYNC_DIR_ON_CALL.with(|f| f.set(Some(call)));
            FAIL_SYNC_ALL_ON_CALL.with(|f| f.set(None));
            Self
        }

        fn fail_sync_all_on(call: usize) -> Self {
            INJECTED_SYNC_DIR_CALLS.with(|c| c.set(0));
            FAIL_SYNC_DIR_ON_CALL.with(|f| f.set(None));
            FAIL_SYNC_ALL_ON_CALL.with(|f| f.set(Some(call)));
            Self
        }
    }

    impl Drop for SyncInjectionGuard {
        fn drop(&mut self) {
            SYNC_DIR_OBSERVER.with(|observer| observer.borrow_mut().take());
            INJECTED_SYNC_DIR_CALLS.with(|c| c.set(0));
            FAIL_SYNC_DIR_ON_CALL.with(|f| f.set(None));
            FAIL_SYNC_ALL_ON_CALL.with(|f| f.set(None));
        }
    }

    fn count_temp_files(dir: &Path) -> usize {
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        let mut total = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(meta) = fs::symlink_metadata(&path) {
                if meta.is_dir() {
                    total += count_temp_files(&path);
                } else if meta.is_file()
                    && path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(TEMP_FILE_PREFIX))
                {
                    total += 1;
                }
            }
        }
        total
    }

    #[cfg(unix)]
    #[test]
    fn abort_cleanup_preserves_changed_content_on_created_inode() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let temp_leaf = ".statememory-tmp-abort-1";
        let temp_rel = Path::new(temp_leaf);
        let (parent, _) = open_confined_parent_dir(root, root, temp_rel, false)
            .unwrap()
            .unwrap();
        let (mut file, stat) = parent.create_exclusive_at(temp_leaf, 0o600).unwrap();
        file.write_all(b"owned bytes").unwrap();
        file.sync_all().unwrap();
        let mut state = ExclusiveCreationState::Created {
            dev: stat.st_dev,
            ino: stat.st_ino,
            parent_dev: parent.dev,
            parent_ino: parent.ino,
        };
        fs::write(root.join(temp_leaf), b"human bytes").unwrap();
        assert_eq!(
            fs::metadata(root.join(temp_leaf)).unwrap().ino(),
            stat.st_ino
        );
        assert!(!safe_unlink_created_temp(
            root,
            root,
            temp_rel,
            temp_leaf,
            &compute_sha256(b"owned bytes"),
            &mut state
        )
        .unwrap());
        assert_eq!(fs::read(root.join(temp_leaf)).unwrap(), b"human bytes");

        // Exercise the actual abort caller as well: preservation must survive the
        // rollback journal and be reported, rather than merely skipping unlink.
        let mut session = GeneratedSession::open(root).unwrap();
        session
            .stage_file(
                Path::new("new.md"),
                b"owned bytes",
                "note:new",
                "core",
                "2026-11-27T00:00:00Z",
                false,
            )
            .unwrap();
        let mut prepared = PreparedWrite {
            write: session.staged_writes.pop().unwrap(),
            staging_nonce: "abort-1".to_owned(),
            temp_rel: temp_rel.to_path_buf(),
            temp_rel_key: temp_leaf.to_owned(),
            temp_leaf: temp_leaf.to_owned(),
            parent_dev: parent.dev,
            parent_ino: parent.ino,
            creation_state: state,
        };
        session.abort_pending_writes(std::slice::from_mut(&mut prepared), &BTreeMap::new());
        assert!(session
            .manifest()
            .preserved_temp_artifacts
            .contains_key(temp_leaf));
        assert!(session.commit().unwrap().iter().any(|conflict| {
            conflict.relative_path == temp_leaf
                && conflict.kind == ConflictKind::AmbiguousStagedTempFile
        }));
        assert!(GeneratedManifest::load(root)
            .unwrap()
            .preserved_temp_artifacts
            .contains_key(temp_leaf));
        safe_purge_generated_root_locked(root).unwrap();
        assert_eq!(fs::read(root.join(temp_leaf)).unwrap(), b"human bytes");
    }

    #[test]
    fn new_publication_is_durably_committed_before_next_publication() {
        let fixture = tempdir().unwrap();
        let root = fixture.path().join("Generated");
        let mut session = GeneratedSession::open(&root).unwrap();
        for name in ["a.md", "b.md"] {
            session
                .stage_file(
                    Path::new(name),
                    b"generated content",
                    "note:new",
                    "core",
                    "2026-11-27T00:00:00Z",
                    false,
                )
                .unwrap();
        }
        let observed = std::rc::Rc::new(Cell::new(false));
        let seen = observed.clone();
        let journal_path = root.join(MANIFEST_FILENAME);
        {
            let _guard = SyncInjectionGuard::fail_sync_dir_on(usize::MAX);
            SYNC_DIR_OBSERVER.with(|observer| {
                *observer.borrow_mut() = Some(Box::new(move |call| {
                    // 1 proposal, 2 Synced registration, 3 first target directory,
                    // 4 first committed entry save. At 5 (second publication), the
                    // first save's directory sync has already returned successfully.
                    if call == 5 {
                        let manifest: GeneratedManifest =
                            serde_json::from_slice(&fs::read(&journal_path).unwrap()).unwrap();
                        assert!(!manifest.files["a.md"].uncommitted_create);
                        assert!(manifest.files["a.md"].pending_sha256.is_none());
                        assert!(manifest.files["b.md"].uncommitted_create);
                        assert!(manifest.files["b.md"].pending_sha256.is_some());
                        seen.set(true);
                    }
                }));
            });
            assert!(session.commit().unwrap().is_empty());
        }
        assert!(
            observed.get(),
            "publication checkpoint must have been observed"
        );
        let reopened = GeneratedSession::open(&root).unwrap();
        for name in ["a.md", "b.md"] {
            assert!(reopened
                .manifest()
                .is_file_owned_and_unmodified(&root, Path::new(name)));
        }
        assert!(reopened.commit().unwrap().is_empty());
    }

    #[test]
    fn manifest_round_trip_and_sha256_verification() {
        let dir = tempdir().unwrap();
        let root = dir.path();

        let mut manifest = GeneratedManifest::new();
        let note_rel = Path::new("Projects/Details/demo.md");
        let content = b"# Demo Project\nAutogenerated";
        manifest.record_file(
            note_rel,
            content,
            "project:demo",
            "developer",
            "2026-09-20T12:00:00Z",
        );

        manifest.save(root).unwrap();

        let loaded = GeneratedManifest::load(root).unwrap();
        assert_eq!(loaded.files.len(), 1);
        assert!(loaded.files.contains_key("Projects/Details/demo.md"));

        let full_path = root.join(note_rel);
        fs::create_dir_all(full_path.parent().unwrap()).unwrap();
        fs::write(&full_path, content).unwrap();

        assert!(loaded.is_file_owned_and_unmodified(root, note_rel));
        assert!(loaded.can_overwrite_or_write(root, note_rel));

        // Modify file on disk (simulate human edit)
        fs::write(&full_path, b"# Demo Project\nHuman modified!").unwrap();
        assert!(!loaded.is_file_owned_and_unmodified(root, note_rel));
        assert!(!loaded.can_overwrite_or_write(root, note_rel));
    }

    #[test]
    fn unmanifested_file_blocks_write_and_ownership() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let manifest = GeneratedManifest::new();

        let user_file = Path::new("MyNotes.md");
        let full_path = root.join(user_file);
        fs::write(&full_path, b"Personal notes").unwrap();

        assert!(!manifest.is_file_owned_and_unmodified(root, user_file));
        assert!(!manifest.can_overwrite_or_write(root, user_file));

        // Even with a reserved SM filename like Dashboard.md, unmanifested files are preserved.
        let dash = Path::new("Dashboard.md");
        fs::write(root.join(dash), b"# Human Dashboard").unwrap();
        let outcome = publish_manifest_file(
            root,
            dash,
            b"# Generated Dashboard",
            "bear:dashboard",
            "ai",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();
        assert_eq!(outcome, WriteOutcome::PreservedUnmanifested);
        assert_eq!(
            fs::read_to_string(root.join(dash)).unwrap(),
            "# Human Dashboard"
        );
    }

    #[test]
    fn corrupt_manifest_fails_closed() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("Generated");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(MANIFEST_FILENAME), "{corrupt json").unwrap();

        let err = publish_manifest_file(
            &root,
            Path::new("Dashboard.md"),
            b"test",
            "dash",
            "core",
            "2026-09-20T12:00:00Z",
        )
        .unwrap_err();
        assert!(matches!(err, GeneratedError::CorruptManifest { .. }));
        assert!(!root.join("Dashboard.md").exists());
    }

    #[test]
    fn sync_failure_during_staging_manifest_save_propagates_and_leaves_clean_state() {
        let dir = tempdir().unwrap();
        let gen = dir.path().join("Generated");
        publish_manifest_file(
            &gen,
            Path::new("Projects/Details/demo.md"),
            b"# v1\n",
            "project:demo",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();

        let mut session = GeneratedSession::open(&gen).unwrap();
        session
            .stage_file(
                Path::new("Projects/Details/demo.md"),
                b"# v2\n",
                "project:demo",
                "developer",
                "2026-09-20T12:01:00Z",
                false,
            )
            .unwrap();

        let err = {
            let _guard = SyncInjectionGuard::fail_sync_all_on(1);
            session.commit().unwrap_err()
        };
        assert!(matches!(err, GeneratedError::Io(_)));
        assert_eq!(
            fs::read_to_string(gen.join("Projects/Details/demo.md")).unwrap(),
            "# v1\n"
        );
        assert_eq!(count_temp_files(&gen), 0);

        let reopened = GeneratedSession::open(&gen).unwrap();
        assert!(reopened.manifest().staged_temps.is_empty());
        assert_eq!(
            reopened
                .manifest()
                .files
                .get("Projects/Details/demo.md")
                .unwrap()
                .sha256,
            compute_sha256(b"# v1\n")
        );
    }

    #[test]
    fn sync_failure_on_parent_dir_after_rename_propagates_and_recovers_manifest() {
        let dir = tempdir().unwrap();
        let gen = dir.path().join("Generated");
        publish_manifest_file(
            &gen,
            Path::new("Projects/Details/a.md"),
            b"# a v1\n",
            "project:a",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();
        publish_manifest_file(
            &gen,
            Path::new("Projects/Details/b.md"),
            b"# b v1\n",
            "project:b",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();

        let mut session = GeneratedSession::open(&gen).unwrap();
        session
            .stage_file(
                Path::new("Projects/Details/a.md"),
                b"# a v2\n",
                "project:a",
                "developer",
                "2026-09-20T12:01:00Z",
                false,
            )
            .unwrap();
        session
            .stage_file(
                Path::new("Projects/Details/b.md"),
                b"# b v2\n",
                "project:b",
                "developer",
                "2026-09-20T12:01:00Z",
                false,
            )
            .unwrap();

        // Call 1 = Phase 1 proposal sync; Call 2 = Phase 2 ownership-registration sync;
        // Call 3 = parent dir sync after renaming a.md.
        let err = {
            let _guard = SyncInjectionGuard::fail_sync_dir_on(3);
            session.commit().unwrap_err()
        };
        assert!(matches!(err, GeneratedError::Io(_)));
        assert_eq!(count_temp_files(&gen), 0);

        let reopened = GeneratedSession::open(&gen).unwrap();
        assert!(reopened.manifest().staged_temps.is_empty());
        assert_eq!(
            fs::read_to_string(gen.join("Projects/Details/a.md")).unwrap(),
            "# a v2\n"
        );
        assert_eq!(
            fs::read_to_string(gen.join("Projects/Details/b.md")).unwrap(),
            "# b v1\n"
        );
        assert!(reopened
            .manifest()
            .is_file_owned_and_unmodified(&gen, Path::new("Projects/Details/a.md")));
        assert!(reopened
            .manifest()
            .is_file_owned_and_unmodified(&gen, Path::new("Projects/Details/b.md")));
    }

    #[test]
    fn sync_failure_on_final_manifest_save_propagates_and_recovers_on_next_open() {
        let dir = tempdir().unwrap();
        let gen = dir.path().join("Generated");
        publish_manifest_file(
            &gen,
            Path::new("Projects/Details/demo.md"),
            b"# v1\n",
            "project:demo",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();

        let mut session = GeneratedSession::open(&gen).unwrap();
        session
            .stage_file(
                Path::new("Projects/Details/demo.md"),
                b"# v2\n",
                "project:demo",
                "developer",
                "2026-09-20T12:01:00Z",
                false,
            )
            .unwrap();

        // Call 1 = Phase 1 proposal sync, Call 2 = Phase 2 ownership sync,
        // Call 3 = target parent dir sync, Call 4 = Phase 4 final manifest sync.
        let err = {
            let _guard = SyncInjectionGuard::fail_sync_all_on(4);
            session.commit().unwrap_err()
        };
        assert!(matches!(err, GeneratedError::Io(_)));

        let reopened = GeneratedSession::open(&gen).unwrap();
        assert!(reopened.manifest().staged_temps.is_empty());
        assert!(reopened
            .manifest()
            .files
            .get("Projects/Details/demo.md")
            .unwrap()
            .pending_sha256
            .is_none());
        assert!(reopened
            .manifest()
            .is_file_owned_and_unmodified(&gen, Path::new("Projects/Details/demo.md")));
        assert_eq!(
            fs::read_to_string(gen.join("Projects/Details/demo.md")).unwrap(),
            "# v2\n"
        );
    }

    #[test]
    fn sync_failure_during_cleanup_and_purge_propagates_errors() {
        let dir = tempdir().unwrap();
        let gen = dir.path().join("Generated");
        publish_manifest_file(
            &gen,
            Path::new("Projects/Details/a.md"),
            b"# a\n",
            "project:a",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();
        publish_manifest_file(
            &gen,
            Path::new("Projects/Details/b.md"),
            b"# b\n",
            "project:b",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();

        let mut session = GeneratedSession::open(&gen).unwrap();
        let remove_err = {
            let _guard = SyncInjectionGuard::fail_sync_dir_on(1);
            session
                .remove_owned_relative_file(Path::new("Projects/Details/a.md"), Some("project:"))
                .unwrap_err()
        };
        assert!(matches!(remove_err, GeneratedError::Io(_)));
        drop(session);

        let purge_err = {
            let _guard = SyncInjectionGuard::fail_sync_all_on(1);
            safe_purge_generated_root_locked(&gen).unwrap_err()
        };
        assert!(matches!(purge_err, GeneratedError::Io(_)));
    }

    #[cfg(unix)]
    #[test]
    fn exclusive_create_collision_preserves_existing_file() {
        let dir = tempdir().unwrap();
        let gen = dir.path().join("Generated");
        fs::create_dir_all(gen.join("Projects/Details")).unwrap();
        let canon = fs::canonicalize(&gen).unwrap();
        let (parent_dir, _) = open_confined_parent_dir(
            &gen,
            &canon,
            Path::new("Projects/Details/placeholder.md"),
            false,
        )
        .unwrap()
        .unwrap();

        let colliding_name = format!("{TEMP_FILE_PREFIX}collider-1");
        let colliding_path = gen.join("Projects/Details").join(&colliding_name);
        fs::write(&colliding_path, b"precious colliding bytes").unwrap();
        let meta_before = fs::metadata(&colliding_path).unwrap();

        let err = parent_dir
            .create_exclusive_at(&colliding_name, 0o600)
            .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read(&colliding_path).unwrap(),
            b"precious colliding bytes"
        );
        let meta_after = fs::metadata(&colliding_path).unwrap();
        assert_eq!(meta_before.ino(), meta_after.ino());
    }

    #[cfg(unix)]
    #[test]
    fn failed_temp_creation_cleanup_never_unlinks_colliding_file() {
        let dir = tempdir().unwrap();
        let gen = dir.path().join("Generated");
        publish_manifest_file(
            &gen,
            Path::new("Projects/Details/seed.md"),
            b"# seed\n",
            "project:seed",
            "developer",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();

        let colliding_name = format!("{TEMP_FILE_PREFIX}forced-collision-1");
        let colliding_path = gen.join("Projects/Details").join(&colliding_name);
        fs::write(&colliding_path, b"foreign existing file at temp path").unwrap();
        let meta_before = fs::metadata(&colliding_path).unwrap();

        let mut session = GeneratedSession::open(&gen).unwrap();
        session
            .stage_file(
                Path::new("Projects/Details/first.md"),
                b"# First\n",
                "project:first",
                "developer",
                "2026-09-20T12:01:00Z",
                false,
            )
            .unwrap();
        session
            .stage_file(
                Path::new("Projects/Details/second.md"),
                b"# Second\n",
                "project:second",
                "developer",
                "2026-09-20T12:01:00Z",
                false,
            )
            .unwrap();

        // First write uses a normal fresh temp name (succeeds create_exclusive_at); second write
        // attempts to create the pre-existing colliding_name and collides with AlreadyExists.
        let err = {
            let _guard = ForcedTempNameGuard::push_sequence(vec![
                None,
                Some(("collision-1".to_owned(), colliding_name.clone())),
            ]);
            session.commit().unwrap_err()
        };
        assert!(matches!(err, GeneratedError::Io(_)));

        // Item 1's created temp MUST be cleaned up, while item 2's colliding file MUST survive!
        assert_eq!(
            fs::read(&colliding_path).unwrap(),
            b"foreign existing file at temp path"
        );
        let meta_after = fs::metadata(&colliding_path).unwrap();
        assert_eq!(meta_before.ino(), meta_after.ino());
        assert_eq!(count_temp_files(&gen), 1);
        assert!(!gen.join("Projects/Details/first.md").exists());
        assert!(!gen.join("Projects/Details/second.md").exists());
    }
}
