#[cfg(test)]
use crate::collectors::local_ai::collect_ollama_from;
use crate::collectors::local_ai::{
    collect_ollama, LocalAiCollectorResult, LocalAiEvidence, OLLAMA_INSTALLED_STATE_TYPE,
    OLLAMA_RUNNING_STATE_TYPE,
};
use crate::storage::{current_revision, initialize_database, StorageError};
use crate::v2_observation::{record_v2_observation, remove_v2_observation, RemoveV2Observation};
use crate::v2_protocol::validate_v2_timestamp_text;
use crate::v2_snapshot::{publish_v2_snapshot, V2SnapshotError};
use crate::v2_storage::{
    initialize_v2_extension, list_v2_states, put_v2_coverage, v2_current_revision,
};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAiScanResult {
    pub evidence: usize,
    pub changes: usize,
    pub removals: usize,
    pub installed_coverage_status: String,
    pub installed_reason_code: Option<String>,
    pub running_coverage_status: String,
    pub running_reason_code: Option<String>,
    pub v1_revision_before: i64,
    pub v1_revision_after: i64,
    pub v2_revision: i64,
    pub snapshot_path: PathBuf,
}

#[derive(Debug)]
pub enum LocalAiScanError {
    Storage(StorageError),
    Snapshot(V2SnapshotError),
}

impl fmt::Display for LocalAiScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Snapshot(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for LocalAiScanError {}

impl From<StorageError> for LocalAiScanError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<V2SnapshotError> for LocalAiScanError {
    fn from(value: V2SnapshotError) -> Self {
        Self::Snapshot(value)
    }
}

pub fn preview_local_ai_scan(curl_executable: Option<&Path>) -> LocalAiCollectorResult {
    collect_ollama(curl_executable)
}

pub fn run_local_ai_scan(
    database_path: &Path,
    observed_at: &str,
    curl_executable: Option<&Path>,
) -> Result<LocalAiScanResult, LocalAiScanError> {
    validate_timestamp(observed_at)?;
    let result = collect_ollama(curl_executable);
    persist_local_ai_result(database_path, observed_at, result, true)
}

pub fn run_local_ai_scan_deferred_snapshot(
    database_path: &Path,
    observed_at: &str,
    curl_executable: Option<&Path>,
) -> Result<LocalAiScanResult, LocalAiScanError> {
    validate_timestamp(observed_at)?;
    let result = collect_ollama(curl_executable);
    persist_local_ai_result(database_path, observed_at, result, false)
}

#[cfg(test)]
fn run_local_ai_scan_from(
    database_path: &Path,
    observed_at: &str,
    curl_executable: Option<&Path>,
    base_url: &str,
) -> Result<LocalAiScanResult, LocalAiScanError> {
    validate_timestamp(observed_at)?;
    let result = collect_ollama_from(curl_executable, base_url);
    persist_local_ai_result(database_path, observed_at, result, true)
}

fn validate_timestamp(observed_at: &str) -> Result<(), LocalAiScanError> {
    validate_v2_timestamp_text(observed_at).map_err(|_| {
        LocalAiScanError::Storage(StorageError::Invalid("invalid Local AI scan observed_at"))
    })
}

fn persist_local_ai_result(
    database_path: &Path,
    observed_at: &str,
    result: LocalAiCollectorResult,
    publish_snapshot: bool,
) -> Result<LocalAiScanResult, LocalAiScanError> {
    initialize_database(database_path)?;
    initialize_v2_extension(database_path)?;
    let v1_revision_before = current_revision(database_path)?;
    let mut changes = 0_usize;
    let mut removals = 0_usize;

    let mut current_subjects = BTreeMap::<String, HashSet<String>>::new();
    for evidence in &result.evidence {
        current_subjects
            .entry(evidence.state_type.clone())
            .or_default()
            .insert(evidence.subject.clone());
        if persist_evidence(database_path, observed_at, evidence)? {
            changes += 1;
        }
    }

    for (state_type, authoritative) in [
        (OLLAMA_INSTALLED_STATE_TYPE, result.installed.authoritative),
        (OLLAMA_RUNNING_STATE_TYPE, result.running.authoritative),
    ] {
        if !authoritative {
            continue;
        }

        let subjects = current_subjects.get(state_type);
        for existing in list_v2_states(database_path, state_type)? {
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
                    category: "local-ai",
                    event_type: "local_ai_state_removed",
                    source: "statememory-v2-local-ai",
                },
            )?;
            removals += 1;
        }
    }

    for coverage in [&result.installed, &result.running] {
        put_v2_coverage(
            database_path,
            &coverage.collector_id,
            &coverage.coverage_status,
            observed_at,
            coverage.reason_code.as_deref(),
        )?;
    }

    let snapshot_path = database_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("export/current-v2.json");
    if publish_snapshot {
        publish_v2_snapshot(database_path, &snapshot_path, observed_at)?;
    }

    Ok(LocalAiScanResult {
        evidence: result.evidence.len(),
        changes,
        removals,
        installed_coverage_status: result.installed.coverage_status,
        installed_reason_code: result.installed.reason_code,
        running_coverage_status: result.running.coverage_status,
        running_reason_code: result.running.reason_code,
        v1_revision_before,
        v1_revision_after: current_revision(database_path)?,
        v2_revision: v2_current_revision(database_path)?,
        snapshot_path,
    })
}

