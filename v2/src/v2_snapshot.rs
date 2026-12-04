use crate::storage::{current_revision, visible_v1_revision, StorageError};
use crate::v2_protocol::{validate_v2_snapshot, V2ProtocolError, MAX_V2_SNAPSHOT_BYTES};
use crate::v2_storage::{
    list_ordinary_v2_coverage, list_ordinary_v2_states, v2_current_revision, visible_v2_revision,
    V2StateRecord,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

#[derive(Debug)]
pub enum V2SnapshotError {
    Storage(StorageError),
    Io(std::io::Error),
    Json(serde_json::Error),
    Security(&'static str),
    Protocol(V2ProtocolError),
    TooLarge,
}

impl fmt::Display for V2SnapshotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Security(message) => formatter.write_str(message),
            Self::Protocol(error) => write!(formatter, "{error}"),
            Self::TooLarge => formatter.write_str("V2 snapshot exceeds bounded size"),
        }
    }
}

impl std::error::Error for V2SnapshotError {}

impl From<StorageError> for V2SnapshotError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<std::io::Error> for V2SnapshotError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for V2SnapshotError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

impl From<V2ProtocolError> for V2SnapshotError {
    fn from(value: V2ProtocolError) -> Self {
        Self::Protocol(value)
    }
}

pub fn build_v2_snapshot(
    database_path: &Path,
    generated_at: &str,
) -> Result<Value, V2SnapshotError> {
    build_v2_snapshot_with_profiles(database_path, generated_at, None)
}

pub fn build_v2_snapshot_with_profiles(
    database_path: &Path,
    generated_at: &str,
    active_profiles: Option<&[crate::profile::Profile]>,
) -> Result<Value, V2SnapshotError> {
    let scoped = active_profiles
        .map(|p| crate::v2_storage::scoped_projection_records(database_path, p))
        .transpose()?;
    let states = if let Some(r) = scoped.as_ref() {
        r.states.clone()
    } else {
        list_ordinary_v2_states(database_path)?
    };
    let coverage_records = if let Some(r) = scoped {
        r.coverage
    } else {
        list_ordinary_v2_coverage(database_path)?
    };
    let mut coverage = Map::new();
    for record in coverage_records {
        if let Some(profs) = active_profiles {
            if !record.attribution.is_visible_in_ordinary_view(profs)
                || !crate::profile::is_collector_authorized(profs, &record.collector_id)
            {
                continue;
            }
        }
        coverage.insert(
            record.collector_id,
            json!({
                "coverage_status": record.coverage_status,
                "observed_at": record.observed_at,
                "reason_code": record.reason_code,
            }),
        );
    }

    let mut grouped = BTreeMap::<String, Vec<Value>>::new();
    for record in states {
        if let Some(profs) = active_profiles {
            if !record.attribution.is_visible_in_ordinary_view(profs)
                || !crate::profile::is_state_authorized(profs, &record.state_type)
            {
                continue;
            }
        }
        grouped
            .entry(record.state_type.clone())
            .or_default()
            .push(state_record_to_json(record));
    }

    for records in grouped.values_mut() {
        records.sort_by_key(|record| {
            record
                .get("subject")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        });
    }

    let mut profiles = snapshot_profiles(&grouped, &coverage);
    if let Some(profs) = active_profiles {
        let allowed: Vec<String> = profs.iter().map(|p| p.as_str().to_string()).collect();
        profiles.retain(|p| allowed.iter().any(|a| a == p));
    }

    let (v1_revision, v2_revision) = if let Some(profs) = active_profiles {
        (
            visible_v1_revision(database_path, profs)?,
            visible_v2_revision(database_path, profs)?,
        )
    } else {
        (
            current_revision(database_path)?,
            v2_current_revision(database_path)?,
        )
    };
    let snapshot = json!({
        "protocol": "logiclab-statememory-v2",
        "schema_version": 1,
        "snapshot_id": format!("v2-snap-{v2_revision}"),
        "v1_compat_revision": v1_revision,
        "revision": v2_revision,
        "generated_at": generated_at,
        "profiles": profiles,
        "coverage": coverage,
        "states": grouped,
    });

    let bytes = serde_json::to_vec(&snapshot)?;
    if bytes.len() > MAX_V2_SNAPSHOT_BYTES {
        return Err(V2SnapshotError::TooLarge);
    }
    validate_v2_snapshot(&snapshot)?;
    Ok(snapshot)
}

