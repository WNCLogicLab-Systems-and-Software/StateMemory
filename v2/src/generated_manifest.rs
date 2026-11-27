use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestFileEntry {
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_sha256: Option<String>,
    pub generated_at: String,
    pub resource_identity: String,
    pub profile: String,
    pub schema_version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeneratedManifest {
    pub manifest_version: u32,
    pub generator: String,
    pub updated_at: String,
    pub files: BTreeMap<String, ManifestFileEntry>,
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnershipConflict {
    pub relative_path: String,
    pub full_path: PathBuf,
    pub kind: ConflictKind,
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

fn sync_dir(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

fn write_atomic_temp_and_sync(
    parent: &Path,
    leaf_hint: &str,
    content: &[u8],
) -> Result<PathBuf, GeneratedError> {
    let pid = std::process::id();
    let nonce = std::time::SystemTime::now()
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
    let temp_name = format!("{TEMP_FILE_PREFIX}{sanitized_hint}-{pid}-{nonce}-{seq}");
    let temp_path = parent.join(temp_name);

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        opts.mode(0o600);
        opts.custom_flags(libc::O_NOFOLLOW);
    }

    let mut file = opts.open(&temp_path)?;
    if let Err(err) = file.write_all(content).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&temp_path);
        return Err(GeneratedError::Io(err));
    }
    Ok(temp_path)
}

fn sweep_orphaned_temp_files(dir: &Path) -> Result<(), GeneratedError> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(GeneratedError::Io(err)),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            sweep_orphaned_temp_files(&path)?;
        } else if meta.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with(TEMP_FILE_PREFIX) {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
    Ok(())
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
            if key.is_empty()
                || key.starts_with('/')
                || key.contains('\\')
                || key.contains('\0')
                || key
                    .split('/')
                    .any(|seg| seg.is_empty() || seg == "." || seg == "..")
                || key
                    .rsplit('/')
                    .next()
                    .is_some_and(is_reserved_generated_leaf)
            {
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

        Ok(())
    }

    pub fn save(&self, generated_root: &Path) -> Result<(), GeneratedError> {
        let Some((abs_root, _)) = validate_generated_root(generated_root, true)? else {
            return Err(GeneratedError::UnsafePath {
                path: generated_root.to_path_buf(),
                reason: "failed to prepare generated root".to_owned(),
            });
        };
        self.save_validated(&abs_root)
    }

    fn save_validated(&self, abs_root: &Path) -> Result<(), GeneratedError> {
        let manifest_path = Self::manifest_path(abs_root);
        if let Ok(meta) = fs::symlink_metadata(&manifest_path) {
            if meta.file_type().is_symlink() {
                return Err(GeneratedError::SymlinkEscape {
                    path: manifest_path,
                });
            }
            if !meta.is_file() {
                return Err(GeneratedError::CorruptManifest {
                    path: manifest_path,
                    reason: "manifest path is not a regular file".to_owned(),
                });
            }
        }

        let serialized = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        let temp_path = write_atomic_temp_and_sync(abs_root, "manifest.json", &serialized)?;
        if let Err(err) = fs::rename(&temp_path, &manifest_path) {
            let _ = fs::remove_file(&temp_path);
            return Err(GeneratedError::Io(err));
        }
        sync_dir(abs_root);
        Ok(())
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
    key: String,
    temp_path: PathBuf,
    full_path: PathBuf,
    new_sha256: String,
    previous_sha256: Option<String>,
    resource_identity: String,
    profile: String,
    generated_at: String,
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
        sweep_orphaned_temp_files(&abs_root)?;
        let (mut manifest, manifest_existed) = GeneratedManifest::load_from_root(&abs_root)?;
        let manifest_dirty =
            reconcile_interrupted_entries(&abs_root, &canonical_root, &mut manifest)?;

        Ok(Self {
            raw_root: generated_root.to_path_buf(),
            abs_root,
            canonical_root,
            manifest,
            manifest_existed,
            manifest_dirty,
            staged_writes: Vec::new(),
            conflicts: Vec::new(),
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
            self.record_conflict(&key, &full_path, ConflictKind::UnmanifestedExistingFile);
            return Ok(None);
        };

        let disk_sha = compute_file_sha256(&full_path)?;
        if disk_sha != entry.sha256 {
            self.record_conflict(&key, &full_path, ConflictKind::HumanModifiedGeneratedFile);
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

        // If already staged in this same session, verify and replace staged temp file.
        if let Some(existing_idx) = self.staged_writes.iter().position(|w| w.key == key) {
            if self.staged_writes[existing_idx].new_sha256 == new_sha {
                return Ok(WriteOutcome::Written);
            }
            let parent = self.staged_writes[existing_idx]
                .full_path
                .parent()
                .expect("staged write has parent")
                .to_path_buf();
            let leaf = clean_rel
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("generated");
            let temp_path = write_atomic_temp_and_sync(&parent, leaf, content)?;
            let old = &mut self.staged_writes[existing_idx];
            let _ = fs::remove_file(&old.temp_path);
            old.temp_path = temp_path;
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
                    self.record_conflict(&key, &full_path, ConflictKind::UnmanifestedExistingFile);
                    return Ok(WriteOutcome::PreservedUnmanifested);
                };

                let disk_bytes = read_regular_bytes_nofollow(&full_path)?;
                let disk_sha = compute_sha256(&disk_bytes);
                if disk_sha != entry.sha256 {
                    self.record_conflict(
                        &key,
                        &full_path,
                        ConflictKind::HumanModifiedGeneratedFile,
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

        let parent = full_path
            .parent()
            .ok_or_else(|| GeneratedError::UnsafePath {
                path: full_path.clone(),
                reason: "target has no parent directory".to_owned(),
            })?;
        let leaf = clean_rel
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("generated");
        let temp_path = write_atomic_temp_and_sync(parent, leaf, content)?;

        self.staged_writes.push(StagedWrite {
            key,
            temp_path,
            full_path,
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
        if self.try_remove_owned_file(&key, &full_path, required_identity_prefix)? {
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
            if self.try_remove_owned_file(&key, &path, required_identity_prefix)? {
                removed.push(self.raw_root.join(key));
            }
        }
        let _ = fs::remove_dir(&dir_path);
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
        let Some(entry) = self.manifest.files.get(key) else {
            self.record_conflict(key, full_path, ConflictKind::UnmanifestedExistingFile);
            return Ok(false);
        };
        if let Some(prefix) = required_identity_prefix {
            if !entry.resource_identity.starts_with(prefix) {
                return Ok(false);
            }
        }
        let disk_sha = compute_file_sha256(full_path)?;
        if disk_sha != entry.sha256 {
            self.record_conflict(key, full_path, ConflictKind::HumanModifiedGeneratedFile);
            return Ok(false);
        }
        fs::remove_file(full_path)?;
        if let Some(parent) = full_path.parent() {
            sync_dir(parent);
        }
        self.manifest.files.remove(key);
        self.manifest.updated_at = utc_now();
        self.manifest_dirty = true;
        Ok(true)
    }

    fn record_conflict(&mut self, key: &str, full_path: &Path, kind: ConflictKind) {
        if self
            .conflicts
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
        }
        self.conflicts.push(OwnershipConflict {
            relative_path: key.to_owned(),
            full_path: full_path.to_path_buf(),
            kind,
        });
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

        // Write-ahead intent journal: record pending_sha256 before renaming temp files.
        let staged = std::mem::take(&mut self.staged_writes);
        for write in &staged {
            let sha_before = write
                .previous_sha256
                .clone()
                .unwrap_or_else(|| write.new_sha256.clone());
            self.manifest.files.insert(
                write.key.clone(),
                ManifestFileEntry {
                    sha256: sha_before,
                    pending_sha256: Some(write.new_sha256.clone()),
                    generated_at: write.generated_at.clone(),
                    resource_identity: write.resource_identity.clone(),
                    profile: write.profile.clone(),
                    schema_version: 1,
                },
            );
        }
        self.manifest.updated_at = utc_now();
        if let Err(err) = self.manifest.save_validated(&self.abs_root) {
            for write in &staged {
                let _ = fs::remove_file(&write.temp_path);
            }
            return Err(err);
        }
        self.manifest_existed = true;

        // Atomically rename staged files into place and clear pending_sha256.
        let mut rename_err: Option<GeneratedError> = None;
        for (idx, write) in staged.iter().enumerate() {
            if let Ok(meta) = fs::symlink_metadata(&write.full_path) {
                if meta.file_type().is_symlink() {
                    rename_err = Some(GeneratedError::SymlinkEscape {
                        path: write.full_path.clone(),
                    });
                    for rem in &staged[idx..] {
                        let _ = fs::remove_file(&rem.temp_path);
                    }
                    break;
                }
            }
            if let Err(err) = fs::rename(&write.temp_path, &write.full_path) {
                rename_err = Some(GeneratedError::Io(err));
                for rem in &staged[idx..] {
                    let _ = fs::remove_file(&rem.temp_path);
                }
                break;
            }
            if let Some(parent) = write.full_path.parent() {
                sync_dir(parent);
            }
            if let Some(entry) = self.manifest.files.get_mut(&write.key) {
                entry.sha256 = write.new_sha256.clone();
                entry.pending_sha256 = None;
            }
        }

        if let Some(err) = rename_err {
            let _ = self.manifest.save_validated(&self.abs_root);
            return Err(err);
        }

        self.manifest.updated_at = utc_now();
        self.manifest.save_validated(&self.abs_root)?;
        self.manifest_dirty = false;
        Ok(())
    }

    pub fn commit(mut self) -> Result<Vec<OwnershipConflict>, GeneratedError> {
        self.flush()?;
        Ok(std::mem::take(&mut self.conflicts))
    }
}

impl Drop for GeneratedSession {
    fn drop(&mut self) {
        for write in self.staged_writes.drain(..) {
            let _ = fs::remove_file(&write.temp_path);
        }
    }
}

fn reconcile_interrupted_entries(
    abs_root: &Path,
    canonical_root: &Path,
    manifest: &mut GeneratedManifest,
) -> Result<bool, GeneratedError> {
    let mut dirty = false;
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
        let full_path = ensure_confined_parent_dirs(abs_root, canonical_root, rel_path, false)?;
        let disk_sha = match full_path {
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
        };

        match disk_sha {
            Some(ref sha) if sha == pending => {
                // Rename landed before final manifest commit; promote pending_sha256.
                if let Some(m) = manifest.files.get_mut(&key) {
                    m.sha256 = pending.clone();
                    m.pending_sha256 = None;
                }
                dirty = true;
            }
            Some(ref sha) if sha == &entry.sha256 => {
                // Pre-rename state intact on disk; clear pending intent.
                if let Some(m) = manifest.files.get_mut(&key) {
                    m.pending_sha256 = None;
                }
                dirty = true;
            }
            Some(_) => {
                // Disk content matches neither old nor pending -> preserve user edit.
                if let Some(m) = manifest.files.get_mut(&key) {
                    m.pending_sha256 = None;
                }
                dirty = true;
            }
            None => {
                // Target was never created on disk -> drop unlanded entry.
                manifest.files.remove(&key);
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
    let mut session = GeneratedSession::open(generated_root)?;
    let outcome = session.stage_file(
        rel_path,
        content,
        resource_identity,
        profile,
        timestamp,
        false,
    )?;
    session.commit()?;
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
    let full_path = ensure_confined_parent_dirs(&abs_root, &canonical_root, &clean_rel, true)?
        .expect("create_if_missing=true always yields Some(full_path)");

    match fs::symlink_metadata(&full_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(GeneratedError::SymlinkEscape { path: full_path });
            }
            return Ok(false);
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(GeneratedError::Io(err)),
    }

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        opts.mode(0o600);
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    match opts.open(&full_path) {
        Ok(mut file) => {
            file.write_all(content)?;
            file.sync_all()?;
            if let Some(parent) = full_path.parent() {
                sync_dir(parent);
            }
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(GeneratedError::Io(err)),
    }
}

pub(crate) fn safe_purge_generated_root_locked(
    root: &Path,
) -> Result<Vec<PathBuf>, GeneratedError> {
    let Some((abs_root, _canonical_root)) = validate_generated_root(root, false)? else {
        return Ok(Vec::new());
    };

    let mut purged = Vec::new();
    let lock = ManifestLockGuard::acquire(&abs_root)?;
    sweep_orphaned_temp_files(&abs_root)?;
    let (mut manifest, manifest_existed) = GeneratedManifest::load_from_root(&abs_root)?;

    let mut preserved_entries = false;
    purge_recursive(
        &abs_root,
        &abs_root,
        root,
        &mut manifest,
        &mut purged,
        &mut preserved_entries,
    )?;

    if !preserved_entries {
        let manifest_path = GeneratedManifest::manifest_path(&abs_root);
        if manifest_existed || manifest_path.exists() {
            if let Ok(meta) = fs::symlink_metadata(&manifest_path) {
                if !meta.file_type().is_symlink() && meta.is_file() {
                    fs::remove_file(&manifest_path)?;
                    purged.push(root.join(MANIFEST_FILENAME));
                }
            }
        }
        let lock_path = abs_root.join(MANIFEST_LOCK_FILENAME);
        let _ = fs::remove_file(&lock_path);
        drop(lock);
        if fs::remove_dir(&abs_root).is_ok() {
            // Root directory removed cleanly.
        }
    } else if manifest_existed {
        manifest.save_validated(&abs_root)?;
        drop(lock);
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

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
}
