use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MANIFEST_FILENAME: &str = ".statememory-manifest.json";
pub const CURRENT_MANIFEST_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestFileEntry {
    pub sha256: String,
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

pub fn utc_now() -> String {
    let now: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
    now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl Default for GeneratedManifest {
    fn default() -> Self {
        Self {
            manifest_version: CURRENT_MANIFEST_VERSION,
            generator: "statememory-v2".to_string(),
            updated_at: utc_now(),
            files: BTreeMap::new(),
        }
    }
}

pub fn normalize_rel_path(path: &Path) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        if let std::path::Component::Normal(p) = comp {
            parts.push(p.to_string_lossy().to_string());
        }
    }
    parts.join("/")
}

pub fn compute_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

pub fn compute_file_sha256(path: &Path) -> std::io::Result<String> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    let mut file = fs::File::open(path)?;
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

impl GeneratedManifest {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn manifest_path(generated_root: &Path) -> PathBuf {
        generated_root.join(MANIFEST_FILENAME)
    }

    pub fn load(generated_root: &Path) -> Self {
        let path = Self::manifest_path(generated_root);
        if !path.is_file() {
            return Self::new();
        }
        let Ok(bytes) = fs::read(&path) else {
            return Self::new();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|_| Self::new())
    }

    pub fn save(&self, generated_root: &Path) -> std::io::Result<()> {
        fs::create_dir_all(generated_root)?;
        let manifest_path = Self::manifest_path(generated_root);
        let pid = std::process::id();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let temp_path = generated_root.join(format!("{MANIFEST_FILENAME}.tmp-{pid}-{nonce}"));

        let serialized = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        fs::write(&temp_path, &serialized)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&temp_path, fs::Permissions::from_mode(0o600));
        }

        if let Ok(file) = fs::OpenOptions::new().read(true).open(&temp_path) {
            let _ = file.sync_all();
        }

        fs::rename(&temp_path, &manifest_path)?;

        if let Ok(file) = fs::OpenOptions::new().read(true).open(&manifest_path) {
            let _ = file.sync_all();
        }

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
                generated_at: timestamp.to_string(),
                resource_identity: resource_identity.to_string(),
                profile: profile.to_string(),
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
        let key = normalize_rel_path(rel_path);
        let Some(entry) = self.files.get(&key) else {
            return false;
        };
        let full_path = generated_root.join(rel_path);
        let Ok(disk_sha) = compute_file_sha256(&full_path) else {
            return false;
        };
        disk_sha == entry.sha256
    }

    pub fn can_overwrite_or_write(&self, generated_root: &Path, rel_path: &Path) -> bool {
        let full_path = generated_root.join(rel_path);
        if !full_path.exists() {
            return true;
        }
        self.is_file_owned_and_unmodified(generated_root, rel_path)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    Written,
    PreservedUserModification,
    PreservedUnmanifested,
}

pub fn publish_manifest_file(
    generated_root: &Path,
    rel_path: &Path,
    content: &[u8],
    resource_identity: &str,
    profile: &str,
    timestamp: &str,
    manifest: &mut GeneratedManifest,
) -> std::io::Result<WriteOutcome> {
    let rel_path = if rel_path.is_absolute() {
        rel_path.strip_prefix(generated_root).unwrap_or(rel_path)
    } else {
        rel_path
    };
    let full_path = generated_root.join(rel_path);
    if full_path.exists() {
        let key = normalize_rel_path(rel_path);
        if let Some(entry) = manifest.files.get(&key) {
            let disk_sha = compute_file_sha256(&full_path)?;
            if disk_sha != entry.sha256 {
                eprintln!(
                    "StateMemory safety: Preserving human-modified file in generated directory: {}",
                    full_path.display()
                );
                return Ok(WriteOutcome::PreservedUserModification);
            }
        } else {
            let key_str = normalize_rel_path(rel_path);
            let has_foreign_frontmatter = if full_path.extension().and_then(|e| e.to_str())
                == Some("md")
            {
                if let Ok(existing) = fs::read_to_string(&full_path) {
                    existing.starts_with("---\n")
                        && crate::obsidian_semantics::without_owned_frontmatter(&existing).is_none()
                } else {
                    false
                }
            } else {
                false
            };

            let is_sm_target = key_str == "Dashboard.md"
                || key_str == "Start Here.md"
                || key_str == "Computer Map.canvas"
                || key_str.starts_with("Views/")
                || key_str.starts_with("Projects/")
                || key_str.starts_with("Systems/")
                || key_str.starts_with("Daily/")
                || key_str.starts_with("Provenance/");

            let is_sm_owned = if full_path.extension().and_then(|e| e.to_str()) == Some("md") {
                crate::generated_cleanup::is_statememory_owned_markdown(&full_path)
            } else {
                false
            };

            if has_foreign_frontmatter || (!is_sm_owned && !is_sm_target) {
                eprintln!(
                    "StateMemory safety: Refusing to overwrite unmanifested file: {}",
                    full_path.display()
                );
                return Ok(WriteOutcome::PreservedUnmanifested);
            }
        }
    }

    if let Some(parent) = full_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let pid = std::process::id();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_path = full_path.with_extension(format!("tmp-{pid}-{nonce}"));
    fs::write(&temp_path, content)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temp_path, fs::Permissions::from_mode(0o600));
    }

    if let Ok(file) = fs::OpenOptions::new().read(true).open(&temp_path) {
        let _ = file.sync_all();
    }

    fs::rename(&temp_path, &full_path)?;

    if let Ok(file) = fs::OpenOptions::new().read(true).open(&full_path) {
        let _ = file.sync_all();
    }

    manifest.record_file(rel_path, content, resource_identity, profile, timestamp);
    Ok(WriteOutcome::Written)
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

        let loaded = GeneratedManifest::load(root);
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
    }
}