pub fn publish_v2_snapshot(
    database_path: &Path,
    export_path: &Path,
    generated_at: &str,
) -> Result<PathBuf, V2SnapshotError> {
    publish_v2_snapshot_with_profiles(database_path, export_path, generated_at, None)
}

pub fn publish_v2_snapshot_with_profiles(
    database_path: &Path,
    export_path: &Path,
    generated_at: &str,
    active_profiles: Option<&[crate::profile::Profile]>,
) -> Result<PathBuf, V2SnapshotError> {
    let snapshot = build_v2_snapshot_with_profiles(database_path, generated_at, active_profiles)?;
    let payload = serde_json::to_vec(&snapshot)?;
    if payload.len() > MAX_V2_SNAPSHOT_BYTES {
        return Err(V2SnapshotError::TooLarge);
    }

    let parent = export_path
        .parent()
        .ok_or(V2SnapshotError::Security("V2 export path has no parent"))?;

    if is_symlink(parent)? {
        return Err(V2SnapshotError::Security(
            "V2 export directory must not be a symlink",
        ));
    }
    fs::create_dir_all(parent)?;
    if is_symlink(parent)? {
        return Err(V2SnapshotError::Security(
            "V2 export directory must not be a symlink",
        ));
    }

    let metadata = fs::metadata(parent)?;
    let current_uid = unsafe { libc::geteuid() };
    if metadata.uid() != current_uid {
        return Err(V2SnapshotError::Security(
            "V2 export directory is not owned by the current user",
        ));
    }
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;

    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(&payload)?;
    temporary.flush()?;
    temporary.as_file().sync_all()?;

    let persisted = temporary
        .persist(export_path)
        .map_err(|error| V2SnapshotError::Io(error.error))?;
    persisted.sync_all()?;
    drop(persisted);
    fs::set_permissions(export_path, fs::Permissions::from_mode(0o600))?;
    Ok(export_path.to_path_buf())
}

fn snapshot_profiles(
    grouped: &BTreeMap<String, Vec<Value>>,
    coverage: &Map<String, Value>,
) -> Vec<&'static str> {
    let mut profiles = BTreeSet::new();
    profiles.insert("core");

    let has_domain = |prefix: &str| {
        grouped.keys().any(|key| key.starts_with(prefix))
            || coverage.keys().any(|key| key.starts_with(prefix))
    };

    if has_domain("developer-") {
        profiles.insert("developer");
    }
    if has_domain("gaming-") {
        profiles.insert("gaming");
    }
    if has_domain("context-") || has_domain("personal-desktop-") {
        profiles.insert("personal-desktop");
    }
    if has_domain("work-") {
        profiles.insert("work");
    }
    if has_domain("ai-") {
        profiles.insert("ai");
    }

    profiles.into_iter().collect()
}

fn state_record_to_json(record: V2StateRecord) -> Value {
    json!({
        "subject": record.subject,
        "observed_at": record.observed_at,
        "state": record.state,
    })
}

