use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
use crate::protocol::{
    canonical_json_bytes, validate_snapshot, ProtocolValidationError, MAX_SNAPSHOT_BYTES,
};
use crate::storage::{
    current_revision, list_collector_coverage, list_collector_coverage_with_attribution,
    list_observed_state_records, put_collector_coverage, visible_v1_revision, ObservedStateRecord,
    StorageError,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

#[derive(Debug)]
pub enum SnapshotError {
    Storage(StorageError),
    Protocol(ProtocolValidationError),
    Io(std::io::Error),
    Json(serde_json::Error),
    Security(&'static str),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Protocol(error) => write!(formatter, "{error}"),
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Security(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for SnapshotError {}

impl From<StorageError> for SnapshotError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<ProtocolValidationError> for SnapshotError {
    fn from(value: ProtocolValidationError) -> Self {
        Self::Protocol(value)
    }
}

impl From<std::io::Error> for SnapshotError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for SnapshotError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

#[derive(Debug, Clone)]
pub struct PeriodicCoverageInput {
    pub complete: bool,
    pub status: Option<String>,
}

pub fn build_current_snapshot(
    database_path: &Path,
    generated_at: &str,
) -> Result<Value, SnapshotError> {
    build_current_snapshot_with_profiles(database_path, generated_at, None)
}

pub fn build_current_snapshot_with_profiles(
    database_path: &Path,
    generated_at: &str,
    profiles: Option<&[crate::profile::Profile]>,
) -> Result<Value, SnapshotError> {
    let coverage_with_attr = list_collector_coverage_with_attribution(database_path)?;
    let coverage_records: Vec<CoverageRecord> = coverage_with_attr
        .into_iter()
        .filter(|(_, attribution)| {
            profiles
                .map(|profs| attribution.is_visible_in_ordinary_view(profs))
                .unwrap_or(true)
        })
        .map(|(mut record, _)| {
            record.reason_code = crate::command_failure_projection::project_coverage_reason(
                &record.collector_id,
                record.reason_code,
            );
            record
        })
        .collect();
    let coverage_by_id: HashMap<String, CoverageRecord> = coverage_records
        .iter()
        .cloned()
        .map(|record| (record.collector_id.clone(), record))
        .collect();

    let mut coverage = Map::new();
    for record in &coverage_records {
        let mut item = Map::new();
        item.insert(
            "delivery_mode".to_owned(),
            Value::String(record.delivery_mode.as_str().to_owned()),
        );
        item.insert(
            "coverage_status".to_owned(),
            Value::String(record.coverage_status.as_str().to_owned()),
        );
        item.insert(
            "last_success_at".to_owned(),
            record
                .last_success_at
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        if let Some(reason_code) = &record.reason_code {
            item.insert("reason_code".to_owned(), Value::String(reason_code.clone()));
        }
        coverage.insert(record.collector_id.clone(), Value::Object(item));
    }

    let mut states: BTreeMap<&'static str, Vec<Value>> = BTreeMap::from([
        ("system", Vec::new()),
        ("software", Vec::new()),
        ("runtimes", Vec::new()),
        ("projects", Vec::new()),
        ("git", Vec::new()),
        ("environments", Vec::new()),
    ]);

    let dev_enabled = profiles
        .map(|p| p.contains(&crate::profile::Profile::Developer))
        .unwrap_or(true);

    let mut project_relationships = Vec::new();
    for mut record in list_observed_state_records(database_path)? {
        record.state =
            crate::command_failure_projection::project_state(&record.state_type, record.state);
        if let Some(profs) = profiles {
            if !record.attribution.is_visible_in_ordinary_view(profs) {
                continue;
            }
        }
        if record.state_type == "project" && dev_enabled {
            if let Some(rel) =
                crate::collectors::git_relationships::project(&record.state["git"]["relationships"])
            {
                project_relationships.push(json!({"subject":record.subject,"observed_at":record.observed_at,"relationships":rel}));
            }
        }
        match record.state_type.as_str() {
            "project" if dev_enabled => append_project(&mut states, &record, &coverage_by_id),
            "runtime" if dev_enabled => append_runtime(&mut states, &record, &coverage_by_id),
            "project_environment" if dev_enabled => {
                append_environment(&mut states, &record, &coverage_by_id)
            }
            _ => {}
        }
    }

    for records in states.values_mut() {
        records.sort_by(|left, right| {
            let left_subject = left
                .get("subject")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let right_subject = right
                .get("subject")
                .and_then(Value::as_str)
                .unwrap_or_default();
            left_subject
                .cmp(right_subject)
                .then_with(|| left["state"].to_string().cmp(&right["state"].to_string()))
        });
    }

    let revision = match profiles {
        Some(profs) => visible_v1_revision(database_path, profs)?,
        None => current_revision(database_path)?,
    };
    let mut snapshot = json!({
        "protocol": "logiclab-statememory",
        "schema_version": 1,
        "snapshot_id": format!("snap-{revision}"),
        "revision": revision,
        "generated_at": generated_at,
        "coverage": coverage,
        "states": states,
    });

    if !project_relationships.is_empty() {
        snapshot["project_relationships"] = json!(project_relationships);
    }
    validate_snapshot(&snapshot)?;
    Ok(snapshot)
}

pub fn persist_periodic_scan_coverage(
    database_path: &Path,
    coverage: &BTreeMap<String, PeriodicCoverageInput>,
    observed_at: &str,
) -> Result<(), SnapshotError> {
    let existing: HashMap<String, CoverageRecord> = list_collector_coverage(database_path)?
        .into_iter()
        .map(|record| (record.collector_id.clone(), record))
        .collect();

    for (collector_id, raw) in coverage {
        let previous = existing.get(collector_id);
        let status_text = raw.status.as_deref();

        let coverage_status = if status_text == Some("disabled") {
            CoverageStatus::Unavailable
        } else if raw.complete {
            CoverageStatus::Healthy
        } else if status_text
            .map(|status| status.contains("unavailable") || status.contains("not-readable"))
            .unwrap_or(false)
        {
            CoverageStatus::Unavailable
        } else {
            CoverageStatus::Degraded
        };

        let last_success_at = if coverage_status == CoverageStatus::Healthy {
            Some(observed_at.to_owned())
        } else {
            previous.and_then(|record| record.last_success_at.clone())
        };

        let reason_code = if coverage_status == CoverageStatus::Healthy {
            None
        } else {
            Some(
                status_text
                    .unwrap_or("incomplete")
                    .chars()
                    .take(128)
                    .collect(),
            )
        };

        let record = CoverageRecord::new(
            collector_id.clone(),
            previous
                .map(|record| record.delivery_mode)
                .unwrap_or(DeliveryMode::Periodic),
            coverage_status,
            last_success_at,
            reason_code,
        )
        .map_err(|_| SnapshotError::Security("invalid periodic coverage record"))?;

        put_collector_coverage(database_path, &record)?;
    }

    Ok(())
}

pub fn publish_current_snapshot(
    database_path: &Path,
    export_path: &Path,
    generated_at: &str,
) -> Result<PathBuf, SnapshotError> {
    publish_current_snapshot_with_profiles(database_path, export_path, generated_at, None)
}

pub fn publish_current_snapshot_with_profiles(
    database_path: &Path,
    export_path: &Path,
    generated_at: &str,
    profiles: Option<&[crate::profile::Profile]>,
) -> Result<PathBuf, SnapshotError> {
    let candidate = build_current_snapshot_with_profiles(database_path, generated_at, profiles)?;
    let payload = canonical_json_bytes(&candidate);
    if payload.len() > MAX_SNAPSHOT_BYTES {
        return Err(SnapshotError::Protocol(ProtocolValidationError {
            code: "snapshot_too_large",
            field: None,
        }));
    }

    let parent = export_path.parent().ok_or(SnapshotError::Security(
        "StateMemory export path has no parent",
    ))?;

    if is_symlink(parent)? {
        return Err(SnapshotError::Security(
            "StateMemory export directory must not be a symlink",
        ));
    }
    fs::create_dir_all(parent)?;
    if is_symlink(parent)? {
        return Err(SnapshotError::Security(
            "StateMemory export directory must not be a symlink",
        ));
    }

    let metadata = fs::metadata(parent)?;
    let current_uid = unsafe { libc::geteuid() };
    if metadata.uid() != current_uid {
        return Err(SnapshotError::Security(
            "StateMemory export directory is not owned by the current user",
        ));
    }
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;

    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(&payload)?;
    temporary.flush()?;
    temporary.as_file().sync_all()?;

    let persisted = temporary
        .persist(export_path)
        .map_err(|error| SnapshotError::Io(error.error))?;
    persisted.sync_all()?;
    drop(persisted);
    fs::set_permissions(export_path, fs::Permissions::from_mode(0o600))?;
    Ok(export_path.to_path_buf())
}

fn append_project(
    states: &mut BTreeMap<&'static str, Vec<Value>>,
    record: &ObservedStateRecord,
    coverage_by_id: &HashMap<String, CoverageRecord>,
) {
    let Some(state) = record.state.as_object() else {
        return;
    };
    let delivery_mode = delivery_mode(coverage_by_id, "projects");

    let mut types = state
        .get("types")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    types.sort();

    let project_state = json!({
        "name": nonempty_string(state.get("name")).unwrap_or_else(|| record.subject.clone()),
        "path": state.get("path").and_then(Value::as_str).unwrap_or_default(),
        "types": types,
    });
    states
        .get_mut("projects")
        .expect("projects state bucket")
        .push(envelope(record, delivery_mode, project_state));

    if let Some(git) = state.get("git").and_then(Value::as_object) {
        let git_state = crate::command_failure_projection::git_wire_state(git);
        states
            .get_mut("git")
            .expect("git state bucket")
            .push(envelope(record, delivery_mode, git_state));
    }
}

fn append_runtime(
    states: &mut BTreeMap<&'static str, Vec<Value>>,
    record: &ObservedStateRecord,
    coverage_by_id: &HashMap<String, CoverageRecord>,
) {
    let Some(state) = record.state.as_object() else {
        return;
    };

    let mut collector_id = state
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("path")
        .to_owned();
    if collector_id == "project-venv" {
        collector_id = "project-python-environments".to_owned();
    }
    let delivery_mode = delivery_mode(coverage_by_id, &collector_id);

    let projected = json!({
        "name": nonempty_string(state.get("name")).unwrap_or_else(|| record.subject.clone()),
        "version": optional_string(state.get("version")),
        "executable_path": optional_string(state.get("executable_path")),
        "real_path": optional_string(state.get("real_path")),
        "manager": optional_string(state.get("manager")),
        "source": optional_string(state.get("source")),
        "scope": optional_string(state.get("scope")),
        "project": optional_string(state.get("project")),
        "active_on_path": state.get("active_on_path").and_then(Value::as_bool).unwrap_or(false),
    });

    states
        .get_mut("runtimes")
        .expect("runtime state bucket")
        .push(envelope(record, delivery_mode, projected));
}

fn append_environment(
    states: &mut BTreeMap<&'static str, Vec<Value>>,
    record: &ObservedStateRecord,
    coverage_by_id: &HashMap<String, CoverageRecord>,
) {
    let Some(state) = record.state.as_object() else {
        return;
    };
    let delivery_mode = delivery_mode(coverage_by_id, "project-descriptors");
    let project = nonempty_string(state.get("project")).unwrap_or_else(|| record.subject.clone());
    let project_path = state
        .get("project_path")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();

    let Some(descriptors) = state.get("descriptors").and_then(Value::as_array) else {
        return;
    };

    for descriptor in descriptors {
        let Some(descriptor) = descriptor.as_object() else {
            continue;
        };
        let Some(descriptor_path) = descriptor.get("path").and_then(Value::as_str) else {
            continue;
        };
        let Some(digest) = descriptor.get("sha256").and_then(Value::as_str) else {
            continue;
        };
        let Some(size) = descriptor.get("size").and_then(Value::as_u64) else {
            continue;
        };

        let mut requirements = Map::new();
        if let Some(raw_requirements) = descriptor.get("requirements").and_then(Value::as_object) {
            for key in ["node", "python", "rust", "godot"] {
                if let Some(value) = raw_requirements.get(key).and_then(Value::as_str) {
                    requirements.insert(key.to_owned(), Value::String(value.to_owned()));
                }
            }
        }

        let environment_record = ObservedStateRecord {
            state_type: record.state_type.clone(),
            subject: format!("{project}:{descriptor_path}"),
            observed_at: record.observed_at.clone(),
            state: record.state.clone(),
            attribution: record.attribution,
        };
        let projected = json!({
            "project": project,
            "project_path": project_path,
            "descriptor_path": descriptor_path,
            "size": size,
            "sha256": digest,
            "requirements": requirements,
        });
        states
            .get_mut("environments")
            .expect("environment state bucket")
            .push(envelope(&environment_record, delivery_mode, projected));
    }
}

fn envelope(record: &ObservedStateRecord, delivery_mode: DeliveryMode, state: Value) -> Value {
    json!({
        "subject": record.subject,
        "observed_at": record.observed_at,
        "source": "statememory",
        "confidence": "direct",
        "delivery_mode": delivery_mode.as_str(),
        "state": state,
    })
}

fn delivery_mode(
    coverage_by_id: &HashMap<String, CoverageRecord>,
    collector_id: &str,
) -> DeliveryMode {
    coverage_by_id
        .get(collector_id)
        .map(|record| record.delivery_mode)
        .unwrap_or(DeliveryMode::Periodic)
}

fn optional_string(value: Option<&Value>) -> Value {
    match value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    {
        Some(text) => Value::String(text.to_owned()),
        None => Value::Null,
    }
}

fn nonempty_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(ToOwned::to_owned)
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
    use crate::coverage::{CoverageStatus, DeliveryMode};
    use crate::storage::{initialize_database, put_observed_state, record_event, NewEvent};
    use tempfile::tempdir;

    fn seed_database(database: &Path) -> i64 {
        initialize_database(database).unwrap();
        put_collector_coverage(
            database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::LiveWatched,
                CoverageStatus::Healthy,
                Some("2026-08-19T19:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();
        put_collector_coverage(
            database,
            &CoverageRecord::new(
                "nvm",
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-08-19T18:55:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();

        put_observed_state(
            database,
            "runtime",
            "node@nvm:/home/tester/.nvm/versions/node/v22.24.0/bin/node",
            "2026-08-19T18:55:00Z",
            &json!({
                "name": "node",
                "version": "22.24.0",
                "executable_path": "/home/tester/.nvm/versions/node/v22.24.0/bin/node",
                "real_path": "/home/tester/.nvm/versions/node/v22.24.0/bin/node",
                "manager": "nvm",
                "source": "nvm",
                "scope": "user",
                "project": null,
                "active_on_path": true,
                "unrestricted_extra": "must-not-cross-wire"
            }),
        )
        .unwrap();

        let after = json!({"name": "WorkbenchOS"});
        record_event(
            database,
            NewEvent {
                occurred_at: "2026-08-19T19:00:00Z",
                recorded_at: "2026-08-19T19:00:00Z",
                event_type: "project_state_changed",
                category: "project",
                subject: "WorkbenchOS",
                source: "statememory-scan",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&after),
                details: None,
                event_key: None,
            },
        )
        .unwrap()
    }

    #[test]
    fn snapshot_projection_strips_unrestricted_runtime_fields() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        let revision = seed_database(&database);

        let snapshot = build_current_snapshot(&database, "2026-08-19T19:00:10Z").unwrap();

        assert_eq!(snapshot["revision"], revision);
        assert_eq!(snapshot["snapshot_id"], format!("snap-{revision}"));
        assert!(snapshot["states"]["runtimes"][0]["state"]
            .get("unrestricted_extra")
            .is_none());
        assert_eq!(
            snapshot["coverage"]["projects"]["delivery_mode"],
            "live_watched"
        );
    }

    #[test]
    fn publish_is_private_and_atomic_at_destination() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed_database(&database);
        let export = root.path().join("export/current-v1.json");

        publish_current_snapshot(&database, &export, "2026-08-19T19:00:10Z").unwrap();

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

        let payload: Value = serde_json::from_reader(fs::File::open(export).unwrap()).unwrap();
        validate_snapshot(&payload).unwrap();
    }
}

#[cfg(test)]
mod git_04a_projection_tests {
    use super::*;
    #[test]
    fn f05_snapshot_preserves_unknown_and_degraded_git() {
        let record = ObservedStateRecord {
            state_type: "project".into(),
            subject: "fixture".into(),
            observed_at: "2026-01-01T00:00:00Z".into(),
            attribution: crate::attribution::classify_v1_state("project"),
            state: json!({"name":"fixture","path":"/synthetic/fixture","types":[],"git":{"is_repo":null,"dirty":null,"probe_status":"failed"}}),
        };
        let mut states = BTreeMap::from([("projects", Vec::new()), ("git", Vec::new())]);
        append_project(&mut states, &record, &HashMap::new());
        let value = &states["git"][0]["state"];
        assert!(value["is_repo"].is_null());
        assert!(value["dirty"].is_null());
        assert_eq!(value["probe_status"], "failed");
    }
}
