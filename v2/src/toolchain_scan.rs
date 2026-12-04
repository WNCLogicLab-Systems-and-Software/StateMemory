use crate::collectors::toolchain::{
    collect_toolchain_context, ToolchainCollectorResult, ToolchainEvidence, TOOLCHAIN_STATE_TYPES,
};
use crate::storage::{current_revision, StorageError};
use crate::v2_observation::{remove_v2_observation, RemoveV2Observation};
use crate::v2_protocol::validate_v2_timestamp_text;
use crate::v2_snapshot::{publish_v2_snapshot, V2SnapshotError};
use crate::v2_storage::{initialize_v2_extension, put_v2_coverage, v2_current_revision};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainScanResult {
    pub evidence: usize,
    pub changes: usize,
    pub removals: usize,
    pub v1_revision_before: i64,
    pub v1_revision_after: i64,
    pub v2_revision: i64,
    pub snapshot_path: PathBuf,
}

#[derive(Debug)]
pub enum ToolchainScanError {
    Storage(StorageError),
    Snapshot(V2SnapshotError),
}

impl fmt::Display for ToolchainScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for ToolchainScanError {}

impl From<StorageError> for ToolchainScanError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<V2SnapshotError> for ToolchainScanError {
    fn from(value: V2SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

pub fn preview_toolchain_scan(
    database_path: &Path,
    mise_executable: Option<&Path>,
) -> Result<ToolchainCollectorResult, ToolchainScanError> {
    collect_toolchain_context(database_path, mise_executable).map_err(ToolchainScanError::from)
}

pub fn run_toolchain_scan(
    database_path: &Path,
    observed_at: &str,
    mise_executable: Option<&Path>,
) -> Result<ToolchainScanResult, ToolchainScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        ToolchainScanError::Storage(StorageError::Invalid("invalid toolchain scan observed_at"))
    })?;

    let result = collect_toolchain_context(database_path, mise_executable)?;
    persist_toolchain_result(database_path, observed_at, result, true)
}

pub fn run_toolchain_scan_deferred_snapshot(
    database_path: &Path,
    observed_at: &str,
    mise_executable: Option<&Path>,
) -> Result<ToolchainScanResult, ToolchainScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        ToolchainScanError::Storage(StorageError::Invalid("invalid toolchain scan observed_at"))
    })?;

    let result = collect_toolchain_context(database_path, mise_executable)?;
    persist_toolchain_result(database_path, observed_at, result, false)
}

fn persist_toolchain_result(
    database_path: &Path,
    observed_at: &str,
    mut result: ToolchainCollectorResult,
    publish_snapshot: bool,
) -> Result<ToolchainScanResult, ToolchainScanError> {
    initialize_v2_extension(database_path)?;
    let v1_revision_before = current_revision(database_path)?;
    let mut changes = 0_usize;
    let mut removals = 0_usize;

    let prior = crate::v2_storage::scoped_projection_records(
        database_path,
        &[crate::profile::Profile::Developer],
    )?
    .states;
    // Preserve established projection subjects only when an unambiguous existing
    // anchor (or a unique legacy same-value row) establishes the mapping.
    let incoming = result.evidence.clone();
    for item in &mut result.evidence {
        if !item.state["runtime_ref"].is_string() {
            continue;
        }
        let exact = prior
            .iter()
            .filter(|old| {
                old.state_type == item.state_type
                    && old.state["runtime_ref"] == item.state["runtime_ref"]
            })
            .collect::<Vec<_>>();
        if exact.len() == 1 {
            item.subject = exact[0].subject.clone();
            continue;
        }
        let legacy = prior
            .iter()
            .filter(|old| {
                old.state_type == item.state_type
                    && old.state["runtime_ref"].is_null()
                    && ["name", "manager", "project_id", "version"]
                        .iter()
                        .all(|f| old.state[*f] == item.state[*f])
            })
            .collect::<Vec<_>>();
        if legacy.len() == 1 && result_identity_count(&incoming, &item.state_type, &item.state) == 1
        {
            item.subject = legacy[0].subject.clone();
        }
    }
    let mut current_subjects = BTreeMap::<String, HashSet<String>>::new();
    for evidence in &result.evidence {
        current_subjects
            .entry(evidence.state_type.clone())
            .or_default()
            .insert(evidence.subject.clone());
        changes += if persist_evidence(database_path, observed_at, evidence)? {
            1
        } else {
            0
        };
    }

    for state_type in TOOLCHAIN_STATE_TYPES {
        if !result.authoritative_state_types.contains(*state_type) {
            continue;
        }

        let subjects = current_subjects.get(*state_type);
        for existing in prior.iter().filter(|r| r.state_type == *state_type) {
            if subjects.is_some_and(|subjects| subjects.contains(&existing.subject)) {
                continue;
            }
            remove_v2_observation(
                database_path,
                RemoveV2Observation {
                    state_type,
                    subject: &existing.subject,
                    previous_state: &existing.state,
                    observed_at,
                    category: "toolchain",
                    event_type: "toolchain_state_removed",
                    source: "statememory-v2-toolchain",
                },
            )?;
            removals += 1;
        }
    }

    put_v2_coverage(
        database_path,
        &result.collector_id,
        if result.complete {
            "healthy"
        } else {
            "degraded"
        },
        observed_at,
        result.status.as_deref(),
    )?;

    let snapshot_path = database_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("export/current-v2.json");
    if publish_snapshot {
        publish_v2_snapshot(database_path, &snapshot_path, observed_at)?;
    }

    Ok(ToolchainScanResult {
        evidence: result.evidence.len(),
        changes,
        removals,
        v1_revision_before,
        v1_revision_after: current_revision(database_path)?,
        v2_revision: v2_current_revision(database_path)?,
        snapshot_path,
    })
}