fn is_symlink(path: &Path) -> Result<bool, std::io::Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.file_type().is_symlink()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{initialize_database, put_observed_state};
    use crate::v2_storage::{initialize_v2_extension, put_v2_coverage, put_v2_state};
    use tempfile::tempdir;

    #[test]
    fn v2_snapshot_is_separate_from_v1_compatibility_surface() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_observed_state(
            &database,
            "runtime",
            "rust",
            "2026-09-20T20:00:00Z",
            &json!({"name": "rust", "active_on_path": true}),
        )
        .unwrap();
        put_v2_state(
            &database,
            "core-os",
            "system:os",
            "2026-09-20T20:00:00Z",
            &json!({"kernel_release": "7.0.0-31-generic"}),
        )
        .unwrap();
        put_v2_coverage(
            &database,
            "core-os",
            "healthy",
            "2026-09-20T20:00:00Z",
            None,
        )
        .unwrap();

        let snapshot = build_v2_snapshot(&database, "2026-09-20T20:00:01Z").unwrap();
        assert_eq!(snapshot["protocol"], "logiclab-statememory-v2");
        assert_eq!(snapshot["states"]["core-os"][0]["subject"], "system:os");
        assert!(snapshot["states"].get("runtime").is_none());
    }

    #[test]
    fn developer_state_adds_developer_profile_without_removing_core() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();
        put_v2_state(
            &database,
            "developer-descriptors",
            "developer-project:demo",
            "2026-09-20T20:00:00Z",
            &json!({
                "project_id": "demo",
                "descriptors": []
            }),
        )
        .unwrap();

        let snapshot = build_v2_snapshot(&database, "2026-09-20T20:00:01Z").unwrap();
        assert_eq!(snapshot["profiles"], json!(["core", "developer"]));
    }

    #[test]
    fn healthy_empty_developer_coverage_still_advertises_developer_profile() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_v2_coverage(
            &database,
            "developer-descriptors",
            "healthy",
            "2026-09-20T20:00:00Z",
            None,
        )
        .unwrap();

        let snapshot = build_v2_snapshot(&database, "2026-09-20T20:00:01Z").unwrap();

        assert_eq!(snapshot["profiles"], json!(["core", "developer"]));
        assert!(snapshot["states"]
            .as_object()
            .unwrap()
            .get("developer-descriptors")
            .is_none());
        assert_eq!(
            snapshot["coverage"]["developer-descriptors"]["coverage_status"],
            "healthy"
        );
    }

    #[test]
    fn ai_coverage_advertises_ai_profile_without_model_state() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_v2_coverage(
            &database,
            "ai-ollama-installed",
            "unavailable",
            "2026-09-23T00:00:00Z",
            Some("ollama-http-unavailable"),
        )
        .unwrap();

        let snapshot = build_v2_snapshot(&database, "2026-09-23T00:00:01Z").unwrap();

        assert_eq!(snapshot["profiles"], json!(["ai", "core"]));
        assert!(snapshot["states"]
            .as_object()
            .unwrap()
            .get("ai-ollama-model")
            .is_none());
    }

    #[test]
    fn v2_snapshot_rejects_forbidden_state_before_publication() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();
        let unsafe_state = json!({
            "product_name": "Example",
            "serial_number": "must-never-publish"
        });
        let unsafe_json = serde_json::to_string(&unsafe_state).unwrap();
        let connection = rusqlite::Connection::open(&database).unwrap();
        connection
            .execute(
                "INSERT INTO v2_states (
                    state_type, subject, observed_at, state_json, state_hash
                ) VALUES (?, ?, ?, ?, ?)",
                rusqlite::params![
                    "core-hardware",
                    "system:hardware",
                    "2026-09-20T20:00:00Z",
                    unsafe_json,
                    "corrupt-fixture"
                ],
            )
            .unwrap();

        let error = build_v2_snapshot(&database, "2026-09-20T20:00:01Z").unwrap_err();
        assert!(matches!(error, V2SnapshotError::Protocol(_)));
        assert!(!database
            .parent()
            .unwrap()
            .join("export/current-v2.json")
            .exists());
    }

    #[test]
    fn v2_snapshot_publishes_private_atomic_file() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();
        put_v2_state(
            &database,
            "core-os",
            "system:os",
            "2026-09-20T20:00:00Z",
            &json!({"kernel_release": "7.0.0-31-generic"}),
        )
        .unwrap();

        let export = database.parent().unwrap().join("export/current-v2.json");
        publish_v2_snapshot(&database, &export, "2026-09-20T20:00:01Z").unwrap();

        assert!(export.exists());
        assert_eq!(
            fs::metadata(export.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&export).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
