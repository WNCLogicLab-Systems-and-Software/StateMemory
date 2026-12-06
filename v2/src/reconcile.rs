use crate::authorization::{CollectionAuthorizer, CollectorId};
use crate::bear_views::render_bear_views_safely;
use crate::collectors::context::default_context_snapshot_path;
#[cfg(test)]
use crate::collectors::core::CorePaths;
use crate::config::{load_observer_config, ObserverConfig};
use crate::context_scan::{run_context_scan_deferred_snapshot, ContextScanResult};
#[cfg(test)]
use crate::core_scan::run_core_scan_with_paths_deferred_snapshot;
use crate::core_scan::{run_core_scan_deferred_snapshot, CoreScanError, CoreScanResult};
use crate::developer_scan::{run_developer_scan_rooted_guarded, DeveloperScanResult};
use crate::local_ai_scan::{run_local_ai_scan_deferred_snapshot, LocalAiScanResult};
use crate::obsidian_semantics::{
    render_reconciliation_semantic_views_safely_with_profiles, ReconciliationSemanticResult,
};
use crate::profile::Profile;
use crate::scan::{run_scan_with_authorizer, ScanResult};
use crate::storage::{initialize_database, visible_v1_revision};
use crate::toolchain_scan::{run_toolchain_scan_deferred_snapshot, ToolchainScanResult};
use crate::v2_protocol::validate_v2_timestamp_text;
use crate::v2_storage::{initialize_v2_extension, visible_v2_revision};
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

    pub fn disabled(reason_code: &'static str) -> Self {
        Self {
            status: "disabled",
            reason_code: Some(reason_code),
            metrics: None,
        }
    }

    pub fn is_healthy(&self) -> bool {
        self.status == "healthy"
    }

    pub fn is_disabled(&self) -> bool {
        self.status == "disabled"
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
    pub toolchain: AdapterOutcome,
    pub context: AdapterOutcome,
    pub local_ai: AdapterOutcome,
    pub gaming: AdapterOutcome,
    pub v2_snapshot: AdapterOutcome,
    pub snapshot_path: PathBuf,
    pub privacy_conflicts: Vec<crate::generated_manifest::OwnershipConflict>,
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
                "toolchain-v2": self.toolchain.to_json(),
                "context-v2": self.context.to_json(),
                "local-ai-v2": self.local_ai.to_json(),
                "gaming-v2": self.gaming.to_json(),
                "snapshot-v2": self.v2_snapshot.to_json(),
            },
            "snapshot_path": self.snapshot_path.to_string_lossy(),
            "privacy_conflicts": self.privacy_conflicts.iter().map(|c| {
                json!({
                    "relative_path": c.relative_path,
                    "full_path": c.full_path.to_string_lossy(),
                    "kind": match c.kind {
                        crate::generated_manifest::ConflictKind::DisabledProfilePreservedInHumanFile => "disabled_profile_preserved_in_human_file",
                        crate::generated_manifest::ConflictKind::HumanModifiedGeneratedFile => "human_modified_generated_file",
                        crate::generated_manifest::ConflictKind::UnmanifestedExistingFile => "unmanifested_existing_file",
                        crate::generated_manifest::ConflictKind::AmbiguousStagedTempFile => "ambiguous_staged_temp_file",
                    },
                    "reason": c.reason,
                })
            }).collect::<Vec<_>>(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileError {
    pub code: &'static str,
}

impl std::fmt::Display for ReconcileError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.code)
    }
}

impl std::error::Error for ReconcileError {}

#[derive(Debug, Clone, Copy, Default)]
struct ReconcileSourceOverrides<'a> {
    mise_executable: Option<&'a Path>,
    context_snapshot_path: Option<&'a Path>,
    curl_executable: Option<&'a Path>,
}

/// Reject superseded ordinary output. With writes enabled, rebuild only established
/// output paths from retained evidence under the current policy (or empty scope).
pub fn verify_operation_policy(
    config: &ObserverConfig,
    authorizer: &CollectionAuthorizer,
    observed_at: &str,
    refresh_on_change: bool,
) -> Result<(), ReconcileError> {
    if authorizer.verify_current().is_ok() {
        return Ok(());
    }
    if refresh_on_change {
        let mut effective = load_observer_config(
            config.config_path.as_deref(),
            Some(&config.database_path),
            Some(&config.projects_root),
            Some(&config.generated_root),
            Some(&config.project_metadata_path),
        )
        .unwrap_or_else(|_| config.clone());
        if CollectionAuthorizer::from_config(&effective, false).is_err()
            || effective.admitted_source_bytes.is_none()
        {
            effective.profiles.clear();
            effective.profile_selection = crate::config::ProfileSelection::Explicit(Vec::new());
        }
        refresh_visibility_projections(&effective, observed_at)?;
    }
    Err(ReconcileError {
        code: "collection_policy_changed",
    })
}