fn result_identity_count(
    items: &[ToolchainEvidence],
    state_type: &str,
    state: &serde_json::Value,
) -> usize {
    items
        .iter()
        .filter(|i| {
            i.state_type == state_type
                && ["name", "manager", "project_id", "version"]
                    .iter()
                    .all(|f| i.state[*f] == state[*f])
        })
        .count()
}
fn persist_evidence(db: &Path, stamp: &str, e: &ToolchainEvidence) -> Result<bool, StorageError> {
    use rusqlite::OptionalExtension;
    use serde_json::{json, Value};
    let mut c = crate::storage::open_database_read_write(db)?;
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let hidden:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM v2_states WHERE state_type=?1 AND subject=?2 AND NOT(attribution_profile='developer' AND attribution_status='resolved'))",rusqlite::params![e.state_type,e.subject],|r|r.get(0))?;
    let previous:Option<(String,Option<String>)>=tx.query_row("SELECT state_json,last_verified_at FROM v2_states WHERE state_type=?1 AND subject=?2 AND attribution_profile='developer' AND attribution_status='resolved'",rusqlite::params![e.state_type,e.subject],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let old: Option<Value> = previous
        .as_ref()
        .map(|(s, _)| serde_json::from_str(s))
        .transpose()?;
    let mut state = e.state.clone();
    let partial = state["runtime_relationship"]["status"] == "runtime_unavailable";
    if partial {
        if let Some(old) = old.as_ref() {
            let a = &old["runtime_relationship"];
            let b = &mut state["runtime_relationship"];
            if b["runtime_refs"] == a["runtime_refs"] && a["observed_version"].is_array() {
                b["observed_version"] = a["observed_version"].clone();
                b["retained"] = json!(true);
            }
        }
    }
    let mut ignored = Vec::new();
    if let Some(old) = old.as_ref() {
        if old["runtime_ref"].is_null() {
            ignored.push("runtime_ref");
        }
        let same = ["runtime_refs", "observed_version", "association"]
            .iter()
            .all(|f| old["runtime_relationship"][*f] == state["runtime_relationship"][*f]);
        if old["runtime_relationship"].is_null() || same {
            ignored.push("runtime_relationship");
        }
    }
    let changed = if hidden {
        crate::v2_storage::record_v2_event_conn(
            &tx,
            crate::v2_storage::NewV2Event {
                occurred_at: stamp,
                recorded_at: stamp,
                event_type: "toolchain_state_discovered",
                category: "toolchain",
                subject: &e.subject,
                source: "statememory-v2-toolchain",
                confidence: "direct",
                before_state: None,
                after_state: Some(&state),
                details: None,
            },
        )?;
        crate::v2_storage::put_v2_state_conn(&tx, &e.state_type, &e.subject, stamp, &state)?;
        true
    } else {
        crate::v2_observation::record_v2_observation_tx(
            &tx,
            &e.state_type,
            &e.subject,
            &state,
            stamp,
            "toolchain",
            "toolchain_state_discovered",
            "toolchain_state_changed",
            "statememory-v2-toolchain",
            &ignored,
        )?
        .changed
    };
    if partial {
        let verified = previous.as_ref().and_then(|(_, t)| t.as_deref());
        tx.execute(
            "UPDATE v2_states SET last_verified_at=?1 WHERE state_type=?2 AND subject=?3",
            rusqlite::params![verified, e.state_type, e.subject],
        )?;
    }
    tx.commit()?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::{CoverageRecord, CoverageStatus, DeliveryMode};
    use crate::storage::{initialize_database, put_collector_coverage, put_observed_state};
    use crate::v2_storage::{get_v2_state, list_v2_coverage};
    use serde_json::json;
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::tempdir;

    fn healthy_coverage(database: &Path, collector: &str) {
        put_collector_coverage(
            database,
            &CoverageRecord::new(
                collector,
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some("2026-09-22T00:00:00Z".to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    }

    fn seed_v1(database: &Path, project: &Path) {
        initialize_database(database).unwrap();
        put_observed_state(
            database,
            "project",
            "demo",
            "2026-09-22T00:00:00Z",
            &json!({"name":"demo","path":project.to_string_lossy(),"types":["node"]}),
        )
        .unwrap();
        put_observed_state(
            database,
            "runtime",
            "node-path",
            "2026-09-22T00:00:00Z",
            &json!({
                "name":"node",
                "version":"v20.19.5",
                "manager":"system",
                "source":"path",
                "active_on_path":true
            }),
        )
        .unwrap();
        for collector in [
            "projects",
            "path",
            "nvm",
            "uv",
            "rustup",
            "project-python-environments",
            "project-descriptors",
        ] {
            healthy_coverage(database, collector);
        }
    }

    fn fake_mise(path: &Path) {
        let mut file = fs::File::create(path).unwrap();
        file.write_all(
            br#"#!/bin/sh
case " $* " in
  *" --local "*)
    printf '%s\n' '{"node":[{"version":"22.14.0","requested_version":"22","install_path":"/private/project/node","source":{"MiseToml":"/private/project/mise.toml"},"installed":true,"active":true}]}'
    ;;
  *)
    printf '%s\n' '{"node":[{"version":"22.14.0","requested_version":"22","install_path":"/private/global/node","source":{"MiseToml":"/private/global/config.toml"},"installed":true,"active":true}]}'
    ;;
esac
"#,
        )
        .unwrap();
        let mut permissions = file.metadata().unwrap().permissions();
        permissions.set_mode(0o700);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn toolchain_scan_preserves_v1_and_publishes_bounded_v2_state() {
        let root = tempdir().unwrap();
        let project = root.path().join("Projects/demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("mise.toml"), "[tools]\nnode='22'\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_v1(&database, &project);
        let v1_before = current_revision(&database).unwrap();
        let mise = root.path().join("mise");
        fake_mise(&mise);

        let result = run_toolchain_scan(&database, "2026-09-22T00:10:00Z", Some(&mise)).unwrap();

        assert_eq!(result.v1_revision_before, v1_before);
        assert_eq!(result.v1_revision_after, v1_before);
        assert!(result.v2_revision > 0);
        assert!(result.snapshot_path.exists());

        let coverage = list_v2_coverage(&database).unwrap();
        assert!(coverage.iter().any(|record| {
            record.collector_id == "developer-toolchains" && record.coverage_status == "healthy"
        }));

        let snapshot =
            serde_json::from_slice::<serde_json::Value>(&fs::read(&result.snapshot_path).unwrap())
                .unwrap();
        assert_eq!(snapshot["profiles"], json!(["core", "developer"]));
        assert!(snapshot["states"]["developer-toolchain-mise"].is_array());
        assert!(snapshot["states"]["developer-toolchain-mise-project"].is_array());
        assert!(snapshot["states"]["developer-toolchain-path-active"].is_array());

        let serialized = snapshot.to_string();
        assert!(!serialized.contains("/private/"));
        assert!(!serialized.contains("install_path"));
    }

    #[test]
    fn degraded_collection_preserves_previous_toolchain_state() {
        let root = tempdir().unwrap();
        let project = root.path().join("Projects/demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("mise.toml"), "[tools]\nnode='22'\n").unwrap();

        let database = root.path().join("state/statememory.db");
        seed_v1(&database, &project);
        let mise = root.path().join("mise");
        fake_mise(&mise);
        run_toolchain_scan(&database, "2026-09-22T00:10:00Z", Some(&mise)).unwrap();

        let subject = crate::v2_storage::list_v2_states(&database, "developer-toolchain-mise")
            .unwrap()[0]
            .subject
            .clone();

        put_collector_coverage(
            &database,
            &CoverageRecord::new(
                "projects",
                DeliveryMode::Periodic,
                CoverageStatus::Degraded,
                Some("2026-09-22T00:11:00Z".to_owned()),
                Some("projects-root-partial".to_owned()),
            )
            .unwrap(),
        )
        .unwrap();
        fs::remove_file(&mise).unwrap();

        let result = run_toolchain_scan(&database, "2026-09-22T00:12:00Z", Some(&mise)).unwrap();

        assert_eq!(result.removals, 0);
        assert!(
            get_v2_state(&database, "developer-toolchain-mise", &subject)
                .unwrap()
                .is_some()
        );
    }
}