fn persist_evidence(
    database_path: &Path,
    observed_at: &str,
    evidence: &LocalAiEvidence,
) -> Result<bool, StorageError> {
    let outcome = record_v2_observation(
        database_path,
        &evidence.state_type,
        &evidence.subject,
        &evidence.state,
        observed_at,
        "local-ai",
        "local_ai_state_discovered",
        "local_ai_state_changed",
        "statememory-v2-local-ai",
        &[],
    )?;
    Ok(outcome.changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collectors::local_ai::OLLAMA_INSTALLED_COLLECTOR_ID;
    use crate::v2_storage::{get_v2_state, list_v2_coverage, put_v2_state};
    use serde_json::json;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::tempdir;

    fn write_fake_curl(path: &Path, tags: &str, ps: &str, fail_ps: bool) {
        let tags_path = path.with_extension("tags.json");
        let ps_path = path.with_extension("ps.json");
        fs::write(&tags_path, tags).unwrap();
        fs::write(&ps_path, ps).unwrap();

        let ps_command = if fail_ps {
            "exit 22".to_owned()
        } else {
            format!("cat {}", ps_path.display())
        };
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in\n  *\"/api/tags\") cat {} ;;\n  *\"/api/ps\") {} ;;\n  *) exit 22 ;;\nesac\n",
            tags_path.display(),
            ps_command
        );
        fs::write(path, script).unwrap();
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o700);
        fs::set_permissions(path, permissions).unwrap();
    }

    fn tags(model: &str) -> String {
        json!({
            "models": [{
                "name": model,
                "model": model,
                "modified_at": "2026-09-23T00:00:00Z",
                "size": 1234,
                "digest": "abc123",
                "details": {
                    "format": "gguf",
                    "family": "qwen",
                    "families": ["qwen"],
                    "parameter_size": "3B",
                    "quantization_level": "Q4_K_M"
                }
            }]
        })
        .to_string()
    }

    fn ps(model: &str) -> String {
        json!({
            "models": [{
                "name": model,
                "model": model,
                "size": 1200,
                "digest": "abc123",
                "details": {
                    "parent_model": "",
                    "format": "gguf",
                    "family": "qwen",
                    "families": ["qwen"],
                    "parameter_size": "3B",
                    "quantization_level": "Q4_K_M"
                },
                "expires_at": "2026-09-23T00:05:00Z",
                "size_vram": 900,
                "context_length": 4096
            }]
        })
        .to_string()
    }

    #[test]
    fn healthy_sources_persist_and_authorize_removal_independently() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let curl = root.path().join("curl");
        write_fake_curl(&curl, &tags("qwen:test"), &ps("qwen:test"), false);

        let first = run_local_ai_scan_from(
            &database,
            "2026-09-23T00:10:00Z",
            Some(&curl),
            "http://127.0.0.1:11434",
        )
        .unwrap();
        assert_eq!(first.evidence, 2);
        assert_eq!(first.changes, 2);
        assert_eq!(first.removals, 0);
        assert_eq!(first.installed_coverage_status, "healthy");
        assert_eq!(first.running_coverage_status, "healthy");
        assert_eq!(first.v1_revision_before, first.v1_revision_after);
        assert!(
            get_v2_state(&database, OLLAMA_INSTALLED_STATE_TYPE, "ollama:qwen:test")
                .unwrap()
                .is_some()
        );

        write_fake_curl(&curl, "{\"models\":[]}", &ps("qwen:test"), true);
        let second = run_local_ai_scan_from(
            &database,
            "2026-09-23T00:11:00Z",
            Some(&curl),
            "http://127.0.0.1:11434",
        )
        .unwrap();

        assert_eq!(second.installed_coverage_status, "healthy");
        assert_eq!(second.running_coverage_status, "unavailable");
        assert_eq!(second.removals, 1);
        assert!(
            get_v2_state(&database, OLLAMA_INSTALLED_STATE_TYPE, "ollama:qwen:test")
                .unwrap()
                .is_none()
        );
        assert!(get_v2_state(
            &database,
            OLLAMA_RUNNING_STATE_TYPE,
            "ollama-running:qwen:test"
        )
        .unwrap()
        .is_some());
    }

    #[test]
    fn degraded_installed_source_preserves_state_while_running_removal_stays_authoritative() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();
        put_v2_state(
            &database,
            OLLAMA_INSTALLED_STATE_TYPE,
            "ollama:qwen:test",
            "2026-09-23T00:00:00Z",
            &json!({
                "model": "qwen:test",
                "digest": "abc123",
                "size_bytes": 1234,
                "modified_at": "2026-09-23T00:00:00Z",
                "format": "gguf",
                "family": "qwen",
                "families": ["qwen"],
                "parameter_size": "3B",
                "quantization_level": "Q4_K_M"
            }),
        )
        .unwrap();
        put_v2_state(
            &database,
            OLLAMA_RUNNING_STATE_TYPE,
            "ollama-running:qwen:test",
            "2026-09-23T00:00:00Z",
            &json!({
                "model": "qwen:test",
                "digest": "abc123",
                "size_bytes": 1200,
                "format": "gguf",
                "family": "qwen",
                "families": ["qwen"],
                "parameter_size": "3B",
                "quantization_level": "Q4_K_M",
                "size_vram_bytes": 900,
                "context_length": 4096,
                "expires_at": "2026-09-23T00:05:00Z"
            }),
        )
        .unwrap();

        let curl = root.path().join("curl");
        write_fake_curl(&curl, r#"{"models":"invalid"}"#, r#"{"models":[]}"#, false);

        let result = run_local_ai_scan_from(
            &database,
            "2026-09-23T00:12:00Z",
            Some(&curl),
            "http://127.0.0.1:11434",
        )
        .unwrap();

        assert_eq!(result.installed_coverage_status, "degraded");
        assert_eq!(
            result.installed_reason_code.as_deref(),
            Some("ollama-response-contract-invalid")
        );
        assert_eq!(result.running_coverage_status, "healthy");
        assert_eq!(result.removals, 1);
        assert!(
            get_v2_state(&database, OLLAMA_INSTALLED_STATE_TYPE, "ollama:qwen:test")
                .unwrap()
                .is_some()
        );
        assert!(get_v2_state(
            &database,
            OLLAMA_RUNNING_STATE_TYPE,
            "ollama-running:qwen:test"
        )
        .unwrap()
        .is_none());
    }

    #[test]
    fn unavailable_sources_preserve_prior_evidence() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();
        put_v2_state(
            &database,
            OLLAMA_INSTALLED_STATE_TYPE,
            "ollama:qwen:test",
            "2026-09-23T00:00:00Z",
            &json!({
                "model": "qwen:test",
                "digest": "abc123",
                "size_bytes": 1234,
                "modified_at": "2026-09-23T00:00:00Z",
                "format": "gguf",
                "family": "qwen",
                "families": ["qwen"],
                "parameter_size": "3B",
                "quantization_level": "Q4_K_M"
            }),
        )
        .unwrap();

        let result = run_local_ai_scan_from(
            &database,
            "2026-09-23T00:12:00Z",
            None,
            "http://192.0.2.1:11434",
        )
        .unwrap();

        assert_eq!(result.installed_coverage_status, "unavailable");
        assert_eq!(result.removals, 0);
        assert!(
            get_v2_state(&database, OLLAMA_INSTALLED_STATE_TYPE, "ollama:qwen:test")
                .unwrap()
                .is_some()
        );

        let coverage = list_v2_coverage(&database).unwrap();
        assert!(coverage.iter().any(|record| {
            record.collector_id == OLLAMA_INSTALLED_COLLECTOR_ID
                && record.coverage_status == "unavailable"
        }));
    }
}