/// Refresh ordinary projections from retained evidence only. Never invokes collectors.
/// Errors are propagated so a resident cannot mark stale projections as refreshed.
pub fn refresh_visibility_projections(
    config: &ObserverConfig,
    observed_at: &str,
) -> Result<crate::generated_cleanup::ProfileCleanupReport, ReconcileError> {
    let result = refresh_visibility_projections_inner(config, observed_at);
    if result.is_err() {
        // Failed retained acquisition must not leave a previously authorized managed
        // projection visible. Existing ownership rules preserve explicit human conflicts.
        // Destinations are independent: an ownership or I/O failure in one must
        // not prevent invalidation of another. Retain bounded component identities,
        // never raw filesystem/database error text, and aggregate only after all attempts.
        let generated_failed = crate::generated_cleanup::prune_disabled_profile_views_with_report(
            &config.generated_root,
            &[],
        )
        .is_err();
        let v1_failed = crate::snapshot::publish_current_snapshot_with_profiles(
            &config.database_path,
            &config.export_root().join("current-v1.json"),
            observed_at,
            Some(&[]),
        )
        .is_err();
        let v2_failed = crate::v2_snapshot::publish_v2_snapshot_with_profiles(
            &config.database_path,
            &config.export_root().join("current-v2.json"),
            observed_at,
            Some(&[]),
        )
        .is_err();
        let emergency_code = match (generated_failed, v1_failed, v2_failed) {
            (false, false, false) => None,
            (true, false, false) => {
                Some("visibility_projection_refresh_failed_emergency_generated")
            }
            (false, true, false) => Some("visibility_projection_refresh_failed_emergency_v1"),
            (false, false, true) => Some("visibility_projection_refresh_failed_emergency_v2"),
            (true, true, false) => {
                Some("visibility_projection_refresh_failed_emergency_generated_v1")
            }
            (true, false, true) => {
                Some("visibility_projection_refresh_failed_emergency_generated_v2")
            }
            (false, true, true) => Some("visibility_projection_refresh_failed_emergency_v1_v2"),
            (true, true, true) => {
                Some("visibility_projection_refresh_failed_emergency_generated_v1_v2")
            }
        };
        if let Some(code) = emergency_code {
            return Err(ReconcileError { code });
        }
    }
    result
}
fn refresh_visibility_projections_inner(
    config: &ObserverConfig,
    observed_at: &str,
) -> Result<crate::generated_cleanup::ProfileCleanupReport, ReconcileError> {
    let mut daily_dates =
        std::collections::BTreeSet::from([observed_at.get(..10).unwrap_or(observed_at).to_owned()]);
    let failed = || ReconcileError {
        code: "visibility_projection_refresh_failed",
    };
    initialize_v2_extension(&config.database_path).map_err(|_| failed())?;
    crate::snapshot::publish_current_snapshot_with_profiles(
        &config.database_path,
        &config.export_root().join("current-v1.json"),
        observed_at,
        Some(&config.profiles),
    )
    .map_err(|_| ReconcileError {
        code: "visibility_projection_refresh_failed",
    })?;
    crate::v2_snapshot::publish_v2_snapshot_with_profiles(
        &config.database_path,
        &config.export_root().join("current-v2.json"),
        observed_at,
        Some(&config.profiles),
    )
    .map_err(|_| ReconcileError {
        code: "visibility_projection_refresh_failed",
    })?;
    let mut report = crate::generated_cleanup::prune_disabled_profile_views_with_report(
        &config.generated_root,
        &config.profiles,
    )
    .map_err(|_| ReconcileError {
        code: "visibility_projection_refresh_failed",
    })?;
    if crate::generated_manifest::validate_generated_root(&config.generated_root, false)
        .map_err(|_| ReconcileError {
            code: "visibility_projection_refresh_failed",
        })?
        .is_some()
    {
        // Dated/shared projections can contain multiple profiles. Invalidate managed
        // copies before rebuilding; modified human copies remain explicit conflicts.
        let mut session = crate::generated_manifest::GeneratedSession::open(&config.generated_root)
            .map_err(|_| ReconcileError {
                code: "visibility_projection_refresh_failed",
            })?;
        for name in session.manifest().files.keys() {
            if let Some(day) = name
                .strip_prefix("Daily/")
                .and_then(|name| name.strip_suffix(".md"))
            {
                if chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok() {
                    daily_dates.insert(day.to_owned());
                }
            }
        }
        report.removed.extend(
            session
                .remove_owned_dir_markdown_for_disabled_profile(
                    Path::new("Daily"),
                    None,
                    "current-visibility-policy",
                )
                .map_err(|_| ReconcileError {
                    code: "visibility_projection_refresh_failed",
                })?,
        );
        for rel in ["Systems/System Provenance.md", "Systems/Setup History.md"] {
            if let Some(path) = session
                .remove_owned_relative_file_for_disabled_profile(
                    Path::new(rel),
                    None,
                    "current-visibility-policy",
                )
                .map_err(|_| ReconcileError {
                    code: "visibility_projection_refresh_failed",
                })?
            {
                report.removed.push(path);
            }
        }
        report
            .privacy_conflicts
            .extend(session.commit().map_err(|_| ReconcileError {
                code: "visibility_projection_refresh_failed",
            })?);
    }
    // Presentation consumes canonical observation payloads, not wire envelopes.
    // Keep profile filtering in the established reader before decoding.
    let retained = crate::storage::visual_observed_states(&config.database_path, &config.profiles)
        .map_err(|_| failed())?
        .states;
    let projects: Vec<_> = retained
        .iter()
        .filter(|r| r.state_type == "project")
        .map(|r| r.state.clone())
        .collect();
    let runtimes: Vec<_> = retained
        .iter()
        .filter(|r| r.state_type == "runtime")
        .map(|r| r.state.clone())
        .collect();
    let environments: Vec<_> = retained
        .iter()
        .filter(|r| r.state_type == "project_environment")
        .map(|r| r.state.clone())
        .collect();
    let subjects: Vec<_> = retained
        .iter()
        .filter(|r| matches!(r.state_type.as_str(), "project" | "runtime"))
        .map(|r| (r.state_type.clone(), r.subject.clone()))
        .collect();
    let activity = crate::history::visual_activity_for_subjects(
        &config.database_path,
        observed_at.get(..10).unwrap_or(observed_at),
        &config.profiles,
        &subjects,
    )
    .map_err(|_| failed())?;
    if config.profiles.contains(&Profile::Developer) {
        let metadata =
            crate::project_metadata::load_project_metadata(Some(&config.project_metadata_path))
                .map_err(|_| failed())?;
        crate::project_views::render_project_metadata_views(
            &config.generated_root,
            observed_at,
            &projects,
            &metadata,
            &activity,
            &runtimes,
            &environments,
        )
        .map_err(|_| failed())?;
        if config.profiles.contains(&Profile::Core) && !runtimes.is_empty() {
            crate::runtime_views::render_runtime_views(
                &config.generated_root,
                observed_at,
                &runtimes,
                &activity,
            )
            .map_err(|_| failed())?;
        }
        crate::obsidian_semantics::render_obsidian_semantic_views_with_profiles(
            &config.generated_root,
            observed_at,
            &projects,
            &runtimes,
            Some(&metadata),
            &config.profiles,
        )
        .map_err(|_| failed())?;
    }
    if !config.profiles.is_empty() {
        let semantic = render_reconciliation_semantic_views_safely_with_profiles(
            &config.generated_root,
            &config.database_path,
            observed_at,
            Some(&config.profiles),
        );
        let hardware =
            crate::obsidian_semantics::render_hardware_inventory_views_safely_with_profiles(
                &config.generated_root,
                &config.database_path,
                observed_at,
                Some(&config.profiles),
            );
        let relationships =
            crate::obsidian_semantics::render_runtime_relationship_views_safely_with_profiles(
                &config.generated_root,
                &config.database_path,
                observed_at,
                Some(&config.profiles),
            );
        if relationships.status == "failed" {
            return Err(ReconcileError {
                code: "visibility_projection_refresh_failed",
            });
        }
        if hardware.status == "failed" {
            return Err(ReconcileError {
                code: "visibility_projection_refresh_failed",
            });
        }
        if semantic.status != "healthy" {
            return Err(ReconcileError {
                code: "visibility_projection_refresh_failed",
            });
        }
        crate::computer_map::render_computer_map_canvas_with_profiles(
            &config.generated_root,
            &config.profiles,
        )
        .map_err(|_| ReconcileError {
            code: "visibility_projection_refresh_failed",
        })?;
        if config.profiles.contains(&Profile::Core) {
            let snapshot = crate::snapshot::build_current_snapshot_with_profiles(
                &config.database_path,
                observed_at,
                Some(&config.profiles),
            )
            .map_err(|_| ReconcileError {
                code: "visibility_projection_refresh_failed",
            })?;
            let summary = crate::history::summarize_history_with_profiles(
                &config.database_path,
                Some(&config.profiles),
            )
            .map_err(|_| ReconcileError {
                code: "visibility_projection_refresh_failed",
            })?;
            for day in daily_dates {
                let events = crate::history::list_events_for_date_with_profiles(
                    &config.database_path,
                    &day,
                    Some(&config.profiles),
                )
                .map_err(|_| ReconcileError {
                    code: "visibility_projection_refresh_failed",
                })?;
                crate::daily_views::render_daily_views_for_date(
                    &config.generated_root,
                    observed_at,
                    &day,
                    &projects,
                    &runtimes,
                    &events,
                    &summary,
                )
                .map_err(|_| ReconcileError {
                    code: "visibility_projection_refresh_failed",
                })?;
            }
            let setup_types = [
                "software_installed",
                "software_upgraded",
                "software_removed",
                "software_purged",
                "apt_history_summary",
            ]
            .map(str::to_owned);
            let setup_events = crate::history::list_events_by_types_with_profiles(
                &config.database_path,
                &setup_types,
                20,
                Some(&config.profiles),
            )
            .map_err(|_| ReconcileError {
                code: "visibility_projection_refresh_failed",
            })?;
            crate::setup_history_views::render_setup_history_view(
                &config.generated_root,
                observed_at,
                &summary,
                &setup_events,
            )
            .map_err(|_| ReconcileError {
                code: "visibility_projection_refresh_failed",
            })?;
            let provenance_events = crate::history::list_events_with_profiles(
                &config.database_path,
                30,
                Some(&config.profiles),
            )
            .map_err(|_| ReconcileError {
                code: "visibility_projection_refresh_failed",
            })?;
            let coverage: std::collections::BTreeMap<_, _> = snapshot["coverage"]
                .as_object()
                .into_iter()
                .flat_map(|items| items.iter())
                .map(|(key, value)| {
                    (
                        key.clone(),
                        crate::snapshot::PeriodicCoverageInput {
                            complete: value["coverage_status"].as_str() == Some("healthy"),
                            status: value["coverage_status"].as_str().map(str::to_owned),
                        },
                    )
                })
                .collect();
            crate::system_provenance_views::render_system_provenance_view(
                &config.generated_root,
                observed_at,
                &runtimes,
                &projects,
                &environments,
                &coverage,
                &provenance_events,
            )
            .map_err(|_| ReconcileError {
                code: "visibility_projection_refresh_failed",
            })?;
        }
    }
    if !config.profiles.is_empty() {
        crate::obsidian_semantics::render_navigation_views(
            &config.generated_root,
            observed_at,
            &config.profiles,
        )
        .map_err(|_| ReconcileError {
            code: "visibility_projection_refresh_failed",
        })?;
    }
    if !config.profiles.is_empty() {
        let mut session = crate::generated_manifest::GeneratedSession::open(&config.generated_root)
            .map_err(|_| failed())?;
        for rel in [
            "Projects/Dashboard.md",
            "Daily/Today.md",
            "Systems/Kubuntu Workstation.md",
            "Systems/System Provenance.md",
        ] {
            let Some((path, _, entry)) = session
                .check_owned_and_unmodified(Path::new(rel))
                .map_err(|_| failed())?
            else {
                continue;
            };
            let text = session
                .read_owned_file_string(&path)
                .map_err(|_| failed())?;
            let text=format!("{text}\n> partial retained reconstruction: at most32records per state type and10activity events per selected subject; counts describe selected evidence, not the whole inventory. No new collection.\n");
            session
                .stage_file(
                    Path::new(rel),
                    text.as_bytes(),
                    &entry.resource_identity,
                    &entry.profile,
                    &entry.generated_at,
                    false,
                )
                .map_err(|_| failed())?;
        }
        report
            .privacy_conflicts
            .extend(session.commit().map_err(|_| failed())?);
    }
    Ok(report)
}

