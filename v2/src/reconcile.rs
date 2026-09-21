use crate::bear_views::render_bear_views_safely;
use crate::config::ObserverConfig;
use crate::core_scan::{run_core_scan_deferred_snapshot, CoreScanResult};
use crate::developer_scan::{run_developer_scan_deferred_snapshot, DeveloperScanResult};
use crate::scan::{run_scan, ScanResult};
use crate::v2_snapshot::publish_v2_snapshot;
use crate::v2_storage::v2_current_revision;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct AdapterOutcome {
    pub status: &'static str,
    pub reason_code: Option<&'static str>,
    pub metrics: Option<Value>,
}

impl AdapterOutcome {
    fn healthy(metrics: Value) -> Self {
        Self {
            status: "healthy",
            reason_code: None,
            metrics: Some(metrics),
        }
    }

    fn failed(reason_code: &'static str) -> Self {
        Self {
            status: "failed",
            reason_code: Some(reason_code),
            metrics: None,
        }
    }

    pub fn is_healthy(&self) -> bool {
        self.status == "healthy"
    }

    pub fn to_json(&self) -> Value {
        json!({
            "status": self.status,
            "reason_code": self.reason_code,
            "metrics": self.metrics,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReconciliationResult {
    pub overall_status: &'static str,
    pub compatibility: AdapterOutcome,
    pub core: AdapterOutcome,
    pub developer: AdapterOutcome,
    pub v2_snapshot: AdapterOutcome,
    pub snapshot_path: PathBuf,
}

impl ReconciliationResult {
    pub fn to_json(&self) -> Value {
        json!({
            "authority": "observation-only",
            "persisted": true,
            "overall_status": self.overall_status,
            "adapters": {
                "compatibility-v1": self.compatibility.to_json(),
                "core-v2": self.core.to_json(),
                "developer-v2": self.developer.to_json(),
                "snapshot-v2": self.v2_snapshot.to_json(),
            },
            "snapshot_path": self.snapshot_path.to_string_lossy(),
        })
    }
}

pub fn run_reconciliation(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
) -> ReconciliationResult {
    let compatibility = match run_scan(
        database_path,
        config,
        observed_at,
        runtime_search_path,
    ) {
        Ok(result) => {
            let bear_generated_files =
                render_bear_views_safely(&config.generated_root, database_path, observed_at).len();
            AdapterOutcome::healthy(v1_metrics(&result, bear_generated_files))
        },
        Err(_) => AdapterOutcome::failed("compatibility_v1_scan_failed"),
    };

    let core = match run_core_scan_deferred_snapshot(database_path, observed_at) {
        Ok(result) => AdapterOutcome::healthy(core_metrics(&result)),
        Err(_) => AdapterOutcome::failed("core_v2_scan_failed"),
    };

    let developer = match run_developer_scan_deferred_snapshot(database_path, observed_at) {
        Ok(result) => AdapterOutcome::healthy(developer_metrics(&result)),
        Err(_) => AdapterOutcome::failed("developer_v2_scan_failed"),
    };

    let snapshot_path = database_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("export/current-v2.json");

    let v2_snapshot = if core.is_healthy() || developer.is_healthy() {
        match publish_v2_snapshot(database_path, &snapshot_path, observed_at) {
            Ok(path) => AdapterOutcome::healthy(json!({
                "path": path.to_string_lossy(),
                "v2_revision": v2_current_revision(database_path).ok(),
            })),
            Err(_) => AdapterOutcome::failed("v2_snapshot_publish_failed"),
        }
    } else {
        AdapterOutcome::failed("no_v2_adapter_succeeded")
    };

    let adapter_health = [
        compatibility.is_healthy(),
        core.is_healthy(),
        developer.is_healthy(),
        v2_snapshot.is_healthy(),
    ];
    let healthy_count = adapter_health.iter().filter(|healthy| **healthy).count();
    let overall_status = if healthy_count == adapter_health.len() {
        "healthy"
    } else if healthy_count == 0 {
        "failed"
    } else {
        "degraded"
    };

    ReconciliationResult {
        overall_status,
        compatibility,
        core,
        developer,
        v2_snapshot,
        snapshot_path,
    }
}

fn v1_metrics(result: &ScanResult, bear_generated_files: usize) -> Value {
    let coverage = result
        .coverage
        .iter()
        .map(|(collector, input)| {
            (
                collector.clone(),
                json!({
                    "complete": input.complete,
                    "status": input.status,
                }),
            )
        })
        .collect::<Map<_, _>>();

    json!({
        "changes": result.changes,
        "coverage": coverage,
        "generated_files": result.generated_files + bear_generated_files,
        "project_descriptors": result.project_descriptors,
        "project_environments": result.project_environments,
        "projects": result.projects,
        "runtimes": result.runtimes,
    })
}

fn core_metrics(result: &CoreScanResult) -> Value {
    json!({
        "collectors": result.collectors,
        "evidence": result.evidence,
        "changes": result.changes,
        "removals": result.removals,
        "v1_revision_before": result.v1_revision_before,
        "v1_revision_after": result.v1_revision_after,
        "v2_revision": result.v2_revision,
    })
}

fn developer_metrics(result: &DeveloperScanResult) -> Value {
    json!({
        "evidence": result.evidence,
        "changes": result.changes,
        "removals": result.removals,
        "v1_revision_before": result.v1_revision_before,
        "v1_revision_after": result.v1_revision_after,
        "v2_revision": result.v2_revision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapter_outcome_json_is_bounded_and_reason_coded() {
        let failure = AdapterOutcome::failed("core_v2_scan_failed");
        assert_eq!(failure.to_json()["status"], "failed");
        assert_eq!(
            failure.to_json()["reason_code"],
            "core_v2_scan_failed"
        );
        assert!(failure.to_json()["metrics"].is_null());

        let healthy = AdapterOutcome::healthy(json!({"changes": 2}));
        assert_eq!(healthy.to_json()["status"], "healthy");
        assert_eq!(healthy.to_json()["metrics"]["changes"], 2);
        assert!(healthy.to_json()["reason_code"].is_null());
    }

    #[test]
    fn reconciliation_json_names_independent_adapter_boundaries() {
        let result = ReconciliationResult {
            overall_status: "degraded",
            compatibility: AdapterOutcome::healthy(json!({"projects": 1})),
            core: AdapterOutcome::failed("core_v2_scan_failed"),
            developer: AdapterOutcome::healthy(json!({"evidence": 1})),
            v2_snapshot: AdapterOutcome::healthy(json!({"v2_revision": 4})),
            snapshot_path: PathBuf::from("/tmp/current-v2.json"),
        };

        let value = result.to_json();
        assert_eq!(value["overall_status"], "degraded");
        assert_eq!(value["adapters"]["compatibility-v1"]["status"], "healthy");
        assert_eq!(value["adapters"]["core-v2"]["status"], "failed");
        assert_eq!(value["adapters"]["developer-v2"]["status"], "healthy");
        assert_eq!(value["adapters"]["snapshot-v2"]["status"], "healthy");
        assert_eq!(value["authority"], "observation-only");
    }
}