pub fn run_reconciliation(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
) -> Result<ReconciliationResult, ReconcileError> {
    run_reconciliation_with_overrides(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        None,
        None,
    )
}

pub fn run_reconciliation_with_authorizer(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    authorizer: &CollectionAuthorizer,
) -> Result<ReconciliationResult, ReconcileError> {
    run_reconciliation_with_overrides_authorized(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        None,
        None,
        authorizer,
    )
}

pub fn run_reconciliation_with_mise(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    mise_executable: Option<&Path>,
) -> Result<ReconciliationResult, ReconcileError> {
    run_reconciliation_with_overrides(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        mise_executable,
        None,
    )
}

pub fn run_reconciliation_with_overrides(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    mise_executable: Option<&Path>,
    context_snapshot_path: Option<&Path>,
) -> Result<ReconciliationResult, ReconcileError> {
    let authorizer =
        CollectionAuthorizer::from_config(config, false).map_err(|_| ReconcileError {
            code: "privacy_consent_required",
        })?;
    run_reconciliation_with_overrides_authorized(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        mise_executable,
        context_snapshot_path,
        &authorizer,
    )
}

pub fn run_reconciliation_with_overrides_authorized(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    mise_executable: Option<&Path>,
    context_snapshot_path: Option<&Path>,
    authorizer: &CollectionAuthorizer,
) -> Result<ReconciliationResult, ReconcileError> {
    run_reconciliation_with_core(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        ReconcileSourceOverrides {
            mise_executable,
            context_snapshot_path,
            curl_executable: None,
        },
        authorizer,
        run_core_scan_deferred_snapshot,
    )
}

fn run_reconciliation_with_core<F>(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    overrides: ReconcileSourceOverrides<'_>,
    authorizer: &CollectionAuthorizer,
    core_runner: F,
) -> Result<ReconciliationResult, ReconcileError>
where
    F: FnOnce(&Path, &str) -> Result<CoreScanResult, CoreScanError>,
{
    validate_v2_timestamp_text(observed_at).map_err(|_| ReconcileError {
        code: "invalid_observed_at",
    })?;

    let _op_lock = crate::database_lock::acquire_operation_lock(database_path).map_err(|_| {
        ReconcileError {
            code: "database_locked",
        }
    })?;

    if authorizer.authorized_profiles().is_empty() {
        initialize_database(database_path).map_err(|_| ReconcileError {
            code: "database_init_failed",
        })?;
        initialize_v2_extension(database_path).map_err(|_| ReconcileError {
            code: "database_init_failed",
        })?;
    }

    verify_operation_policy(config, authorizer, observed_at, true)?;
    let mut compatibility = if authorizer
        .authorize(CollectorId::V1CompatibilityScan)
        .is_ok()
    {
        match run_scan_with_authorizer(
            database_path,
            config,
            observed_at,
            runtime_search_path,
            authorizer,
        ) {
            Ok(result) => AdapterOutcome::healthy(v1_metrics(&result, 0)),
            Err(_) => AdapterOutcome::failed("compatibility_v1_scan_failed"),
        }
    } else {
        AdapterOutcome::disabled("profile_disabled")
    };

    verify_operation_policy(config, authorizer, observed_at, true)?;
    if authorizer.is_authorized(CollectorId::BearProvenanceIngest) {
        let bear_generated_files =
            render_bear_views_safely(&config.generated_root, database_path, observed_at).len();
        if let Some(metrics) = compatibility
            .metrics
            .as_mut()
            .and_then(Value::as_object_mut)
        {
            let generated_files = metrics
                .get("generated_files")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            metrics.insert(
                "generated_files".to_owned(),
                json!(generated_files + bear_generated_files as u64),
            );
        }
    }

    verify_operation_policy(config, authorizer, observed_at, true)?;
    let mut core = if authorizer.authorize(CollectorId::CoreHardware).is_ok() {
        let before = visible_revision_before(database_path, &config.profiles);
        match core_runner(database_path, observed_at) {
            Ok(result) => AdapterOutcome::healthy(scoped_adapter_metrics(
                core_metrics(&result),
                database_path,
                &config.profiles,
                before,
            )),
            Err(_) => AdapterOutcome::failed("core_v2_scan_failed"),
        }
    } else {
        AdapterOutcome::disabled("profile_disabled")
    };

    verify_operation_policy(config, authorizer, observed_at, true)?;
    let developer = if authorizer
        .authorize(CollectorId::DeveloperDescriptorsV2)
        .is_ok()
    {
        let before = visible_revision_before(database_path, &config.profiles);
        match run_developer_scan_rooted_guarded(
            database_path,
            &config.projects_root,
            observed_at,
            || authorizer.verify_current().is_ok(),
            false,
        ) {
            Ok(result) => AdapterOutcome::healthy(scoped_adapter_metrics(
                developer_metrics(&result),
                database_path,
                &config.profiles,
                before,
            )),
            Err(_) => AdapterOutcome::failed("developer_v2_scan_failed"),
        }
    } else {
        AdapterOutcome::disabled("profile_disabled")
    };

    verify_operation_policy(config, authorizer, observed_at, true)?;
    let mut toolchain = if authorizer
        .authorize(CollectorId::ToolchainContextV2)
        .is_ok()
    {
        let before = visible_revision_before(database_path, &config.profiles);
        match run_toolchain_scan_deferred_snapshot(
            database_path,
            observed_at,
            overrides.mise_executable,
        ) {
            Ok(result) => AdapterOutcome::healthy(scoped_adapter_metrics(
                toolchain_metrics(&result),
                database_path,
                &config.profiles,
                before,
            )),
            Err(_) => AdapterOutcome::failed("toolchain_v2_scan_failed"),
        }
    } else {
        AdapterOutcome::disabled("profile_disabled")
    };

    let context_snapshot = overrides
        .context_snapshot_path
        .map(PathBuf::from)
        .unwrap_or_else(default_context_snapshot_path);
    verify_operation_policy(config, authorizer, observed_at, true)?;
    let context = if authorizer
        .authorize(CollectorId::PersonalDesktopContextV2)
        .is_ok()
    {
        let before = visible_revision_before(database_path, &config.profiles);
        match run_context_scan_deferred_snapshot(database_path, &context_snapshot, observed_at) {
            Ok(result) => AdapterOutcome::healthy(scoped_adapter_metrics(
                context_metrics(&result),
                database_path,
                &config.profiles,
                before,
            )),
            Err(_) => AdapterOutcome::failed("context_v2_scan_failed"),
        }
    } else {
        AdapterOutcome::disabled("profile_disabled")
    };

    verify_operation_policy(config, authorizer, observed_at, true)?;
    let local_ai = if authorizer.authorize(CollectorId::LocalAiV2).is_ok() {
        let before = visible_revision_before(database_path, &config.profiles);
        match run_local_ai_scan_deferred_snapshot(
            database_path,
            observed_at,
            overrides.curl_executable,
        ) {
            Ok(result) => AdapterOutcome::healthy(scoped_adapter_metrics(
                local_ai_metrics(&result),
                database_path,
                &config.profiles,
                before,
            )),
            Err(_) => AdapterOutcome::failed("local_ai_v2_scan_failed"),
        }
    } else {
        AdapterOutcome::disabled("profile_disabled")
    };

    verify_operation_policy(config, authorizer, observed_at, true)?;
    let gaming = if authorizer.authorize(CollectorId::GamingV2).is_ok() {
        match crate::gaming_scan::run_gaming_scan_deferred_snapshot(database_path, observed_at) {
            Ok(result) => AdapterOutcome::healthy(json!({
                "evidence": result.evidence,
                "changes": result.changes,
                "removals": result.removals,
            })),
            Err(_) => AdapterOutcome::failed("gaming_v2_scan_failed"),
        }
    } else {
        AdapterOutcome::disabled("profile_disabled")
    };

    verify_operation_policy(config, authorizer, observed_at, true)?;

    if !authorizer.is_authorized(CollectorId::V1CompatibilityScan) {
        let v1_export = config.export_root().join("current-v1.json");
        if v1_export.exists() {
            let _ = crate::snapshot::publish_current_snapshot_with_profiles(
                database_path,
                &v1_export,
                observed_at,
                Some(&config.profiles),
            );
        }
        if config.profiles.contains(&Profile::Core)
            && crate::generated_manifest::validate_generated_root(&config.generated_root, false)
                .ok()
                .flatten()
                .is_some()
        {
            let local_date = observed_at.get(..10).unwrap_or(observed_at);
            if let (Ok(daily_events), Ok(history_summary)) = (
                crate::history::list_events_for_date_with_profiles(
                    database_path,
                    local_date,
                    Some(&config.profiles),
                ),
                crate::history::summarize_history_with_profiles(
                    database_path,
                    Some(&config.profiles),
                ),
            ) {
                let _ = crate::daily_views::render_daily_views(
                    &config.generated_root,
                    observed_at,
                    &[],
                    &[],
                    &daily_events,
                    &history_summary,
                );
                let setup_event_types = [
                    "software_installed".to_owned(),
                    "software_upgraded".to_owned(),
                    "software_removed".to_owned(),
                    "software_purged".to_owned(),
                    "apt_history_summary".to_owned(),
                ];
                if let Ok(setup_events) = crate::history::list_events_by_types_with_profiles(
                    database_path,
                    &setup_event_types,
                    20,
                    Some(&config.profiles),
                ) {
                    let _ = crate::setup_history_views::render_setup_history_view(
                        &config.generated_root,
                        observed_at,
                        &history_summary,
                        &setup_events,
                    );
                }
            }
        }
    }

    verify_operation_policy(config, authorizer, observed_at, true)?;
    let semantic = if config.profiles.is_empty() {
        ReconciliationSemanticResult {
            status: "disabled",
            generated_files: 0,
            touched_files: 0,
        }
    } else {
        render_reconciliation_semantic_views_safely_with_profiles(
            &config.generated_root,
            database_path,
            observed_at,
            Some(&config.profiles),
        )
    };
    let hardware = crate::obsidian_semantics::render_hardware_inventory_views_safely_with_profiles(
        &config.generated_root,
        database_path,
        observed_at,
        Some(&config.profiles),
    );
    if let Some(metrics) = core.metrics.as_mut().and_then(Value::as_object_mut) {
        metrics.insert("hardware_projection".into(),json!({"status":hardware.status,"generated_files":hardware.generated_files,"touched_files":hardware.touched_files}));
    }
    let relationships =
        crate::obsidian_semantics::render_runtime_relationship_views_safely_with_profiles(
            &config.generated_root,
            database_path,
            observed_at,
            Some(&config.profiles),
        );
    if let Some(metrics) = toolchain.metrics.as_mut().and_then(Value::as_object_mut) {
        metrics.insert("relationship_projection".into(),json!({"status":relationships.status,"generated_files":relationships.generated_files,"touched_files":relationships.touched_files}));
    }
    let cleanup_report = crate::generated_cleanup::prune_disabled_profile_views_with_report(
        &config.generated_root,
        &config.profiles,
    )
    .unwrap_or_default();
    if !config.profiles.is_empty() {
        let _ = crate::computer_map::render_computer_map_canvas_with_profiles(
            &config.generated_root,
            &config.profiles,
        );
    }
    if let Some(metrics) = compatibility
        .metrics
        .as_mut()
        .and_then(Value::as_object_mut)
    {
        let generated_files = metrics
            .get("generated_files")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        metrics.insert(
            "generated_files".to_owned(),
            json!(generated_files + semantic.generated_files as u64),
        );
        metrics.insert(
            "semantic_projection".to_owned(),
            json!({
                "status": semantic.status,
                "generated_files": semantic.generated_files,
                "touched_files": semantic.touched_files,
            }),
        );
    }

    if !config.profiles.is_empty() {
        crate::obsidian_semantics::render_navigation_views(
            &config.generated_root,
            observed_at,
            &config.profiles,
        )
        .map_err(|_| ReconcileError {
            code: "visibility_projection_refresh_failed",
        })?;
    }
    let snapshot_path = database_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("export/current-v2.json");

    verify_operation_policy(config, authorizer, observed_at, true)?;
    let v2_snapshot = if authorizer.authorized_profiles().is_empty()
        || core.is_healthy()
        || developer.is_healthy()
        || toolchain.is_healthy()
        || context.is_healthy()
        || local_ai.is_healthy()
        || gaming.is_healthy()
    {
        match crate::v2_snapshot::publish_v2_snapshot_with_profiles(
            database_path,
            &snapshot_path,
            observed_at,
            Some(&config.profiles),
        ) {
            Ok(path) => AdapterOutcome::healthy(json!({
                "path": path.to_string_lossy(),
                "v2_revision": visible_v2_revision(database_path, &config.profiles).ok(),
            })),
            Err(_) => AdapterOutcome::failed("v2_snapshot_publish_failed"),
        }
    } else {
        AdapterOutcome::failed("no_v2_adapter_succeeded")
    };

    verify_operation_policy(config, authorizer, observed_at, true)?;
    let any_failed = [
        compatibility.status == "failed",
        core.status == "failed",
        developer.status == "failed",
        toolchain.status == "failed",
        context.status == "failed",
        local_ai.status == "failed",
        gaming.status == "failed",
        v2_snapshot.status == "failed",
    ]
    .iter()
    .any(|failed| *failed);

    let any_healthy = [
        compatibility.is_healthy(),
        core.is_healthy(),
        developer.is_healthy(),
        toolchain.is_healthy(),
        context.is_healthy(),
        local_ai.is_healthy(),
        gaming.is_healthy(),
        v2_snapshot.is_healthy(),
    ]
    .iter()
    .any(|healthy| *healthy);

    let overall_status = if any_failed {
        if any_healthy {
            "degraded"
        } else {
            "failed"
        }
    } else {
        "healthy"
    };

    Ok(ReconciliationResult {
        overall_status,
        compatibility,
        core,
        developer,
        toolchain,
        context,
        local_ai,
        gaming,
        v2_snapshot,
        snapshot_path,
        privacy_conflicts: cleanup_report.privacy_conflicts,
    })
}

#[cfg(test)]
fn run_reconciliation_with_core_paths(
    database_path: &Path,
    config: &ObserverConfig,
    observed_at: &str,
    runtime_search_path: Option<&str>,
    core_paths: &CorePaths,
    overrides: ReconcileSourceOverrides<'_>,
) -> Result<ReconciliationResult, ReconcileError> {
    let authorizer =
        CollectionAuthorizer::from_config(config, false).map_err(|_| ReconcileError {
            code: "privacy_consent_required",
        })?;
    run_reconciliation_with_core(
        database_path,
        config,
        observed_at,
        runtime_search_path,
        overrides,
        &authorizer,
        |database_path, observed_at| {
            run_core_scan_with_paths_deferred_snapshot(database_path, observed_at, core_paths)
        },
    )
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

// Adapter result structs retain internal storage cursors. Ordinary summaries
// must not serialize those cursors, even when the adapter itself is authorized.
fn visible_revision_before(database_path: &Path, profiles: &[Profile]) -> Option<i64> {
    if !database_path.exists() {
        Some(0)
    } else {
        visible_v1_revision(database_path, profiles).ok()
    }
}

fn scoped_adapter_metrics(
    mut metrics: Value,
    database_path: &Path,
    profiles: &[Profile],
    before: Option<i64>,
) -> Value {
    metrics["v1_revision_before"] = json!(before);
    metrics["v1_revision_after"] = json!(visible_v1_revision(database_path, profiles).ok());
    metrics["v2_revision"] = json!(visible_v2_revision(database_path, profiles).ok());
    metrics
}

fn core_metrics(result: &CoreScanResult) -> Value {
    json!({
        "collectors": result.collectors,
        "evidence": result.evidence,
        "changes": result.changes,
        "removals": result.removals,
    })
}

fn developer_metrics(result: &DeveloperScanResult) -> Value {
    json!({
        "evidence": result.evidence,
        "changes": result.changes,
        "removals": result.removals,
    })
}

fn toolchain_metrics(result: &ToolchainScanResult) -> Value {
    json!({
        "evidence": result.evidence,
        "changes": result.changes,
        "removals": result.removals,
    })
}

fn local_ai_metrics(result: &LocalAiScanResult) -> Value {
    json!({
        "evidence": result.evidence,
        "changes": result.changes,
        "removals": result.removals,
        "installed_coverage_status": result.installed_coverage_status,
        "installed_reason_code": result.installed_reason_code,
        "running_coverage_status": result.running_coverage_status,
        "running_reason_code": result.running_reason_code,
    })
}

fn context_metrics(result: &ContextScanResult) -> Value {
    json!({
        "evidence": result.evidence,
        "baselines": result.baselines,
        "transitions": result.transitions,
        "coverage_status": result.coverage_status,
        "reason_code": result.reason_code,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconciliation_rejects_invalid_timestamp_before_any_mutation() {
        use crate::config::ProvenanceConfig;
        use tempfile::tempdir;

        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let config = ObserverConfig {
            database_path: database.clone(),
            projects_root: root.path().join("Projects"),
            generated_root: root.path().join("Generated"),
            project_metadata_path: root.path().join("projects.json"),
            provenance: ProvenanceConfig::default(),
            profiles: crate::profile::ALL_PROFILES.to_vec(),
            profile_selection: crate::config::ProfileSelection::Explicit(
                crate::profile::ALL_PROFILES.to_vec(),
            ),
            first_run_notice_acknowledged: true,
            consented_profiles: Some(crate::profile::ALL_PROFILES.to_vec()),
            historical_access_enabled: true,
            config_path: None,
            admitted_source_bytes: None,
            policy_revision: 0,
        };

        let result = run_reconciliation(&database, &config, "not-a-timestamp", Some(""));

        assert_eq!(result.unwrap_err().code, "invalid_observed_at");
        assert!(!database.exists());
    }

    #[test]
    fn adapter_outcome_json_is_bounded_and_reason_coded() {
        let failure = AdapterOutcome::failed("core_v2_scan_failed");
        assert_eq!(failure.to_json()["status"], "failed");
        assert_eq!(failure.to_json()["reason_code"], "core_v2_scan_failed");
        assert!(failure.to_json()["metrics"].is_null());

        let healthy = AdapterOutcome::healthy(json!({"changes": 2}));
        assert_eq!(healthy.to_json()["status"], "healthy");
        assert_eq!(healthy.to_json()["metrics"]["changes"], 2);
        assert!(healthy.to_json()["reason_code"].is_null());
    }

    fn write(path: &Path, value: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, value).unwrap();
    }

    fn core_paths(root: &Path) -> CorePaths {
        CorePaths {
            os_release: root.join("etc/os-release"),
            kernel_release: root.join("proc/sys/kernel/osrelease"),
            boot_id: root.join("proc/sys/kernel/random/boot_id"),
            cpuinfo: root.join("proc/cpuinfo"),
            meminfo: root.join("proc/meminfo"),
            dmi_root: root.join("sys/class/dmi/id"),
            block_root: root.join("sys/block"),
            drm_root: root.join("sys/class/drm"),
            net_root: root.join("sys/class/net"),
            power_root: root.join("sys/class/power_supply"),
            thermal_root: root.join("sys/class/thermal"),
            sound_root: root.join("sys/class/sound"),
            input_root: root.join("sys/class/input"),
            usb_root: root.join("sys/bus/usb/devices"),
            mountinfo: root.join("proc/self/mountinfo"),
            pressure_root: root.join("proc/pressure"),
        }
    }

    fn fake_mise(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, "#!/bin/sh\nprintf '{}\\n'\n").unwrap();
        let mut permissions = std::fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(path, permissions).unwrap();
    }

    fn fake_curl(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, "#!/bin/sh\nprintf '%s\\n' '{\"models\":[]}'\n").unwrap();
        let mut permissions = std::fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(path, permissions).unwrap();
    }

    fn seed_minimal_core(paths: &CorePaths) {
        write(&paths.os_release, "ID=kubuntu\nVERSION_ID=26.04\n");
        write(&paths.kernel_release, "7.0.0-31-generic\n");
        write(&paths.boot_id, "11111111-2222-3333-4444-555555555555\n");
        write(&paths.dmi_root.join("sys_vendor"), "Example Vendor\n");
        write(&paths.cpuinfo, "processor : 0\nmodel name : Example CPU\n");
        write(&paths.meminfo, "MemTotal: 16000000 kB\n");
        std::fs::create_dir_all(&paths.block_root).unwrap();
        std::fs::create_dir_all(&paths.drm_root).unwrap();
        std::fs::create_dir_all(&paths.net_root).unwrap();
        std::fs::create_dir_all(&paths.power_root).unwrap();
        std::fs::create_dir_all(&paths.thermal_root).unwrap();
        std::fs::create_dir_all(&paths.sound_root).unwrap();
        std::fs::create_dir_all(&paths.input_root).unwrap();
        std::fs::create_dir_all(&paths.usb_root).unwrap();
        write(&paths.mountinfo, "");
        std::fs::create_dir_all(&paths.pressure_root).unwrap();
    }

    #[test]
    fn unified_reconciliation_preserves_v1_and_publishes_one_final_v2_surface() {
        use crate::config::ProvenanceConfig;
        use serde_json::Value;
        use tempfile::tempdir;

        let root = tempdir().unwrap();
        let projects = root.path().join("Projects");
        let project = projects.join("demo");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("Dockerfile"), "FROM rust:latest\n").unwrap();

        let database = root.path().join("state/statememory.db");
        let config = ObserverConfig {
            database_path: database.clone(),
            projects_root: projects,
            generated_root: root.path().join("Generated"),
            project_metadata_path: root.path().join("projects.json"),
            provenance: ProvenanceConfig {
                nvm_enabled: false,
                uv_enabled: false,
                rustup_enabled: false,
                project_environments_enabled: false,
                project_descriptors: false,
                ..ProvenanceConfig::default()
            },
            profiles: crate::profile::ALL_PROFILES.to_vec(),
            profile_selection: crate::config::ProfileSelection::Explicit(
                crate::profile::ALL_PROFILES.to_vec(),
            ),
            first_run_notice_acknowledged: true,
            consented_profiles: Some(crate::profile::ALL_PROFILES.to_vec()),
            historical_access_enabled: true,
            config_path: None,
            admitted_source_bytes: None,
            policy_revision: 0,
        };
        let paths = core_paths(root.path());
        seed_minimal_core(&paths);

        let mise = root.path().join("mise");
        fake_mise(&mise);
        let curl = root.path().join("curl");
        fake_curl(&curl);

        let result = run_reconciliation_with_core_paths(
            &database,
            &config,
            "2026-09-21T20:00:00Z",
            Some(""),
            &paths,
            ReconcileSourceOverrides {
                mise_executable: Some(&mise),
                context_snapshot_path: None,
                curl_executable: Some(&curl),
            },
        )
        .unwrap();

        assert_eq!(result.overall_status, "healthy");
        assert!(result.compatibility.is_healthy());
        assert!(result.core.is_healthy());
        assert!(result.developer.is_healthy());
        assert!(result.toolchain.is_healthy());
        assert!(result.context.is_healthy());
        assert!(result.local_ai.is_healthy());
        assert!(result.gaming.is_healthy());
        assert!(result.v2_snapshot.is_healthy());

        let v1_path = database.parent().unwrap().join("export/current-v1.json");
        let v2_path = database.parent().unwrap().join("export/current-v2.json");
        assert!(v1_path.exists());
        assert!(v2_path.exists());

        let v2: Value = serde_json::from_slice(&std::fs::read(v2_path).unwrap()).unwrap();
        assert_eq!(v2["protocol"], "logiclab-statememory-v2");
        assert!(v2["states"]["core-os"].is_array());
        assert!(v2["states"]["developer-descriptors"].is_array());
        assert_eq!(
            v2["profiles"],
            json!(["ai", "core", "developer", "gaming", "personal-desktop"])
        );
        assert_eq!(
            v2["coverage"]["ai-ollama-installed"]["coverage_status"],
            "healthy"
        );
        assert_eq!(
            v2["coverage"]["ai-ollama-running"]["coverage_status"],
            "healthy"
        );
    }

    #[test]
    fn reconciliation_json_names_independent_adapter_boundaries() {
        let result = ReconciliationResult {
            overall_status: "degraded",
            compatibility: AdapterOutcome::healthy(json!({"projects": 1})),
            core: AdapterOutcome::failed("core_v2_scan_failed"),
            developer: AdapterOutcome::healthy(json!({"evidence": 1})),
            toolchain: AdapterOutcome::healthy(json!({"evidence": 2})),
            context: AdapterOutcome::healthy(json!({"evidence": 1})),
            local_ai: AdapterOutcome::healthy(json!({"evidence": 0})),
            gaming: AdapterOutcome::healthy(json!({"evidence": 1})),
            v2_snapshot: AdapterOutcome::healthy(json!({"v2_revision": 4})),
            snapshot_path: PathBuf::from("/tmp/current-v2.json"),
            privacy_conflicts: Vec::new(),
        };

        let value = result.to_json();
        assert_eq!(value["overall_status"], "degraded");
        assert_eq!(value["adapters"]["compatibility-v1"]["status"], "healthy");
        assert_eq!(value["adapters"]["core-v2"]["status"], "failed");
        assert_eq!(value["adapters"]["developer-v2"]["status"], "healthy");
        assert_eq!(value["adapters"]["toolchain-v2"]["status"], "healthy");
        assert_eq!(value["adapters"]["context-v2"]["status"], "healthy");
        assert_eq!(value["adapters"]["local-ai-v2"]["status"], "healthy");
        assert_eq!(value["adapters"]["gaming-v2"]["status"], "healthy");
        assert_eq!(value["adapters"]["snapshot-v2"]["status"], "healthy");
        assert_eq!(value["authority"], "observation-only");
    }

    #[test]
    fn disabled_profiles_prevent_adapter_execution_pre_collection() {
        use crate::config::ProvenanceConfig;
        use crate::profile::Profile;
        use tempfile::tempdir;

        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let config = ObserverConfig {
            database_path: database.clone(),
            projects_root: root.path().join("Projects"),
            generated_root: root.path().join("Generated"),
            project_metadata_path: root.path().join("projects.json"),
            provenance: ProvenanceConfig::default(),
            // Only Core profile is enabled!
            profiles: vec![Profile::Core],
            profile_selection: crate::config::ProfileSelection::Explicit(vec![Profile::Core]),
            first_run_notice_acknowledged: true,
            consented_profiles: Some(vec![Profile::Core]),
            historical_access_enabled: true,
            config_path: None,
            admitted_source_bytes: None,
            policy_revision: 0,
        };
        let paths = core_paths(root.path());
        seed_minimal_core(&paths);

        // Hidden predecessors must not affect ordinary adapter revision fields.
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();
        crate::storage::record_event(
            &database,
            crate::storage::NewEvent {
                occurred_at: "2026-11-25T04:00:00Z",
                recorded_at: "2026-11-25T04:00:00Z",
                event_type: "project_discovered",
                category: "project",
                subject: "synthetic-hidden-project",
                source: "statememory",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: None,
                details: None,
                event_key: None,
            },
        )
        .unwrap();
        crate::v2_storage::record_v2_event(
            &database,
            crate::v2_storage::NewV2Event {
                occurred_at: "2026-11-25T04:00:00Z",
                recorded_at: "2026-11-25T04:00:00Z",
                event_type: "developer_descriptors_discovered",
                category: "developer",
                subject: "synthetic-hidden-project",
                source: "statememory-v2-developer",
                confidence: "direct",
                before_state: None,
                after_state: None,
                details: None,
            },
        )
        .unwrap();

        let result = run_reconciliation_with_core_paths(
            &database,
            &config,
            "2026-11-26T04:00:00Z",
            None,
            &paths,
            ReconcileSourceOverrides::default(),
        )
        .unwrap();

        // Core ran
        assert!(result.core.is_healthy());
        let metrics = result.core.metrics.as_ref().unwrap();
        assert_eq!(metrics["v1_revision_before"], 0);
        assert_eq!(metrics["v1_revision_after"], 0);
        assert_eq!(
            metrics["v2_revision"],
            json!(visible_v2_revision(&database, &[Profile::Core]).unwrap())
        );
        assert!(
            crate::v2_storage::v2_current_revision(&database).unwrap()
                > metrics["v2_revision"].as_i64().unwrap()
        );

        // Developer, toolchain, context, local_ai, gaming were PRE-COLLECTION FILTERED and disabled!
        assert!(result.developer.is_disabled());
        assert_eq!(result.developer.reason_code, Some("profile_disabled"));
        assert!(result.toolchain.is_disabled());
        assert_eq!(result.toolchain.reason_code, Some("profile_disabled"));
        assert!(result.context.is_disabled());
        assert_eq!(result.context.reason_code, Some("profile_disabled"));
        assert!(result.local_ai.is_disabled());
        assert_eq!(result.local_ai.reason_code, Some("profile_disabled"));
        assert!(result.gaming.is_disabled());
        assert_eq!(result.gaming.reason_code, Some("profile_disabled"));
        // Overall status is healthy because no adapter failed
        assert_eq!(result.overall_status, "healthy");
    }
}
