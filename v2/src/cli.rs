use crate::apt_history::parse_apt_history;
use crate::apt_logs::{discover_apt_history_logs, read_apt_history_files};
use crate::authorization::{
    AuthorizationError, CollectionAuthorizer, CollectorId, SharedPolicyState,
};
use crate::bear_views::render_bear_views_safely;
use crate::checkpoints::{
    compare_project_to_latest_checkpoint, latest_project_checkpoint, record_project_checkpoint,
    CheckpointError, CheckpointSuccessSource, ProjectCheckpoint, ProjectCheckpointDiff,
    ProjectCheckpointRequest,
};
use crate::collectors::context::default_context_snapshot_path;
use crate::collectors::core::{collect_core_preview_guarded, preview_to_json, CorePaths};
use crate::config::{
    config_history_start, default_database_path, expand_user_path, load_observer_config,
    ConfigError, ObserverConfig,
};
use crate::context_scan::{
    preview_context_scan, run_context_scan_deferred_snapshot, ContextScanError,
};
use crate::core_scan::{run_core_scan_deferred_snapshot, CoreScanError};
use crate::correlation::{
    diagnose_project_since_checkpoint_with_window_scoped,
    diagnose_project_since_known_good_with_window_scoped, diagnostic_report_to_json,
    CorrelationError, MAX_PRE_FAILURE_WINDOW_MINUTES,
};
use crate::developer_scan::{
    preview_developer_scan_rooted_guarded, run_developer_scan_rooted_guarded, DeveloperScanError,
};
use crate::historical_access::{
    inspect_historical_evidence, HistoricalAccessError, HistoricalAccessRequest, HistoricalScope,
    HistoricalSurface,
};
use crate::history::summary_to_json;
use crate::importer::{import_event_candidates, ImportError};
use crate::incidents::{
    incident_index_to_json, list_project_incidents, IncidentError, DEFAULT_INCIDENT_LIMIT,
    MAX_INCIDENT_LIMIT,
};
use crate::install::{
    check_environment, install_statememory, manage_service, privacy_info, rollback_statememory,
    setup_statememory, uninstall_statememory, InstallError, InstallOptions, PreflightOptions,
    ServiceAction, ServiceOptions, SetupOptions, UninstallOptions,
};
use crate::local_ai_scan::preview_local_ai_scan;
use crate::project_metadata::load_project_metadata;
use crate::project_outcome::{
    record_project_outcome, ProjectOutcomeError, ProjectOutcomeKind, ProjectOutcomeRequest,
    ProjectOutcomeStatus,
};
use crate::reconcile::run_reconciliation_with_overrides_authorized;
use crate::resident_service::ResidentServiceError;
use crate::scan::{preview_scan_with_authorizer, run_scan_with_authorizer, ScanError};
use crate::storage::{initialize_database, StorageError};
use crate::systemd::{
    default_unit_dir, install_user_units_with_config, SystemdError, OBSERVER_SERVICE_NAME,
    SCAN_TIMER_NAME,
};
use crate::toolchain_scan::{run_toolchain_scan_deferred_snapshot, ToolchainScanError};
use crate::v2_history::v2_history_summary_to_json;
use crate::v2_protocol::validate_v2_timestamp_text;
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

#[derive(Debug)]
pub enum CliError {
    Usage(String),
    Authorization(AuthorizationError),
    Config(ConfigError),
    Storage(StorageError),
    Scan(ScanError),
    CoreScan(CoreScanError),
    DeveloperScan(DeveloperScanError),
    ToolchainScan(ToolchainScanError),
    ContextScan(ContextScanError),
    Checkpoint(CheckpointError),
    Correlation(CorrelationError),
    ProjectOutcome(ProjectOutcomeError),
    Incident(IncidentError),
    Import(ImportError),
    HistoricalAccess(HistoricalAccessError),
    Resident(ResidentServiceError),
    Systemd(SystemdError),
    Install(InstallError),
    Io(std::io::Error),
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) => formatter.write_str(message),
            Self::Authorization(error) => write!(formatter, "{error}"),
            Self::Config(error) => write!(formatter, "{error}"),
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Scan(error) => write!(formatter, "{error}"),
            Self::CoreScan(error) => write!(formatter, "{error}"),
            Self::DeveloperScan(error) => write!(formatter, "{error}"),
            Self::ToolchainScan(error) => write!(formatter, "{error}"),
            Self::ContextScan(error) => write!(formatter, "{error}"),
            Self::Checkpoint(error) => write!(formatter, "{error}"),
            Self::Correlation(error) => write!(formatter, "{error}"),
            Self::ProjectOutcome(error) => write!(formatter, "{error}"),
            Self::Incident(error) => write!(formatter, "{error}"),
            Self::Import(error) => write!(formatter, "{error}"),
            Self::HistoricalAccess(error) => write!(formatter, "{error}"),
            Self::Resident(error) => write!(formatter, "{error}"),
            Self::Systemd(error) => write!(formatter, "{error}"),
            Self::Install(error) => write!(formatter, "{error}"),
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for CliError {}

impl From<AuthorizationError> for CliError {
    fn from(value: AuthorizationError) -> Self {
        Self::Authorization(value)
    }
}

impl From<ConfigError> for CliError {
    fn from(value: ConfigError) -> Self {
        Self::Config(value)
    }
}

impl From<StorageError> for CliError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<ScanError> for CliError {
    fn from(value: ScanError) -> Self {
        Self::Scan(value)
    }
}

impl From<CoreScanError> for CliError {
    fn from(value: CoreScanError) -> Self {
        Self::CoreScan(value)
    }
}

impl From<DeveloperScanError> for CliError {
    fn from(value: DeveloperScanError) -> Self {
        Self::DeveloperScan(value)
    }
}

impl From<ToolchainScanError> for CliError {
    fn from(value: ToolchainScanError) -> Self {
        Self::ToolchainScan(value)
    }
}

impl From<ContextScanError> for CliError {
    fn from(value: ContextScanError) -> Self {
        Self::ContextScan(value)
    }
}

impl From<CheckpointError> for CliError {
    fn from(value: CheckpointError) -> Self {
        Self::Checkpoint(value)
    }
}

impl From<CorrelationError> for CliError {
    fn from(value: CorrelationError) -> Self {
        Self::Correlation(value)
    }
}

impl From<ProjectOutcomeError> for CliError {
    fn from(value: ProjectOutcomeError) -> Self {
        Self::ProjectOutcome(value)
    }
}

impl From<IncidentError> for CliError {
    fn from(value: IncidentError) -> Self {
        Self::Incident(value)
    }
}

impl From<ImportError> for CliError {
    fn from(value: ImportError) -> Self {
        Self::Import(value)
    }
}

impl From<HistoricalAccessError> for CliError {
    fn from(value: HistoricalAccessError) -> Self {
        Self::HistoricalAccess(value)
    }
}

impl From<ResidentServiceError> for CliError {
    fn from(value: ResidentServiceError) -> Self {
        Self::Resident(value)
    }
}

impl From<SystemdError> for CliError {
    fn from(value: SystemdError) -> Self {
        Self::Systemd(value)
    }
}

impl From<InstallError> for CliError {
    fn from(value: InstallError) -> Self {
        Self::Install(value)
    }
}

impl From<std::io::Error> for CliError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandOutput {
    pub value: Value,
    pub rendered_text: Option<String>,
}

impl CommandOutput {
    pub fn json(value: Value) -> Self {
        Self {
            value,
            rendered_text: None,
        }
    }

    pub fn formatted(command: &str, value: Value, format: crate::cli_format::OutputFormat) -> Self {
        let rendered_text = match format {
            crate::cli_format::OutputFormat::Json => None,
            crate::cli_format::OutputFormat::Text => {
                Some(crate::cli_format::render_command_text(command, &value))
            }
        };
        Self {
            value,
            rendered_text,
        }
    }
}

pub fn execute(args: &[String]) -> Result<CommandOutput, CliError> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(CliError::Usage(usage()));
    };

    match command {
        "scan" => execute_scan(&args[1..]),
        "reconcile" => execute_reconcile(&args[1..]),
        "reconstruct-apt" => execute_reconstruct_apt(&args[1..]),
        "observe" => execute_observe(&args[1..]),
        "preflight" => execute_preflight(&args[1..]),
        "privacy" => execute_privacy(&args[1..]),
        "install" => execute_install(&args[1..]),
        "setup" => execute_setup(&args[1..]),
        "service" => execute_service(&args[1..]),
        "rollback" => execute_rollback(&args[1..]),
        "uninstall" => execute_uninstall(&args[1..]),
        "history" => execute_history(&args[1..]),
        "v2-history" => execute_v2_history(&args[1..]),
        "historical-inspect" => execute_historical_inspect(&args[1..]),
        "computer-map" => execute_computer_map(&args[1..]),
        "evidence-preview" => execute_evidence_preview(&args[1..]),
        "ai-context" => execute_ai_context(&args[1..]),
        "core-preview" => execute_core_preview(&args[1..]),
        "core-scan" => execute_core_scan(&args[1..]),
        "developer-preview" => execute_developer_preview(&args[1..]),
        "developer-scan" => execute_developer_scan(&args[1..]),
        "toolchain-preview" => execute_toolchain_preview(&args[1..]),
        "toolchain-scan" => execute_toolchain_scan(&args[1..]),
        "context-preview" => execute_context_preview(&args[1..]),
        "context-scan" => execute_context_scan(&args[1..]),
        "project-checkpoint" => execute_project_checkpoint(&args[1..]),
        "project-outcome" => execute_project_outcome(&args[1..]),
        "project-incidents" => execute_project_incidents(&args[1..]),
        "project-diagnose" => execute_project_diagnose(&args[1..]),
        "systemd-install" => execute_systemd_install(&args[1..]),
        "vault-verify" => execute_vault_verify(&args[1..]),
        "vault-init" | "init" => execute_vault_init(&args[1..]),
        "version" | "--version" | "-v" => execute_version(&args[1..]),
        "status" => execute_status(&args[1..]),
        "doctor" => execute_doctor(&args[1..]),
        "inventory" => execute_inventory(&args[1..]),
        "backup" => execute_backup(&args[1..]),
        "restore" => execute_restore(&args[1..]),
        "pause" => execute_pause(&args[1..]),
        "resume" => execute_resume(&args[1..]),
        "purge" => execute_purge(&args[1..]),
        "help" | "--help" | "-h" => Ok(CommandOutput::json(json!({"help": usage()}))),
        other => Err(CliError::Usage(format!(
            "unsupported StateMemory V2 command: {other}\n{}",
            usage()
        ))),
    }
}

fn parse_cli_profiles(raw: &str) -> Result<Vec<crate::profile::Profile>, CliError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut list = Vec::new();
    for part in trimmed.split(',') {
        let token = part.trim();
        let parsed = crate::profile::Profile::parse(token)
            .ok_or_else(|| CliError::Usage(format!("unknown profile: '{token}'")))?;
        if !list.contains(&parsed) {
            list.push(parsed);
        }
    }
    Ok(list)
}

fn apply_cli_profile_override(
    config: &mut ObserverConfig,
    raw: Option<&str>,
) -> Result<(), CliError> {
    if let Some(prof_str) = raw {
        config.set_explicit_profiles(parse_cli_profiles(prof_str)?);
    }
    Ok(())
}

fn authorize_direct_collector(
    options: &ParsedOptions,
    database_override: Option<&Path>,
    collector: CollectorId,
) -> Result<(ObserverConfig, CollectionAuthorizer), CliError> {
    let config_path = options.one_path("--config");
    let mut config =
        load_observer_config(config_path.as_deref(), database_override, None, None, None)?;
    apply_cli_profile_override(&mut config, options.one("--profile"))?;
    crate::config::check_first_run_privacy_notice(&config);
    let authorizer =
        CollectionAuthorizer::from_config(&config, options.flag("--acknowledge-privacy"))?;
    authorizer.authorize(collector)?;
    Ok((config, authorizer))
}

/// Ordinary query filters may narrow configured visibility, never expand it.
/// Explicit historical inspection is a separate access mode.
fn ordinary_query_profiles(
    config: &ObserverConfig,
    raw: Option<&str>,
) -> Result<Vec<crate::profile::Profile>, CliError> {
    let requested = match raw {
        Some(raw) => parse_cli_profiles(raw)?,
        None => return Ok(config.profiles.clone()),
    };
    if requested
        .iter()
        .any(|profile| !config.profiles.contains(profile))
    {
        return Err(CliError::Usage(
            "ordinary query cannot expand configured profiles".to_owned(),
        ));
    }
    Ok(requested)
}

fn authorize_ordinary_query(
    config: &ObserverConfig,
    raw: Option<&str>,
) -> Result<CollectionAuthorizer, CliError> {
    if config.admitted_source_bytes.is_none() {
        return Err(CliError::Usage(
            "ordinary evidence requires an existing configuration".to_owned(),
        ));
    }
    let mut scoped = config.clone();
    scoped.set_explicit_profiles(ordinary_query_profiles(config, raw)?);
    CollectionAuthorizer::from_config(&scoped, false)
        .map_err(|_| CliError::Usage("ordinary evidence policy admission denied".to_owned()))
}

fn parse_output_format(
    options: &ParsedOptions,
) -> Result<crate::cli_format::OutputFormat, CliError> {
    match options.one("--format") {
        Some(raw) => crate::cli_format::OutputFormat::parse(raw).map_err(CliError::Usage),
        None => Ok(crate::cli_format::OutputFormat::Json),
    }
}

fn parse_collection_limit(raw: &str) -> Result<usize, CliError> {
    let limit = raw.parse::<usize>().map_err(|_| {
        CliError::Usage("--limit must be a positive integer between 1 and 500".to_owned())
    })?;
    if limit == 0 || limit > crate::computer_map::MAX_COLLECTION_LIMIT {
        return Err(CliError::Usage(format!(
            "--limit must be between 1 and {}",
            crate::computer_map::MAX_COLLECTION_LIMIT
        )));
    }
    Ok(limit)
}

fn parse_timeline_limit(raw: &str) -> Result<usize, CliError> {
    let limit = raw.parse::<usize>().map_err(|_| {
        CliError::Usage("--limit must be a positive integer between 1 and 200".to_owned())
    })?;
    if limit == 0 || limit > crate::timeline::MAX_TIMELINE_LIMIT {
        return Err(CliError::Usage(format!(
            "--limit must be between 1 and {}",
            crate::timeline::MAX_TIMELINE_LIMIT
        )));
    }
    Ok(limit)
}

fn finalize_ordinary_query_with_format(
    command: &str,
    value: Value,
    authorizer: &CollectionAuthorizer,
    format: crate::cli_format::OutputFormat,
) -> Result<CommandOutput, CliError> {
    authorizer.verify_current()?;
    Ok(CommandOutput::formatted(command, value, format))
}

fn admit_historical_query(config: &ObserverConfig, raw: Option<&str>) -> Result<(), CliError> {
    if raw.is_some() {
        return Err(CliError::Usage(
            "historical all-scope flag cannot be combined with --profile; use historical-inspect --scope".to_owned(),
        ));
    }
    if !config.historical_access_enabled {
        return Err(HistoricalAccessError::PolicyDisabled.into());
    }
    crate::authorization::verify_config_source(config)?;
    Ok(())
}

fn authorize_project_query(
    options: &ParsedOptions,
    database_override: Option<&Path>,
) -> Result<(ObserverConfig, CollectionAuthorizer), CliError> {
    let config_path = options.one_path("--config");
    let mut config =
        load_observer_config(config_path.as_deref(), database_override, None, None, None)?;
    if let Some(raw) = options.one("--profile") {
        let requested = parse_cli_profiles(raw)?;
        if requested
            .iter()
            .any(|profile| !config.profiles.contains(profile))
        {
            return Err(CliError::Usage(
                "ordinary project query cannot expand configured profiles".to_owned(),
            ));
        }
        config.set_explicit_profiles(requested);
    }
    if !config
        .profiles
        .contains(&crate::profile::Profile::Developer)
    {
        return Err(CliError::Authorization(
            AuthorizationError::ProfileDisabled {
                collector: "project-query",
                required_profiles: vec![crate::profile::Profile::Developer],
            },
        ));
    }
    let authorizer = CollectionAuthorizer::from_config(&config, false)?;
    Ok((config, authorizer))
}

fn execute_ai_context(args: &[String]) -> Result<CommandOutput, CliError> {
    let denied = || CliError::Usage("ai-context request or export authorization denied".into());
    let options = parse_options(
        args,
        &[
            "--config",
            "--project",
            "--profile",
            "--budget-bytes",
            "--format",
        ],
        &[],
        &["--authorize-export"],
    )
    .map_err(|_| denied())?;
    if !options.flag("--authorize-export") {
        return Err(denied());
    }
    let project = options.one("--project").ok_or_else(denied)?;
    if project.is_empty()
        || project.len() > 256
        || crate::v2_protocol::validate_v2_subject_text(project).is_err()
    {
        return Err(denied());
    }
    let budget = match options.one("--budget-bytes") {
        Some(n) => n.parse::<usize>().map_err(|_| denied())?,
        None => crate::ai_context::DEFAULT_BUDGET,
    };
    if !(crate::ai_context::MIN_BUDGET..=crate::ai_context::MAX_BUDGET).contains(&budget) {
        return Err(denied());
    }
    let prompt_safe = match options.one("--format") {
        None | Some("json") => false,
        Some("prompt-safe") => true,
        _ => return Err(denied()),
    };
    let path = options
        .one_path("--config")
        .unwrap_or_else(crate::config::default_config_path);
    crate::config::assert_dev_isolation(&path).map_err(|_| denied())?;
    let config = load_observer_config(Some(&path), None, None, None, None).map_err(|_| denied())?;
    let requested = match options.one("--profile") {
        Some(raw) => ordinary_query_profiles(&config, Some(raw)).map_err(|_| denied())?,
        None => config
            .profiles
            .iter()
            .copied()
            .filter(|p| {
                matches!(
                    p,
                    crate::profile::Profile::Core | crate::profile::Profile::Developer
                )
            })
            .collect(),
    };
    if !requested.contains(&crate::profile::Profile::Developer)
        || requested.iter().any(|p| {
            !matches!(
                p,
                crate::profile::Profile::Core | crate::profile::Profile::Developer
            )
        })
    {
        return Err(denied());
    }
    let scope = requested
        .iter()
        .map(|p| p.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let authorizer = authorize_ordinary_query(&config, Some(&scope)).map_err(|_| denied())?;
    authorizer.verify_current().map_err(|_| denied())?;
    let (value, encoded) = crate::ai_context::build(
        &config.database_path,
        project,
        authorizer.authorized_profiles(),
        budget,
        prompt_safe,
    )
    .map_err(|_| CliError::Usage("ai-context evidence read or encoding unavailable".into()))?;
    // Explicit invocation export admission remains local to this command. Final
    // policy revalidation follows budget fitting/encoding and precedes stdout.
    authorizer.verify_current().map_err(|_| denied())?;
    Ok(CommandOutput {
        value,
        rendered_text: Some(encoded),
    })
}

fn execute_evidence_preview(args: &[String]) -> Result<CommandOutput, CliError> {
    // The query is deliberately bound to the database selected by its policy.
    // No database override, consent acknowledgement, historical mode or writes.
    let options = parse_options(args, &["--config", "--profile"], &[], &[])?;
    let config_path = options
        .one_path("--config")
        .unwrap_or_else(crate::config::default_config_path);
    crate::config::assert_dev_isolation(&config_path)?;
    let mut config =
        load_observer_config(Some(&config_path), None, None, None, None).map_err(|_| {
            CliError::Usage("evidence-preview configuration unavailable or invalid".to_owned())
        })?;
    if config.admitted_source_bytes.is_none() {
        return Err(CliError::Usage(
            "evidence-preview requires an existing configuration".to_owned(),
        ));
    }
    let profiles = ordinary_query_profiles(&config, options.one("--profile"))?;
    config.set_explicit_profiles(profiles);
    let authorizer = CollectionAuthorizer::from_config(&config, false)
        .map_err(|_| CliError::Usage("evidence-preview policy admission denied".to_owned()))?;
    authorizer.verify_current()?;
    let mut records = crate::v2_storage::read_scoped_v2_evidence(
        &config.database_path,
        authorizer.authorized_profiles(),
    )
    .map_err(|_| CliError::Usage("evidence-preview database read rejected".to_owned()))?;
    // Existing evidence schema admits typed Developer structural state payloads,
    // but its root is exact. Project V1 relationships into that existing record
    // envelope without adding a new root field or persisting a second authority.
    for relationship in crate::collectors::git_relationships::scoped_records(
        &config.database_path,
        authorizer.authorized_profiles(),
    )? {
        records.states.push(crate::v2_storage::V2StateRecord {
            state_type: "developer-project-relationships".into(),
            subject: relationship["subject"].as_str().unwrap_or_default().into(),
            observed_at: relationship["observed_at"]
                .as_str()
                .unwrap_or_default()
                .into(),
            state: relationship["relationships"].clone(),
            first_observed_at: None,
            last_changed_at: None,
            last_verified_at: None,
            attribution: crate::attribution::classify_v2_state("developer-project-relationships"),
        });
    }
    let now: DateTime<Utc> = SystemTime::now().into();
    let generated_at = now.to_rfc3339_opts(SecondsFormat::AutoSi, true);
    let value = crate::evidence_protocol::build_evidence_preview(
        records,
        authorizer.authorized_profiles(),
        &generated_at,
    )
    .map_err(|_| CliError::Usage("evidence-preview evidence validation rejected".into()))?;
    finalize_evidence_preview(value, &authorizer)
}

fn finalize_evidence_preview(
    value: Value,
    authorizer: &CollectionAuthorizer,
) -> Result<CommandOutput, CliError> {
    // The existing binary prints compact JSON followed by a newline. The
    // protocol builder already bounds compact JSON; reserve framing as well.
    let bytes = serde_json::to_vec(&value)
        .map_err(|_| CliError::Usage("evidence-preview encoding rejected".to_owned()))?;
    if bytes.len() >= crate::evidence_protocol::MAX_EVIDENCE_BYTES {
        return Err(CliError::Usage(
            "evidence-preview output limit exceeded".to_owned(),
        ));
    }
    // Final recognized-policy boundary before returning output to main.
    // An uncooperative external editor can still race the final stdout write.
    authorizer.verify_current()?;
    Ok(CommandOutput::json(value))
}

#[cfg(test)]
mod evidence_preview_policy_tests {
    use super::*;

    #[test]
    fn evidence_preview_final_boundary_rejects_changed_policy() {
        let root = tempfile::tempdir().unwrap();
        let config_path = root.path().join("config.json");
        let mut policy = json!({
            "database_path": root.path().join("state.db"),
            "generated_root": root.path().join("Generated"),
            "profiles": ["core"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core"],
        });
        fs::write(&config_path, policy.to_string()).unwrap();
        let config = load_observer_config(Some(&config_path), None, None, None, None).unwrap();
        let authorizer = CollectionAuthorizer::from_config(&config, false).unwrap();
        let value = crate::evidence_protocol::build_evidence_preview(
            crate::v2_storage::V2EvidenceRecords {
                states: vec![],
                coverage: vec![],
            },
            authorizer.authorized_profiles(),
            "2026-09-20T20:00:00Z",
        )
        .unwrap();
        assert!(finalize_evidence_preview(value.clone(), &authorizer).is_ok());
        policy["profiles"] = json!([]);
        fs::write(&config_path, policy.to_string()).unwrap();
        assert!(matches!(
            finalize_evidence_preview(value, &authorizer),
            Err(CliError::Authorization(_))
        ));
    }
}

fn execute_computer_map(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--database", "--config", "--profile", "--limit", "--format"],
        &["--domain"],
        &["--include-historical-disabled"],
    )?;
    let format = parse_output_format(&options)?;
    let domains = options
        .many("--domain")
        .map(crate::computer_map::parse_domains)
        .transpose()
        .map_err(CliError::Usage)?;
    let limit_per_collection = options
        .one("--limit")
        .map(parse_collection_limit)
        .transpose()?;
    let db_override = options.one_path("--database");
    let config_path = options.one_path("--config");
    let cfg = load_observer_config(
        config_path.as_deref(),
        db_override.as_deref(),
        None,
        None,
        None,
    )
    .map_err(|_| {
        CliError::Usage("evidence query configuration unavailable or invalid".to_owned())
    })?;
    let database = cfg.database_path.clone();

    if options.flag("--include-historical-disabled") {
        admit_historical_query(&cfg, options.one("--profile"))?;
        let mut value = crate::computer_map::build_computer_map_with_options(
            &database,
            &crate::computer_map::ComputerMapOptions {
                domains,
                limit_per_collection,
                profiles: None,
            },
        )?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "access_mode".to_owned(),
                Value::String("explicit_historical".to_owned()),
            );
            obj.insert("retained_historical_evidence".to_owned(), Value::Bool(true));
            obj.insert("requested_scope".to_owned(), json!({ "kind": "all" }));
        }
        crate::authorization::verify_config_source(&cfg)?;
        return Ok(CommandOutput::formatted("computer-map", value, format));
    }

    let authorizer = authorize_ordinary_query(&cfg, options.one("--profile"))?;
    let map_options = crate::computer_map::ComputerMapOptions {
        domains,
        limit_per_collection,
        profiles: Some(authorizer.authorized_profiles().to_vec()),
    };

    let value = crate::computer_map::build_computer_map_with_options(&database, &map_options)
        .map_err(|_| CliError::Usage("computer-map evidence read rejected".to_owned()))?;
    finalize_ordinary_query_with_format("computer-map", value, &authorizer, format)
}

fn execute_historical_inspect(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--database",
            "--scope",
            "--surface",
            "--limit",
            "--audit-log",
        ],
        &[],
        &["--unresolved", "--all", "--historical"],
    )?;
    let config_path = options.one_path("--config");
    let db_override = options.one_path("--database");
    let config = load_observer_config(
        config_path.as_deref(),
        db_override.as_deref(),
        None,
        None,
        None,
    )
    .map_err(|_| {
        CliError::Usage("evidence query configuration unavailable or invalid".to_owned())
    })?;
    let scope = if options.flag("--all") {
        if options.one("--scope").is_some() || options.flag("--unresolved") {
            return Err(CliError::Usage(
                "--all cannot be combined with --scope or --unresolved".to_owned(),
            ));
        }
        HistoricalScope::All
    } else if options.flag("--unresolved") {
        if options.one("--scope").is_some() {
            return Err(CliError::Usage(
                "--unresolved cannot be combined with --scope".to_owned(),
            ));
        }
        HistoricalScope::Unresolved
    } else if let Some(raw_scope) = options.one("--scope") {
        let parsed = parse_cli_profiles(raw_scope)?;
        if parsed.is_empty() {
            return Err(CliError::Usage(
                "--scope requires at least one profile name".to_owned(),
            ));
        }
        HistoricalScope::Profiles(parsed)
    } else {
        return Err(CliError::Usage(
            "historical-inspect requires one of --scope LIST, --unresolved, or --all".to_owned(),
        ));
    };

    let surface = match options.one("--surface") {
        Some(raw) => HistoricalSurface::parse(raw)
            .ok_or_else(|| CliError::Usage(format!("unknown --surface: '{raw}'")))?,
        None => HistoricalSurface::Summary,
    };
    let limit = match options.one("--limit") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| CliError::Usage("--limit must be a non-negative integer".to_owned()))?,
        None => 50,
    };
    let audit_log = options.one_path("--audit-log");
    crate::authorization::verify_config_source(&config)?;
    let value = inspect_historical_evidence(&HistoricalAccessRequest {
        config: &config,
        scope,
        surface,
        limit,
        audit_log_path: audit_log.as_deref(),
    })?;
    crate::authorization::verify_config_source(&config)?;
    Ok(CommandOutput::json(value))
}

fn execute_developer_preview(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--config", "--database", "--profile"],
        &[],
        &["--acknowledge-privacy"],
    )?;
    let db_override = options.one_path("--database");
    let (config, authorizer) = authorize_direct_collector(
        &options,
        db_override.as_deref(),
        CollectorId::DeveloperDescriptorsV2,
    )?;
    let result = preview_developer_scan_rooted_guarded(
        &config.database_path,
        &config.projects_root,
        || authorizer.verify_current().is_ok(),
    )?;
    finalize_direct_preview(
        &options,
        &config,
        &authorizer,
        json!({
            "authority": "observation-only",
            "persisted": false,
            "profile": "developer",
            "collector": crate::collectors::developer::developer_preview_to_json(&result),
            "project_relationships": crate::collectors::git_relationships::scoped_records(&config.database_path, authorizer.authorized_profiles())?,
        }),
    )
}

fn finalize_direct_preview(
    options: &ParsedOptions,
    config: &ObserverConfig,
    authorizer: &CollectionAuthorizer,
    value: Value,
) -> Result<CommandOutput, CliError> {
    verify_direct_publication_policy(
        config,
        authorizer,
        options.flag("--acknowledge-privacy"),
        options.one("--profile"),
        false,
    )?;
    Ok(CommandOutput::json(value))
}

fn verify_direct_publication_policy(
    config: &ObserverConfig,
    authorizer: &CollectionAuthorizer,
    acknowledged: bool,
    profile_override: Option<&str>,
    refresh_on_change: bool,
) -> Result<(), CliError> {
    let source_unchanged = authorizer.source_config_unchanged();
    let mut reloaded = load_observer_config(
        config.config_path.as_deref(),
        Some(&config.database_path),
        Some(&config.projects_root),
        Some(&config.generated_root),
        Some(&config.project_metadata_path),
    );
    if source_unchanged {
        if let Ok(ref mut cfg) = reloaded {
            apply_cli_profile_override(cfg, profile_override)?;
        }
    }
    let valid = source_unchanged
        && reloaded.as_ref().is_ok_and(|cfg| {
            authorizer
                .verify_policy_revision(cfg.policy_revision)
                .is_ok()
                && CollectionAuthorizer::from_config(cfg, acknowledged).is_ok()
        });
    if valid && authorizer.source_config_unchanged() {
        return Ok(());
    }
    // A preview/dry-run must reject revocation without persisting anything.
    if !refresh_on_change {
        return Err(CliError::Usage("collection_policy_changed".to_owned()));
    }
    let mut effective = reloaded.unwrap_or_else(|_| config.clone());
    if CollectionAuthorizer::from_config(&effective, acknowledged).is_err()
        || effective.policy_revision == config.policy_revision
    {
        effective.profiles.clear();
        effective.profile_selection = crate::config::ProfileSelection::Explicit(Vec::new());
    }
    crate::reconcile::refresh_visibility_projections(&effective, &now_utc())
        .map_err(|_| CliError::Usage("policy_projection_refresh_failed".to_owned()))?;
    Err(CliError::Usage("collection_policy_changed".to_owned()))
}

fn execute_developer_scan(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--config", "--database", "--observed-at", "--profile"],
        &[],
        &["--dry-run", "--acknowledge-privacy"],
    )?;
    let db_override = options.one_path("--database");
    let (config, authorizer) = authorize_direct_collector(
        &options,
        db_override.as_deref(),
        CollectorId::DeveloperDescriptorsV2,
    )?;

    if options.flag("--dry-run") {
        let result = preview_developer_scan_rooted_guarded(
            &config.database_path,
            &config.projects_root,
            || authorizer.verify_current().is_ok(),
        )?;
        verify_direct_publication_policy(
            &config,
            &authorizer,
            options.flag("--acknowledge-privacy"),
            options.one("--profile"),
            false,
        )?;
        return Ok(CommandOutput {
            rendered_text: None,
            value: json!({
                "authority": "observation-only",
                "persisted": false,
                "profile": "developer",
                "collector": crate::collectors::developer::developer_preview_to_json(&result),
            }),
        });
    }

    let visible_v1_before =
        crate::storage::visible_v1_revision(&config.database_path, &config.profiles).unwrap_or(0);
    let observed_at = options
        .one("--observed-at")
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_utc);
    let result = run_developer_scan_rooted_guarded(
        &config.database_path,
        &config.projects_root,
        &observed_at,
        || authorizer.verify_current().is_ok(),
        false,
    )?;

    verify_direct_publication_policy(
        &config,
        &authorizer,
        options.flag("--acknowledge-privacy"),
        options.one("--profile"),
        true,
    )?;
    crate::v2_snapshot::publish_v2_snapshot_with_profiles(
        &config.database_path,
        &result.snapshot_path,
        &observed_at,
        Some(&config.profiles),
    )
    .map_err(|_| CliError::Usage("snapshot_publication_failed".to_owned()))?;

    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "authority": "observation-only",
            "persisted": true,
            "profile": "developer",
            "evidence": result.evidence,
            "changes": result.changes,
            "removals": result.removals,
            "v1_revision_before": visible_v1_before,
            "v1_revision_after": crate::storage::visible_v1_revision(&config.database_path, &config.profiles)?,
            "v2_revision": crate::v2_storage::visible_v2_revision(&config.database_path, &config.profiles)?,
            "snapshot_path": result.snapshot_path.to_string_lossy(),
        }),
    })
}

fn execute_toolchain_preview(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--config", "--database", "--mise-executable", "--profile"],
        &[],
        &["--acknowledge-privacy"],
    )?;
    let db_override = options.one_path("--database");
    let (config, authorizer) = authorize_direct_collector(
        &options,
        db_override.as_deref(),
        CollectorId::ToolchainContextV2,
    )?;
    let mise_executable = options.one_path("--mise-executable");
    let result = crate::collectors::toolchain::collect_toolchain_context_guarded(
        &config.database_path,
        mise_executable.as_deref(),
        || authorizer.verify_current().is_ok(),
    )?;

    finalize_direct_preview(
        &options,
        &config,
        &authorizer,
        json!({
            "authority": "observation-only",
            "persisted": false,
            "profile": "developer",
            "collector": crate::collectors::toolchain::toolchain_preview_to_json(&result),
        }),
    )
}

fn execute_toolchain_scan(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--database",
            "--observed-at",
            "--mise-executable",
            "--profile",
        ],
        &[],
        &["--dry-run", "--acknowledge-privacy"],
    )?;
    let db_override = options.one_path("--database");
    let (config, authorizer) = authorize_direct_collector(
        &options,
        db_override.as_deref(),
        CollectorId::ToolchainContextV2,
    )?;
    let mise_executable = options.one_path("--mise-executable");

    if options.flag("--dry-run") {
        let result = crate::collectors::toolchain::collect_toolchain_context_guarded(
            &config.database_path,
            mise_executable.as_deref(),
            || authorizer.verify_current().is_ok(),
        )?;
        verify_direct_publication_policy(
            &config,
            &authorizer,
            options.flag("--acknowledge-privacy"),
            options.one("--profile"),
            false,
        )?;
        return Ok(CommandOutput {
            rendered_text: None,
            value: json!({
                "authority": "observation-only",
                "persisted": false,
                "profile": "developer",
                "collector": crate::collectors::toolchain::toolchain_preview_to_json(&result),
            }),
        });
    }

    let visible_v1_before =
        crate::storage::visible_v1_revision(&config.database_path, &config.profiles).unwrap_or(0);
    let observed_at = options
        .one("--observed-at")
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_utc);
    let result = run_toolchain_scan_deferred_snapshot(
        &config.database_path,
        &observed_at,
        mise_executable.as_deref(),
    )?;

    verify_direct_publication_policy(
        &config,
        &authorizer,
        options.flag("--acknowledge-privacy"),
        options.one("--profile"),
        true,
    )?;
    crate::v2_snapshot::publish_v2_snapshot_with_profiles(
        &config.database_path,
        &result.snapshot_path,
        &observed_at,
        Some(&config.profiles),
    )
    .map_err(|_| CliError::Usage("snapshot_publication_failed".to_owned()))?;

    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "authority": "observation-only",
            "persisted": true,
            "profile": "developer",
            "evidence": result.evidence,
            "changes": result.changes,
            "removals": result.removals,
            "v1_revision_before": visible_v1_before,
            "v1_revision_after": crate::storage::visible_v1_revision(&config.database_path, &config.profiles)?,
            "v2_revision": crate::v2_storage::visible_v2_revision(&config.database_path, &config.profiles)?,
            "snapshot_path": result.snapshot_path.to_string_lossy(),
        }),
    })
}

fn execute_context_preview(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--config", "--context-snapshot", "--profile"],
        &[],
        &["--acknowledge-privacy"],
    )?;
    let (config, authorizer) =
        authorize_direct_collector(&options, None, CollectorId::PersonalDesktopContextV2)?;
    let context_snapshot = options
        .one_path("--context-snapshot")
        .unwrap_or_else(default_context_snapshot_path);
    authorizer.verify_current()?;
    let result = preview_context_scan(&context_snapshot);

    finalize_direct_preview(
        &options,
        &config,
        &authorizer,
        json!({
            "authority": "observation-only",
            "persisted": false,
            "collector": crate::collectors::context::context_preview_to_json(&result),
        }),
    )
}

fn execute_context_scan(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--database",
            "--context-snapshot",
            "--observed-at",
            "--profile",
        ],
        &[],
        &["--dry-run", "--acknowledge-privacy"],
    )?;
    let db_override = options.one_path("--database");
    let (config, authorizer) = authorize_direct_collector(
        &options,
        db_override.as_deref(),
        CollectorId::PersonalDesktopContextV2,
    )?;
    let context_snapshot = options
        .one_path("--context-snapshot")
        .unwrap_or_else(default_context_snapshot_path);

    if options.flag("--dry-run") {
        let result = preview_context_scan(&context_snapshot);
        verify_direct_publication_policy(
            &config,
            &authorizer,
            options.flag("--acknowledge-privacy"),
            options.one("--profile"),
            false,
        )?;
        return Ok(CommandOutput {
            rendered_text: None,
            value: json!({
                "authority": "observation-only",
                "persisted": false,
                "collector": crate::collectors::context::context_preview_to_json(&result),
            }),
        });
    }

    let visible_v1_before =
        crate::storage::visible_v1_revision(&config.database_path, &config.profiles).unwrap_or(0);
    let observed_at = options
        .one("--observed-at")
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_utc);
    let result =
        run_context_scan_deferred_snapshot(&config.database_path, &context_snapshot, &observed_at)?;

    verify_direct_publication_policy(
        &config,
        &authorizer,
        options.flag("--acknowledge-privacy"),
        options.one("--profile"),
        true,
    )?;
    crate::v2_snapshot::publish_v2_snapshot_with_profiles(
        &config.database_path,
        &result.snapshot_path,
        &observed_at,
        Some(&config.profiles),
    )
    .map_err(|_| CliError::Usage("snapshot_publication_failed".to_owned()))?;

    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "authority": "observation-only",
            "persisted": true,
            "evidence": result.evidence,
            "baselines": result.baselines,
            "transitions": result.transitions,
            "coverage_status": result.coverage_status,
            "reason_code": result.reason_code,
            "v1_revision_before": visible_v1_before,
            "v1_revision_after": crate::storage::visible_v1_revision(&config.database_path, &config.profiles)?,
            "v2_revision": crate::v2_storage::visible_v2_revision(&config.database_path, &config.profiles)?,
            "snapshot_path": result.snapshot_path.to_string_lossy(),
        }),
    })
}

fn execute_project_outcome(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--profile",
            "--database",
            "--project",
            "--kind",
            "--status",
            "--source",
            "--observed-at",
        ],
        &[],
        &[],
    )?;
    let db_override = options.one_path("--database");
    let (cfg, authorizer) = authorize_project_query(&options, db_override.as_deref())?;
    let project_id = options
        .one("--project")
        .ok_or_else(|| CliError::Usage("project-outcome requires --project".to_owned()))?;
    let kind = options
        .one("--kind")
        .ok_or_else(|| CliError::Usage("project-outcome requires --kind".to_owned()))
        .and_then(|value| ProjectOutcomeKind::parse(value).map_err(CliError::ProjectOutcome))?;
    let status = options
        .one("--status")
        .ok_or_else(|| CliError::Usage("project-outcome requires --status".to_owned()))
        .and_then(|value| ProjectOutcomeStatus::parse(value).map_err(CliError::ProjectOutcome))?;
    let source_label = options
        .one("--source")
        .ok_or_else(|| CliError::Usage("project-outcome requires --source".to_owned()))?;
    let database = cfg.database_path;
    let observed_at = options
        .one("--observed-at")
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_utc);

    authorizer.verify_current()?;
    let outcome = record_project_outcome(
        &database,
        ProjectOutcomeRequest {
            project_id,
            observed_at: &observed_at,
            kind,
            status,
            source_label,
        },
    )?;

    let ordinals =
        crate::storage::scoped_event_ordinals(&database, "v2", &cfg.profiles, &[outcome.event_id])?;
    let visible_id = ordinals
        .get(&outcome.event_id)
        .copied()
        .ok_or_else(|| CliError::Usage("diagnostic reference is no longer visible".to_owned()))?;
    authorizer.verify_current()?;
    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "recorded": true,
            "reference_scope": "visible-profile-prefix",
            "outcome": {
                "event_id": visible_id,
                "project_id": outcome.project_id,
                "observed_at": outcome.observed_at,
                "kind": outcome.kind,
                "status": outcome.status,
                "source_label": outcome.source_label,
            },
        }),
    })
}

fn execute_project_incidents(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--profile",
            "--database",
            "--project",
            "--limit",
            "--format",
        ],
        &[],
        &[],
    )?;
    let format = parse_output_format(&options)?;
    let db_override = options.one_path("--database");
    let (cfg, authorizer) = authorize_project_query(&options, db_override.as_deref())?;
    let project_id = options
        .one("--project")
        .ok_or_else(|| CliError::Usage("project-incidents requires --project".to_owned()))?;
    let database = cfg.database_path;
    let limit = match options.one("--limit") {
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| CliError::Usage("--limit must be a positive integer".to_owned()))?,
        None => DEFAULT_INCIDENT_LIMIT,
    };
    if limit == 0 || limit > MAX_INCIDENT_LIMIT {
        return Err(CliError::Usage(format!(
            "--limit must be between 1 and {MAX_INCIDENT_LIMIT}"
        )));
    }

    let index = list_project_incidents(&database, project_id, limit)?;
    let value = incident_index_to_json(&index, &database, &cfg.profiles)?;
    finalize_ordinary_query_with_format("project-incidents", value, &authorizer, format)
}

fn execute_project_diagnose(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--profile",
            "--database",
            "--project",
            "--checkpoint-id",
            "--limit",
            "--pre-failure-window-minutes",
            "--format",
        ],
        &[],
        &[],
    )?;
    let format = parse_output_format(&options)?;
    let db_override = options.one_path("--database");
    let (cfg, authorizer) = authorize_project_query(&options, db_override.as_deref())?;
    let project_id = options
        .one("--project")
        .ok_or_else(|| CliError::Usage("project-diagnose requires --project".to_owned()))?;
    let database = cfg.database_path;
    let limit = match options.one("--limit") {
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| CliError::Usage("--limit must be a positive integer".to_owned()))?,
        None => 128,
    };
    if limit == 0 {
        return Err(CliError::Usage(
            "--limit must be greater than zero".to_owned(),
        ));
    }

    let pre_failure_window_minutes = match options.one("--pre-failure-window-minutes") {
        Some(value) => {
            let minutes = value.parse::<u64>().map_err(|_| {
                CliError::Usage(
                    "--pre-failure-window-minutes must be a positive integer".to_owned(),
                )
            })?;
            if minutes == 0 || minutes > MAX_PRE_FAILURE_WINDOW_MINUTES {
                return Err(CliError::Usage(format!(
                    "--pre-failure-window-minutes must be between 1 and {MAX_PRE_FAILURE_WINDOW_MINUTES}"
                )));
            }
            Some(minutes)
        }
        None => None,
    };

    let report = match options.one("--checkpoint-id") {
        Some(checkpoint_id) => diagnose_project_since_checkpoint_with_window_scoped(
            &database,
            project_id,
            checkpoint_id,
            limit,
            pre_failure_window_minutes,
            &cfg.profiles,
        )?,
        None => diagnose_project_since_known_good_with_window_scoped(
            &database,
            project_id,
            limit,
            pre_failure_window_minutes,
            &cfg.profiles,
        )?,
    };
    let relationships =
        crate::collectors::git_relationships::scoped_records(&database, &cfg.profiles)?
            .into_iter()
            .filter(|r| r["subject"] == project_id)
            .collect::<Vec<_>>();
    let diagnostic = report
        .as_ref()
        .map(|report| diagnostic_report_to_json(report, &database, &cfg.profiles))
        .transpose()?;
    let current_evidence =
        crate::diagnostic_current::current_evidence(&database, project_id, &cfg.profiles)
            .map_err(|_| CliError::Usage("current diagnostic evidence unavailable".into()))?;
    finalize_ordinary_query_with_format(
        "project-diagnose",
        json!({
            "project": project_id,
            "diagnostic": diagnostic,
            "project_relationships": relationships,
            "checkpoint_status": if report.is_some() {"known_good"} else {"absent"},
            "comparison_performed": report.as_ref().is_some_and(|r|r.diff.comparison_qualification.as_object().is_some_and(|q|q.values().any(|v|v==true))),
            "current_evidence": current_evidence,
        }),
        &authorizer,
        format,
    )
}

fn execute_project_checkpoint(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--profile",
            "--database",
            "--project",
            "--success-source",
            "--observed-at",
            "--limit",
            "--format",
        ],
        &[],
        &["--latest", "--diff-latest", "--list"],
    )?;
    let format = parse_output_format(&options)?;

    let db_override = options.one_path("--database");
    let (cfg, authorizer) = authorize_project_query(&options, db_override.as_deref())?;
    let project_id = options
        .one("--project")
        .ok_or_else(|| CliError::Usage("project-checkpoint requires --project".to_owned()))?;
    let database = cfg.database_path;

    if ["--latest", "--diff-latest", "--list"]
        .iter()
        .filter(|f| options.flag(f))
        .count()
        > 1
    {
        return Err(CliError::Usage(
            "--latest and --diff-latest are mutually exclusive".to_owned(),
        ));
    }

    if options.one("--limit").is_some() && !options.flag("--list") {
        return Err(CliError::Usage("--limit requires --list".into()));
    }
    if options.flag("--list") {
        if options.one("--success-source").is_some() || options.one("--observed-at").is_some() {
            return Err(CliError::Usage(
                "--list cannot be combined with checkpoint creation".into(),
            ));
        }
        let limit = options
            .one("--limit")
            .unwrap_or("20")
            .parse::<usize>()
            .map_err(|_| CliError::Usage("checkpoint list limit must be 1 through 100".into()))?;
        let (checkpoints, truncated) =
            crate::checkpoints::list_project_checkpoints(&database, project_id, limit)?;
        let checkpoints = checkpoints
            .iter()
            .map(|c| project_checkpoint_to_json(c, &database, &cfg.profiles))
            .collect::<Result<Vec<_>, _>>()?;
        return finalize_ordinary_query_with_format(
            "project-checkpoint",
            json!({"project":project_id,"checkpoints":checkpoints,"limit":limit,"truncated":truncated}),
            &authorizer,
            format,
        );
    }
    if options.flag("--diff-latest") {
        if options.one("--success-source").is_some() || options.one("--observed-at").is_some() {
            return Err(CliError::Usage(
                "--diff-latest cannot be combined with --success-source or --observed-at"
                    .to_owned(),
            ));
        }
        let diff = compare_project_to_latest_checkpoint(&database, project_id)?;
        return finalize_ordinary_query_with_format(
            "project-checkpoint",
            json!({
                "project": project_id,
                "diff": diff.as_ref().map(project_checkpoint_diff_to_json),
            }),
            &authorizer,
            format,
        );
    }

    if options.flag("--latest") {
        if options.one("--success-source").is_some() || options.one("--observed-at").is_some() {
            return Err(CliError::Usage(
                "--latest cannot be combined with --success-source or --observed-at".to_owned(),
            ));
        }
        let checkpoint = latest_project_checkpoint(&database, project_id)?;
        let latest = checkpoint
            .as_ref()
            .map(|checkpoint| project_checkpoint_to_json(checkpoint, &database, &cfg.profiles))
            .transpose()?;
        return finalize_ordinary_query_with_format(
            "project-checkpoint",
            json!({
                "project": project_id,
                "latest": latest,
            }),
            &authorizer,
            format,
        );
    }

    let success_source = options
        .one("--success-source")
        .ok_or_else(|| {
            CliError::Usage(
                "project-checkpoint requires --success-source unless --latest is used".to_owned(),
            )
        })
        .and_then(|value| CheckpointSuccessSource::parse(value).map_err(CliError::Checkpoint))?;
    let observed_at = options
        .one("--observed-at")
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_utc);
    authorizer.verify_current()?;
    let checkpoint = record_project_checkpoint(
        &database,
        ProjectCheckpointRequest {
            project_id,
            observed_at: &observed_at,
            success_source,
        },
    )?;

    let checkpoint = project_checkpoint_to_json(&checkpoint, &database, &cfg.profiles)?;
    finalize_ordinary_query_with_format(
        "project-checkpoint",
        json!({
            "recorded": true,
            "checkpoint": checkpoint,
        }),
        &authorizer,
        format,
    )
}

fn project_checkpoint_diff_to_json(diff: &ProjectCheckpointDiff) -> Value {
    json!({
        "checkpoint_id": diff.checkpoint_id,
        "project_id": diff.project_id,
        "checkpoint_observed_at": diff.checkpoint_observed_at,
        "project_state_changed": (diff.comparison_qualification["project"] == true).then_some(diff.project_state_changed),
        "project_environment_changed": (diff.comparison_qualification["environment"] == true).then_some(diff.project_environment_changed),
        "comparison_qualification": diff.comparison_qualification,
        "git_head_before": diff.git_head_before,
        "git_head_now": diff.git_head_now,
        "git_head_changed": (diff.comparison_qualification["git_head"] == true).then_some(diff.git_head_changed),
        "runtime_added": diff.runtime_added,
        "runtime_removed": diff.runtime_removed,
        "runtime_changed": diff.runtime_changed,
        "changed": diff.changed,
        "causation": "not-inferred",
    })
}

fn project_checkpoint_to_json(
    checkpoint: &ProjectCheckpoint,
    database: &Path,
    profiles: &[crate::profile::Profile],
) -> Result<Value, CliError> {
    let v1_revision =
        crate::storage::visible_v1_revision_through(database, profiles, checkpoint.v1_revision)?;
    let v2_revision =
        crate::v2_storage::visible_v2_revision_through(database, profiles, checkpoint.v2_revision)?;
    Ok(json!({
        "checkpoint_id": checkpoint.checkpoint_id,
        "project_id": checkpoint.project_id,
        "observed_at": checkpoint.observed_at,
        "status": checkpoint.status,
        "success_source": checkpoint.success_source,
        "v1_revision": v1_revision,
        "v2_revision": v2_revision,
        "reference_scope": "visible-profile-prefix",
        "evidence": checkpoint.evidence,
        "evidence_hash": checkpoint.evidence_hash,
    }))
}

fn execute_core_scan(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--config", "--database", "--observed-at", "--profile"],
        &[],
        &["--dry-run", "--acknowledge-privacy"],
    )?;
    let db_override = options.one_path("--database");
    let (config, authorizer) =
        authorize_direct_collector(&options, db_override.as_deref(), CollectorId::CoreHardware)?;

    if options.flag("--dry-run") {
        let results = collect_core_preview_guarded(&CorePaths::default(), || {
            authorizer.verify_current().is_ok()
        });
        verify_direct_publication_policy(
            &config,
            &authorizer,
            options.flag("--acknowledge-privacy"),
            options.one("--profile"),
            false,
        )?;
        return Ok(CommandOutput {
            rendered_text: None,
            value: json!({
                "authority": "observation-only",
                "persisted": false,
                "profile": "core",
                "collectors": preview_to_json(&results),
            }),
        });
    }

    let visible_v1_before =
        crate::storage::visible_v1_revision(&config.database_path, &config.profiles).unwrap_or(0);
    let observed_at = options
        .one("--observed-at")
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_utc);
    let result = run_core_scan_deferred_snapshot(&config.database_path, &observed_at)?;

    verify_direct_publication_policy(
        &config,
        &authorizer,
        options.flag("--acknowledge-privacy"),
        options.one("--profile"),
        true,
    )?;
    crate::v2_snapshot::publish_v2_snapshot_with_profiles(
        &config.database_path,
        &result.snapshot_path,
        &observed_at,
        Some(&config.profiles),
    )
    .map_err(|_| CliError::Usage("snapshot_publication_failed".to_owned()))?;

    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "authority": "observation-only",
            "persisted": true,
            "profile": "core",
            "collectors": result.collectors,
            "evidence": result.evidence,
            "changes": result.changes,
            "removals": result.removals,
            "v1_revision_before": visible_v1_before,
            "v1_revision_after": crate::storage::visible_v1_revision(&config.database_path, &config.profiles)?,
            "v2_revision": crate::v2_storage::visible_v2_revision(&config.database_path, &config.profiles)?,
            "snapshot_path": result.snapshot_path.to_string_lossy(),
        }),
    })
}

fn execute_core_preview(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--config", "--profile"],
        &[],
        &["--acknowledge-privacy"],
    )?;
    let (config, authorizer) =
        authorize_direct_collector(&options, None, CollectorId::CoreHardware)?;
    let results = collect_core_preview_guarded(&CorePaths::default(), || {
        authorizer.verify_current().is_ok()
    });
    finalize_direct_preview(
        &options,
        &config,
        &authorizer,
        json!({
            "authority": "observation-only",
            "persisted": false,
            "profile": "core",
            "collectors": preview_to_json(&results),
        }),
    )
}

fn execute_history_command(command: &str, args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--database",
            "--config",
            "--profile",
            "--since",
            "--until",
            "--limit",
            "--project",
            "--format",
        ],
        &[],
        &[
            "--summary",
            "--events",
            "--include-global-context",
            "--include-historical-disabled",
        ],
    )?;
    let format = parse_output_format(&options)?;
    let summary_flag = options.flag("--summary");
    let events_flag = options.flag("--events");
    if summary_flag && events_flag {
        return Err(CliError::Usage(format!(
            "{command}: --summary and --events are mutually exclusive"
        )));
    }
    if !summary_flag && !events_flag {
        return Err(CliError::Usage(format!(
            "{command} requires either --summary or --events"
        )));
    }

    let config_path = options.one_path("--config");
    let db_override = options.one_path("--database");
    let cfg = load_observer_config(
        config_path.as_deref(),
        db_override.as_deref(),
        None,
        None,
        None,
    )
    .map_err(|_| {
        CliError::Usage("evidence query configuration unavailable or invalid".to_owned())
    })?;
    let database = cfg.database_path.clone();

    if events_flag {
        if options.flag("--include-historical-disabled") {
            return Err(CliError::Usage(format!(
                "{command}: --events cannot be combined with --include-historical-disabled; use historical-inspect"
            )));
        }
        let limit = options
            .one("--limit")
            .map(parse_timeline_limit)
            .transpose()?
            .unwrap_or(crate::timeline::DEFAULT_TIMELINE_LIMIT);
        let since = options.one("--since");
        let until = options.one("--until");
        let project = options.one("--project");
        let include_global_context = options.flag("--include-global-context");
        if include_global_context && project.is_none() {
            return Err(CliError::Usage(format!(
                "{command}: --include-global-context requires --project"
            )));
        }
        let authorizer = authorize_ordinary_query(&cfg, options.one("--profile"))?;
        let query = crate::timeline::OrdinaryTimelineQuery {
            profiles: authorizer.authorized_profiles(),
            since,
            until,
            limit,
            project,
            include_global_context,
        };
        let value = if command == "v2-history" {
            crate::timeline::query_v2_ordinary_timeline(&database, query)
        } else {
            crate::timeline::query_v1_ordinary_timeline(&database, query)
        }
        .map_err(|err| CliError::Usage(format!("{command} timeline query rejected: {err}")))?;
        return finalize_ordinary_query_with_format(command, value, &authorizer, format);
    }

    if options.one("--since").is_some()
        || options.one("--until").is_some()
        || options.one("--limit").is_some()
        || options.one("--project").is_some()
        || options.flag("--include-global-context")
    {
        return Err(CliError::Usage(format!(
            "{command}: --since, --until, --limit, --project, and --include-global-context require --events"
        )));
    }

    let historical = options.flag("--include-historical-disabled");
    let authorizer = if historical {
        admit_historical_query(&cfg, options.one("--profile"))?;
        None
    } else {
        Some(authorize_ordinary_query(&cfg, options.one("--profile"))?)
    };
    let profiles = authorizer
        .as_ref()
        .map(CollectionAuthorizer::authorized_profiles);

    let mut value = if command == "v2-history" {
        let summary = crate::v2_history::summarize_v2_history_with_profiles(&database, profiles)
            .map_err(|_| CliError::Usage("v2-history evidence read rejected".to_owned()))?;
        v2_history_summary_to_json(&summary)
    } else {
        let summary = crate::history::summarize_history_with_profiles(&database, profiles)
            .map_err(|_| CliError::Usage("history evidence read rejected".to_owned()))?;
        summary_to_json(&summary)
    };
    if historical {
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "access_mode".to_owned(),
                Value::String("explicit_historical".to_owned()),
            );
            obj.insert("retained_historical_evidence".to_owned(), Value::Bool(true));
            obj.insert("requested_scope".to_owned(), json!({ "kind": "all" }));
        }
    }
    if let Some(authorizer) = authorizer {
        finalize_ordinary_query_with_format(command, value, &authorizer, format)
    } else {
        crate::authorization::verify_config_source(&cfg)?;
        Ok(CommandOutput::formatted(command, value, format))
    }
}

fn execute_v2_history(args: &[String]) -> Result<CommandOutput, CliError> {
    execute_history_command("v2-history", args)
}

fn execute_history(args: &[String]) -> Result<CommandOutput, CliError> {
    execute_history_command("history", args)
}

fn load_operation_config(
    config_path: Option<&Path>,
    database: Option<&Path>,
    projects: Option<&Path>,
    generated: Option<&Path>,
    metadata: Option<&Path>,
    dry_run: bool,
) -> Result<ObserverConfig, CliError> {
    match load_observer_config(config_path, database, projects, generated, metadata) {
        Ok(config) => Ok(config),
        Err(error) => {
            // Malformed source cannot establish output locations. Only explicit,
            // independently isolation-checked CLI paths permit startup invalidation.
            if !dry_run {
                if let (Some(database), Some(generated)) = (database, generated) {
                    let database = crate::config::expand_user_path(database);
                    let generated = crate::config::expand_user_path(generated);
                    crate::config::assert_dev_isolation(&database)?;
                    crate::config::assert_dev_isolation(&generated)?;
                    if database.is_file() {
                        let denied = ObserverConfig {
                            database_path: database,
                            generated_root: generated,
                            projects_root: projects
                                .map(crate::config::expand_user_path)
                                .unwrap_or_default(),
                            project_metadata_path: metadata
                                .map(crate::config::expand_user_path)
                                .unwrap_or_default(),
                            provenance: crate::config::ProvenanceConfig::default(),
                            profiles: Vec::new(),
                            profile_selection: crate::config::ProfileSelection::Explicit(Vec::new()),
                            first_run_notice_acknowledged: false,
                            consented_profiles: None,
                            historical_access_enabled: false,
                            config_path: None,
                            admitted_source_bytes: None,
                            policy_revision: 0,
                        };
                        crate::reconcile::refresh_visibility_projections(&denied, &now_utc())
                            .map_err(|_| {
                                CliError::Usage("policy_projection_refresh_failed".to_owned())
                            })?;
                    }
                }
            }
            Err(error.into())
        }
    }
}

fn authorize_operation_startup(
    config: &ObserverConfig,
    acknowledged: bool,
    dry_run: bool,
) -> Result<CollectionAuthorizer, CliError> {
    match CollectionAuthorizer::from_config(config, acknowledged) {
        Ok(auth) => Ok(auth),
        Err(error) => {
            if !dry_run && config.database_path.is_file() {
                let mut denied = config.clone();
                denied.profiles.clear();
                denied.profile_selection = crate::config::ProfileSelection::Explicit(Vec::new());
                crate::reconcile::refresh_visibility_projections(&denied, &now_utc())
                    .map_err(|_| CliError::Usage("policy_projection_refresh_failed".to_owned()))?;
            }
            Err(error.into())
        }
    }
}

fn execute_scan(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--database",
            "--projects-root",
            "--generated-root",
            "--project-metadata",
            "--observed-at",
            "--profile",
        ],
        &[],
        &["--dry-run", "--acknowledge-privacy"],
    )?;

    let config_path = options.one_path("--config");
    let database = options.one_path("--database");
    let projects = options.one_path("--projects-root");
    let generated = options.one_path("--generated-root");
    let project_metadata = options.one_path("--project-metadata");
    let observed_at = options
        .one("--observed-at")
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_utc);

    let mut config = load_operation_config(
        config_path.as_deref(),
        database.as_deref(),
        projects.as_deref(),
        generated.as_deref(),
        project_metadata.as_deref(),
        options.flag("--dry-run"),
    )?;

    apply_cli_profile_override(&mut config, options.one("--profile"))?;
    crate::config::check_first_run_privacy_notice(&config);
    let authorizer = authorize_operation_startup(
        &config,
        options.flag("--acknowledge-privacy"),
        options.flag("--dry-run"),
    )?;

    if options.flag("--dry-run") && config.project_metadata_path.exists() {
        load_project_metadata(Some(&config.project_metadata_path)).map_err(ScanError::from)?;
    }

    let result = if options.flag("--dry-run") {
        preview_scan_with_authorizer(&config, None, &authorizer)
    } else {
        run_scan_with_authorizer(
            &config.database_path,
            &config,
            &observed_at,
            None,
            &authorizer,
        )?
    };
    verify_direct_publication_policy(
        &config,
        &authorizer,
        options.flag("--acknowledge-privacy"),
        options.one("--profile"),
        !options.flag("--dry-run"),
    )?;
    let bear_generated_files = if !result.dry_run
        && authorizer.is_authorized(CollectorId::BearProvenanceIngest)
    {
        render_bear_views_safely(&config.generated_root, &config.database_path, &observed_at).len()
    } else {
        0
    };

    verify_direct_publication_policy(
        &config,
        &authorizer,
        options.flag("--acknowledge-privacy"),
        options.one("--profile"),
        !options.flag("--dry-run"),
    )?;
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

    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "changes": result.changes,
            "coverage": coverage,
            "dry_run": result.dry_run,
            "generated_files": result.generated_files + bear_generated_files,
            "project_descriptors": result.project_descriptors,
            "project_environments": result.project_environments,
            "projects": result.projects,
            "runtimes": result.runtimes,
        }),
    })
}

fn execute_reconcile(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--database",
            "--projects-root",
            "--generated-root",
            "--project-metadata",
            "--observed-at",
            "--mise-executable",
            "--context-snapshot",
            "--profile",
        ],
        &[],
        &["--dry-run", "--acknowledge-privacy"],
    )?;

    let config_path = options.one_path("--config");
    let database = options.one_path("--database");
    let projects = options.one_path("--projects-root");
    let generated = options.one_path("--generated-root");
    let project_metadata = options.one_path("--project-metadata");
    let mise_executable = options.one_path("--mise-executable");
    let context_snapshot = options
        .one_path("--context-snapshot")
        .unwrap_or_else(default_context_snapshot_path);
    let observed_at = options
        .one("--observed-at")
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_utc);

    if validate_v2_timestamp_text(&observed_at).is_err() {
        return Err(CliError::Usage("--observed-at must be RFC3339".to_owned()));
    }

    let mut config = load_operation_config(
        config_path.as_deref(),
        database.as_deref(),
        projects.as_deref(),
        generated.as_deref(),
        project_metadata.as_deref(),
        options.flag("--dry-run"),
    )?;

    apply_cli_profile_override(&mut config, options.one("--profile"))?;
    crate::config::check_first_run_privacy_notice(&config);
    let authorizer = authorize_operation_startup(
        &config,
        options.flag("--acknowledge-privacy"),
        options.flag("--dry-run"),
    )?;

    if options.flag("--dry-run") && config.project_metadata_path.exists() {
        load_project_metadata(Some(&config.project_metadata_path)).map_err(ScanError::from)?;
    }

    if options.flag("--dry-run") {
        let compatibility = preview_scan_with_authorizer(&config, None, &authorizer);
        verify_direct_publication_policy(
            &config,
            &authorizer,
            options.flag("--acknowledge-privacy"),
            options.one("--profile"),
            false,
        )?;
        let compat_json = if authorizer.is_authorized(CollectorId::V1CompatibilityScan) {
            let coverage = compatibility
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
                "status": "preview",
                "reason_code": null,
                "metrics": {
                    "changes": 0,
                    "coverage": coverage,
                    "generated_files": 0,
                    "project_descriptors": compatibility.project_descriptors,
                    "project_environments": compatibility.project_environments,
                    "projects": compatibility.projects,
                    "runtimes": compatibility.runtimes,
                },
            })
        } else {
            json!({
                "status": "disabled",
                "reason_code": "profile_disabled",
                "metrics": null,
            })
        };

        let core_json = if authorizer.authorize(CollectorId::CoreHardware).is_ok() {
            let core = collect_core_preview_guarded(&CorePaths::default(), || {
                authorizer.verify_current().is_ok()
            });
            json!({
                "status": "preview",
                "reason_code": null,
                "metrics": {
                    "collectors": preview_to_json(&core),
                },
            })
        } else {
            json!({
                "status": "disabled",
                "reason_code": "profile_disabled",
                "metrics": null,
            })
        };

        let developer = if authorizer
            .authorize(CollectorId::DeveloperDescriptorsV2)
            .is_ok()
        {
            if config.database_path.exists() {
                match preview_developer_scan_rooted_guarded(
                    &config.database_path,
                    &config.projects_root,
                    || authorizer.verify_current().is_ok(),
                ) {
                    Ok(result) => json!({
                        "status": "preview",
                        "reason_code": null,
                        "metrics": crate::collectors::developer::developer_preview_to_json(&result),
                    }),
                    Err(_) => json!({
                        "status": "failed",
                        "reason_code": "developer_v2_preview_failed",
                        "metrics": null,
                    }),
                }
            } else {
                json!({
                    "status": "skipped",
                    "reason_code": "database_absent",
                    "metrics": null,
                })
            }
        } else {
            json!({
                "status": "disabled",
                "reason_code": "profile_disabled",
                "metrics": null,
            })
        };

        let toolchain = if authorizer
            .authorize(CollectorId::ToolchainContextV2)
            .is_ok()
        {
            if config.database_path.exists() {
                match crate::collectors::toolchain::collect_toolchain_context_guarded(
                    &config.database_path,
                    mise_executable.as_deref(),
                    || authorizer.verify_current().is_ok(),
                ) {
                    Ok(result) => json!({
                        "status": "preview",
                        "reason_code": null,
                        "metrics": crate::collectors::toolchain::toolchain_preview_to_json(&result),
                    }),
                    Err(_) => json!({
                        "status": "failed",
                        "reason_code": "toolchain_v2_preview_failed",
                        "metrics": null,
                    }),
                }
            } else {
                json!({
                    "status": "skipped",
                    "reason_code": "database_absent",
                    "metrics": null,
                })
            }
        } else {
            json!({
                "status": "disabled",
                "reason_code": "profile_disabled",
                "metrics": null,
            })
        };

        let context = if authorizer
            .authorize(CollectorId::PersonalDesktopContextV2)
            .is_ok()
        {
            let context_result = preview_context_scan(&context_snapshot);
            json!({
                "status": "preview",
                "reason_code": null,
                "metrics": crate::collectors::context::context_preview_to_json(&context_result),
            })
        } else {
            json!({
                "status": "disabled",
                "reason_code": "profile_disabled",
                "metrics": null,
            })
        };

        let local_ai = if authorizer.authorize(CollectorId::LocalAiV2).is_ok() {
            let local_ai_result = preview_local_ai_scan(None);
            json!({
                "status": "preview",
                "reason_code": null,
                "metrics": crate::collectors::local_ai::local_ai_preview_to_json(&local_ai_result),
            })
        } else {
            json!({
                "status": "disabled",
                "reason_code": "profile_disabled",
                "metrics": null,
            })
        };

        verify_direct_publication_policy(
            &config,
            &authorizer,
            options.flag("--acknowledge-privacy"),
            options.one("--profile"),
            false,
        )?;
        return Ok(CommandOutput {
            rendered_text: None,
            value: json!({
                "authority": "observation-only",
                "persisted": false,
                "overall_status": "preview",
                "adapters": {
                    "compatibility-v1": compat_json,
                    "core-v2": core_json,
                    "developer-v2": developer,
                    "toolchain-v2": toolchain,
                    "context-v2": context,
                    "local-ai-v2": local_ai,
                    "snapshot-v2": {
                        "status": "skipped",
                        "reason_code": "dry_run",
                        "metrics": null,
                    },
                },
            }),
        });
    }

    if OBSERVE_PAUSED.load(Ordering::Acquire) {
        return Ok(CommandOutput {
            rendered_text: None,
            value: json!({
                "status": "skipped",
                "reason": "observer_paused",
                "message": "Reconciliation skipped because observer is paused",
            }),
        });
    }

    if let Ok(runtime_dir) = crate::ipc::secure_runtime_directory(None) {
        let control_sock = runtime_dir.join("control.sock");
        if control_sock.exists() {
            if let Ok(st) = crate::control_server::send_control_command(&control_sock, "status") {
                if st.get("paused") == Some(&Value::Bool(true)) {
                    return Ok(CommandOutput {
                        rendered_text: None,
                        value: json!({
                            "status": "skipped",
                            "reason": "observer_paused",
                            "message": "Reconciliation skipped because resident daemon is paused",
                        }),
                    });
                }
            }
        }
    }

    let result = run_reconciliation_with_overrides_authorized(
        &config.database_path,
        &config,
        &observed_at,
        None,
        mise_executable.as_deref(),
        Some(&context_snapshot),
        &authorizer,
    )
    .map_err(|error| CliError::Usage(error.to_string()))?;
    Ok(CommandOutput {
        rendered_text: None,
        value: result.to_json(),
    })
}

fn execute_reconstruct_apt(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--database",
            "--apt-dir",
            "--utc-offset",
            "--history-start",
            "--recorded-at",
            "--profile",
        ],
        &["--apt-log"],
        &["--dry-run", "--acknowledge-privacy"],
    )?;

    let db_override = options.one_path("--database");
    let (config, _authorizer) = authorize_direct_collector(
        &options,
        db_override.as_deref(),
        CollectorId::CoreAptHistory,
    )?;
    let config_path = options.one_path("--config").or(config.config_path.clone());
    let database = config.database_path;
    let history_start = options
        .one("--history-start")
        .map(ToOwned::to_owned)
        .or(config_history_start(config_path.as_deref())?);

    let utc_offset = options
        .one("--utc-offset")
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| offset_from_history_start(history_start.as_deref()));

    let apt_paths = if let Some(values) = options.many.get("--apt-log") {
        values
            .iter()
            .map(|value| expand_user_path(Path::new(value)))
            .collect::<Vec<_>>()
    } else {
        let apt_dir = options
            .one_path("--apt-dir")
            .unwrap_or_else(|| PathBuf::from("/var/log/apt"));
        discover_apt_history_logs(&apt_dir)
    };

    if apt_paths.is_empty() {
        return Err(CliError::Usage("no APT history logs found".to_owned()));
    }

    let log_text = read_apt_history_files(&apt_paths)?;
    let candidates = parse_apt_history(&log_text, &utc_offset);

    if options.flag("--dry-run") {
        let eligible = count_eligible(&candidates, history_start.as_deref())?;
        return Ok(CommandOutput {
            rendered_text: None,
            value: json!({
                "candidates": candidates.len(),
                "dry_run": true,
                "eligible": eligible,
                "filtered": candidates.len().saturating_sub(eligible),
                "logs": apt_paths.len(),
            }),
        });
    }

    initialize_database(&database)?;
    let recorded_at = options
        .one("--recorded-at")
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_utc);
    let result = import_event_candidates(
        &database,
        &candidates,
        &recorded_at,
        history_start.as_deref(),
    )?;

    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "considered": result.considered,
            "dry_run": false,
            "duplicates": result.duplicates,
            "filtered": result.filtered,
            "imported": result.imported,
            "logs": apt_paths.len(),
        }),
    })
}

fn execute_systemd_install(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--executable",
            "--unit-dir",
            "--interval-minutes",
            "--config",
        ],
        &[],
        &["--dry-run"],
    )?;

    let executable = match options.one_path("--executable") {
        Some(path) => path,
        None => std::env::current_exe()?,
    };
    let unit_dir = options
        .one_path("--unit-dir")
        .unwrap_or_else(default_unit_dir);
    let interval_minutes = match options.one("--interval-minutes") {
        Some(value) => value
            .parse::<u32>()
            .map_err(|_| CliError::Usage("--interval-minutes must be an integer".to_owned()))?,
        None => 15,
    };
    let config_path = options.one_path("--config");
    let dry_run = options.flag("--dry-run");

    let report = install_user_units_with_config(
        &executable,
        &unit_dir,
        interval_minutes,
        config_path.as_deref(),
        dry_run,
    )?;

    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "dry_run": dry_run,
            "files": report
                .files
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            "created": report
                .created
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            "updated": report
                .updated
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            "unchanged": report
                .unchanged
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            "config_path": config_path.map(|p| p.to_string_lossy().into_owned()),
            "interval_minutes": interval_minutes,
            "enabled": false,
            "started": false,
            "next_steps": [
                format!("systemctl --user daemon-reload"),
                format!("systemctl --user enable {OBSERVER_SERVICE_NAME} {SCAN_TIMER_NAME}"),
                format!("systemctl --user start {OBSERVER_SERVICE_NAME} {SCAN_TIMER_NAME}"),
            ],
        }),
    })
}

fn execute_preflight(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--prefix", "--config", "--unit-dir", "--format"],
        &[],
        &[],
    )?;
    let format = parse_output_format(&options)?;
    let report = check_environment(&PreflightOptions {
        prefix: options.one_path("--prefix"),
        config_path: options.one_path("--config"),
        unit_dir: options.one_path("--unit-dir"),
    })?;
    Ok(CommandOutput::formatted("preflight", report, format))
}

fn execute_privacy(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(args, &["--config", "--profile", "--format"], &[], &[])?;
    let format = parse_output_format(&options)?;
    let profile_override = options
        .one("--profile")
        .map(parse_cli_profiles)
        .transpose()?;
    let value = privacy_info(options.one_path("--config").as_deref(), profile_override)?;
    Ok(CommandOutput::formatted("privacy", value, format))
}

fn execute_install(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--binary",
            "--prefix",
            "--config",
            "--database",
            "--projects-root",
            "--vault",
            "--generated-root",
            "--unit-dir",
            "--interval-minutes",
            "--profile",
            "--format",
        ],
        &[],
        &[
            "--enable-developer",
            "--acknowledge-privacy",
            "--no-obsidian",
            "--no-systemd",
            "--init-db",
            "--dry-run",
        ],
    )?;
    let format = parse_output_format(&options)?;
    let interval_minutes = match options.one("--interval-minutes") {
        Some(value) => value
            .parse::<u32>()
            .map_err(|_| CliError::Usage("--interval-minutes must be an integer".to_owned()))?,
        None => 15,
    };
    if interval_minutes == 0 {
        return Err(CliError::Usage(
            "--interval-minutes must be at least 1".to_owned(),
        ));
    }
    let requested_profiles = options
        .one("--profile")
        .map(parse_cli_profiles)
        .transpose()?;
    let result = install_statememory(&InstallOptions {
        source_binary: options.one_path("--binary"),
        prefix: options.one_path("--prefix"),
        config_path: options.one_path("--config"),
        database_path: options.one_path("--database"),
        projects_root: options.one_path("--projects-root"),
        vault_root: options.one_path("--vault"),
        generated_root: options.one_path("--generated-root"),
        unit_dir: options.one_path("--unit-dir"),
        interval_minutes,
        requested_profiles,
        enable_developer: options.flag("--enable-developer"),
        acknowledge_privacy: options.flag("--acknowledge-privacy"),
        no_obsidian: options.flag("--no-obsidian"),
        no_systemd: options.flag("--no-systemd"),
        init_db: options.flag("--init-db"),
        dry_run: options.flag("--dry-run"),
    })?;
    Ok(CommandOutput::formatted("install", result, format))
}

fn execute_setup(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--database",
            "--projects-root",
            "--vault",
            "--generated-root",
            "--profile",
            "--format",
        ],
        &[],
        &[
            "--enable-developer",
            "--acknowledge-privacy",
            "--no-obsidian",
        ],
    )?;
    let format = parse_output_format(&options)?;
    let requested_profiles = options
        .one("--profile")
        .map(parse_cli_profiles)
        .transpose()?;
    let result = setup_statememory(&SetupOptions {
        config_path: options.one_path("--config"),
        database_path: options.one_path("--database"),
        projects_root: options.one_path("--projects-root"),
        vault_root: options.one_path("--vault"),
        generated_root: options.one_path("--generated-root"),
        requested_profiles,
        enable_developer: options.flag("--enable-developer"),
        acknowledge_privacy: options.flag("--acknowledge-privacy"),
        no_obsidian: options.flag("--no-obsidian"),
    })?;
    Ok(CommandOutput::formatted("setup", result, format))
}

fn execute_service(args: &[String]) -> Result<CommandOutput, CliError> {
    let Some(action_raw) = args.first().map(String::as_str) else {
        return Err(CliError::Usage(
            "service action required: status|enable|disable|start|stop|restart".to_owned(),
        ));
    };
    let action = ServiceAction::parse(action_raw)?;
    let options = parse_options(
        &args[1..],
        &[
            "--config",
            "--unit-dir",
            "--runtime-dir",
            "--systemctl",
            "--format",
        ],
        &[],
        &["--dry-run"],
    )?;
    let format = parse_output_format(&options)?;
    let result = manage_service(
        action,
        &ServiceOptions {
            unit_dir: options.one_path("--unit-dir"),
            runtime_dir: options.one_path("--runtime-dir"),
            config_path: options.one_path("--config"),
            systemctl_path: options.one_path("--systemctl"),
            dry_run: options.flag("--dry-run"),
            effective_uid_override: None,
        },
    )?;
    Ok(CommandOutput::formatted("service", result, format))
}

fn execute_rollback(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(args, &["--prefix", "--unit-dir", "--format"], &[], &[])?;
    let format = parse_output_format(&options)?;
    let result = rollback_statememory(
        options.one_path("--prefix").as_deref(),
        options.one_path("--unit-dir").as_deref(),
        None,
    )?;
    Ok(CommandOutput::formatted("rollback", result, format))
}

fn execute_uninstall(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--prefix",
            "--config",
            "--database",
            "--generated-root",
            "--unit-dir",
            "--confirm-destructive",
            "--format",
        ],
        &[],
        &["--purge-data", "--remove-config", "--dry-run"],
    )?;
    let format = parse_output_format(&options)?;
    let result = uninstall_statememory(&UninstallOptions {
        prefix: options.one_path("--prefix"),
        config_path: options.one_path("--config"),
        database_path: options.one_path("--database"),
        generated_root: options.one_path("--generated-root"),
        unit_dir: options.one_path("--unit-dir"),
        purge_data: options.flag("--purge-data"),
        remove_config: options.flag("--remove-config"),
        confirm_destructive: options.one("--confirm-destructive").map(str::to_owned),
        dry_run: options.flag("--dry-run"),
        effective_uid_override: None,
    })?;
    Ok(CommandOutput::formatted("uninstall", result, format))
}

static OBSERVE_STOP: AtomicBool = AtomicBool::new(false);
static OBSERVE_PAUSED: AtomicBool = AtomicBool::new(false);

extern "C" fn request_observe_stop(_signal: libc::c_int) {
    OBSERVE_STOP.store(true, Ordering::Release);
}

extern "C" fn request_observe_pause(_signal: libc::c_int) {
    OBSERVE_PAUSED.store(true, Ordering::Release);
}

extern "C" fn request_observe_resume(_signal: libc::c_int) {
    OBSERVE_PAUSED.store(false, Ordering::Release);
}

fn execute_observe(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--database",
            "--projects-root",
            "--generated-root",
            "--runtime-dir",
            "--profile",
        ],
        &[],
        &["--acknowledge-privacy"],
    )?;

    let config_path = options.one_path("--config");
    let database = options.one_path("--database");
    let projects = options.one_path("--projects-root");
    let generated = options.one_path("--generated-root");
    let runtime_dir = options.one_path("--runtime-dir");

    let mut config = load_operation_config(
        config_path.as_deref(),
        database.as_deref(),
        projects.as_deref(),
        generated.as_deref(),
        None,
        false,
    )?;

    apply_cli_profile_override(&mut config, options.one("--profile"))?;
    crate::config::check_first_run_privacy_notice(&config);
    let _ = authorize_operation_startup(&config, options.flag("--acknowledge-privacy"), false)?;
    let policy = std::sync::Arc::new(SharedPolicyState::new(
        config,
        options.flag("--acknowledge-privacy"),
        database,
        projects,
        generated,
    )?);

    OBSERVE_STOP.store(false, Ordering::Release);
    OBSERVE_PAUSED.store(false, Ordering::Release);
    install_observe_signal_handlers();
    crate::resident_service::run_resident_service_with_policy(
        policy,
        &OBSERVE_STOP,
        Some(&OBSERVE_PAUSED),
        runtime_dir.as_deref(),
    )?;

    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "observer": "stopped",
            "authority": "observation-only",
        }),
    })
}

#[cfg(unix)]
fn install_observe_signal_handlers() {
    unsafe {
        libc::signal(
            libc::SIGINT,
            request_observe_stop as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            request_observe_stop as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGUSR1,
            request_observe_pause as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGUSR2,
            request_observe_resume as *const () as libc::sighandler_t,
        );
    }
}

#[cfg(not(unix))]
fn install_observe_signal_handlers() {}

#[derive(Debug, Default)]
struct ParsedOptions {
    one: BTreeMap<String, String>,
    many: BTreeMap<String, Vec<String>>,
    flags: Vec<String>,
}

impl ParsedOptions {
    fn one(&self, key: &str) -> Option<&str> {
        self.one.get(key).map(String::as_str)
    }

    fn one_path(&self, key: &str) -> Option<PathBuf> {
        self.one(key)
            .map(|value| expand_user_path(Path::new(value)))
    }

    fn many(&self, key: &str) -> Option<&[String]> {
        self.many.get(key).map(Vec::as_slice)
    }

    fn flag(&self, key: &str) -> bool {
        self.flags.iter().any(|value| value == key)
    }
}

fn parse_options(
    args: &[String],
    single: &[&str],
    repeated: &[&str],
    flags: &[&str],
) -> Result<ParsedOptions, CliError> {
    let mut parsed = ParsedOptions::default();
    let mut index = 0;

    while index < args.len() {
        let argument = args[index].as_str();

        if flags.contains(&argument) {
            if !parsed.flags.iter().any(|value| value == argument) {
                parsed.flags.push(argument.to_owned());
            }
            index += 1;
            continue;
        }

        if single.contains(&argument) || repeated.contains(&argument) {
            let value = args
                .get(index + 1)
                .ok_or_else(|| CliError::Usage(format!("{argument} requires a value")))?;
            if value.starts_with("--") {
                return Err(CliError::Usage(format!("{argument} requires a value")));
            }

            if single.contains(&argument) {
                if parsed
                    .one
                    .insert(argument.to_owned(), value.clone())
                    .is_some()
                {
                    return Err(CliError::Usage(format!(
                        "{argument} may only be provided once"
                    )));
                }
            } else {
                parsed
                    .many
                    .entry(argument.to_owned())
                    .or_default()
                    .push(value.clone());
            }
            index += 2;
            continue;
        }

        return Err(CliError::Usage(format!(
            "unsupported option for StateMemory V2: {argument}"
        )));
    }

    Ok(parsed)
}

fn now_utc() -> String {
    let now: DateTime<Utc> = SystemTime::now().into();
    now.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn offset_from_history_start(history_start: Option<&str>) -> String {
    if let Some(value) = history_start {
        if let Ok(parsed) = DateTime::parse_from_rfc3339(value) {
            return parsed.format("%:z").to_string();
        }
    }

    Command::new("date")
        .arg("+%:z")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_owned())
        .filter(|value| value.len() == 6)
        .unwrap_or_else(|| "+00:00".to_owned())
}

fn count_eligible(events: &[Value], history_start: Option<&str>) -> Result<usize, CliError> {
    let Some(history_start) = history_start else {
        return Ok(events.len());
    };
    let boundary = DateTime::parse_from_rfc3339(history_start)
        .map_err(|_| CliError::Usage("history_start must be RFC3339".to_owned()))?;

    let mut eligible = 0;
    for event in events {
        let occurred_at = event
            .get("occurred_at")
            .and_then(Value::as_str)
            .ok_or_else(|| CliError::Usage("APT event missing occurred_at".to_owned()))?;
        let occurred = DateTime::parse_from_rfc3339(occurred_at)
            .map_err(|_| CliError::Usage("APT event has invalid occurred_at".to_owned()))?;
        if occurred >= boundary {
            eligible += 1;
        }
    }
    Ok(eligible)
}

fn execute_vault_verify(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(args, &["--config", "--generated-root"], &[], &[])?;
    let config = load_observer_config(
        options.one_path("--config").as_deref(),
        None,
        None,
        options.one_path("--generated-root").as_deref(),
        None,
    )?;

    let generated_root = options
        .one_path("--generated-root")
        .unwrap_or(config.generated_root);

    let report = crate::vault_verify::verify_vault(&generated_root)
        .map_err(|e| CliError::Usage(format!("vault verification failed: {e}")))?;

    Ok(CommandOutput {
        rendered_text: None,
        value: report.to_json(),
    })
}

fn execute_vault_init(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--vault",
            "--target",
            "--generated-root",
            "--profile",
        ],
        &[],
        &["--vault-only", "--no-obsidian"],
    )?;

    let mut config = load_observer_config(
        options.one_path("--config").as_deref(),
        None,
        None,
        options.one_path("--generated-root").as_deref(),
        None,
    )?;
    apply_cli_profile_override(&mut config, options.one("--profile"))?;

    let vault_root = if let Some(vault_path) = options
        .one_path("--vault")
        .or_else(|| options.one_path("--target"))
    {
        vault_path
    } else if let Some(gen_root) = options.one_path("--generated-root") {
        gen_root.parent().unwrap_or(&gen_root).to_path_buf()
    } else {
        config
            .generated_root
            .parent()
            .unwrap_or(&config.generated_root)
            .to_path_buf()
    };

    crate::config::assert_dev_isolation(&vault_root)?;
    crate::config::assert_dev_isolation(&vault_root.join("Generated"))?;

    let no_obsidian = options.flag("--no-obsidian");
    let result =
        crate::vault_provision::provision_vault(&vault_root, Some(&config.profiles), no_obsidian)
            .map_err(|e| CliError::Usage(format!("vault initialization failed: {e}")))?;

    Ok(CommandOutput {
        rendered_text: None,
        value: serde_json::to_value(&result).unwrap_or_else(|_| json!({"status": "success"})),
    })
}

fn execute_version(_args: &[String]) -> Result<CommandOutput, CliError> {
    Ok(CommandOutput {
        rendered_text: None,
        value: crate::doctor::get_version(),
    })
}

fn execute_status(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--profile",
            "--database",
            "--projects-root",
            "--generated-root",
            "--format",
        ],
        &[],
        &["--coverage"],
    )?;
    let format = parse_output_format(&options)?;
    let config_path = options.one_path("--config");
    let database = options.one_path("--database");
    let projects = options.one_path("--projects-root");
    let generated = options.one_path("--generated-root");

    let mut config = load_observer_config(
        config_path.as_deref(),
        database.as_deref(),
        projects.as_deref(),
        generated.as_deref(),
        None,
    )
    .map_err(|_| {
        CliError::Usage("evidence query configuration unavailable or invalid".to_owned())
    })?;

    crate::authorization::verify_config_source(&config)?;
    let admission = if options.flag("--coverage") {
        let authorizer = authorize_ordinary_query(&config, options.one("--profile"))?;
        config.set_explicit_profiles(authorizer.authorized_profiles().to_vec());
        Some(authorizer)
    } else if options.one("--profile").is_some() {
        return Err(CliError::Usage(
            "status --profile requires --coverage".into(),
        ));
    } else {
        None
    };
    let mut status = crate::doctor::get_status(&config)
        .map_err(|_| CliError::Usage("status read rejected".to_owned()))?;
    if let Some(authorizer) = admission {
        status["observation_coverage"] =
            observation_coverage(&config.database_path, authorizer.authorized_profiles());
        return finalize_ordinary_query_with_format("status", status, &authorizer, format);
    }
    crate::authorization::verify_config_source(&config)?;
    Ok(CommandOutput::formatted("status", status, format))
}

fn observation_coverage(database: &Path, profiles: &[crate::profile::Profile]) -> Value {
    match crate::correlation::coverage_limitations(database, profiles) {
        Ok(limitations) => {
            json!({"status":if limitations.is_empty(){"healthy"}else{"degraded"},"limitations":limitations})
        }
        Err(_) => json!({"status":"unavailable","reason_code":"coverage-read-unavailable"}),
    }
}

fn execute_doctor(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--database", "--config", "--profile", "--format"],
        &[],
        &[],
    )?;
    let format = parse_output_format(&options)?;
    if options.one("--config").is_none() && options.one("--profile").is_some() {
        return Err(CliError::Usage("doctor --profile requires --config".into()));
    }
    let database = options.one_path("--database");
    let admission = if let Some(config_path) = options.one_path("--config") {
        let config =
            load_observer_config(Some(&config_path), database.as_deref(), None, None, None)
                .map_err(|_| {
                    CliError::Usage("doctor configuration unavailable or invalid".into())
                })?;
        let authorizer = authorize_ordinary_query(&config, options.one("--profile"))?;
        Some((config, authorizer))
    } else {
        None
    };
    let database = admission
        .as_ref()
        .map(|(c, _)| c.database_path.clone())
        .or(database)
        .unwrap_or_else(default_database_path);
    let report = crate::doctor::run_doctor(&database)
        .map_err(|_| CliError::Usage("doctor check unavailable".into()))?;
    let mut value = report.to_json();
    if let Some((_, authorizer)) = admission {
        let coverage = observation_coverage(&database, authorizer.authorized_profiles());
        if coverage["status"] != "healthy" && value["status"] == "healthy" {
            value["status"] = json!("degraded");
        }
        value["observation_coverage"] = coverage;
        return finalize_ordinary_query_with_format("doctor", value, &authorizer, format);
    }
    Ok(CommandOutput::formatted("doctor", value, format))
}

fn execute_inventory(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--database", "--config", "--profile", "--limit", "--format"],
        &["--domain"],
        &[],
    )?;
    let format = parse_output_format(&options)?;
    let domains = options
        .many("--domain")
        .map(crate::computer_map::parse_domains)
        .transpose()
        .map_err(CliError::Usage)?;
    let limit_per_collection = options
        .one("--limit")
        .map(parse_collection_limit)
        .transpose()?;
    let config_path = options.one_path("--config");
    let db_override = options.one_path("--database");
    let cfg = load_observer_config(
        config_path.as_deref(),
        db_override.as_deref(),
        None,
        None,
        None,
    )
    .map_err(|_| {
        CliError::Usage("evidence query configuration unavailable or invalid".to_owned())
    })?;
    let database = cfg.database_path.clone();
    let authorizer = authorize_ordinary_query(&cfg, options.one("--profile"))?;
    let map_options = crate::computer_map::ComputerMapOptions {
        domains,
        limit_per_collection,
        profiles: Some(authorizer.authorized_profiles().to_vec()),
    };
    let inventory = crate::doctor::get_inventory_with_options(&database, &map_options)
        .map_err(|_| CliError::Usage("inventory evidence read rejected".to_owned()))?;
    finalize_ordinary_query_with_format("inventory", inventory, &authorizer, format)
}

fn format_doctor_error(err: &crate::doctor::DoctorError) -> String {
    match err {
        crate::doctor::DoctorError::Sqlite(_) => {
            "SQLite operation failed (details redacted)".to_string()
        }
        crate::doctor::DoctorError::Storage(crate::storage::StorageError::Sql(_)) => {
            "SQLite storage operation failed (details redacted)".to_string()
        }
        other => other.to_string(),
    }
}

fn execute_backup(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--database", "--destination", "--output", "--out"],
        &[],
        &["--allow-replace", "--replace"],
    )?;
    let database = options
        .one_path("--database")
        .unwrap_or_else(default_database_path);

    let destination = options
        .one_path("--destination")
        .or_else(|| options.one_path("--output"))
        .or_else(|| options.one_path("--out"))
        .unwrap_or_else(|| {
            let now: DateTime<Utc> = SystemTime::now().into();
            let timestamp = now.format("%Y%m%dT%H%M%SZ").to_string();
            let parent = database.parent().unwrap_or_else(|| Path::new("."));
            parent.join(format!("backups/statememory-{timestamp}.db"))
        });

    let allow_replace = options.flag("--allow-replace") || options.flag("--replace");
    let res = crate::doctor::backup_database(&database, &destination, allow_replace)
        .map_err(|e| CliError::Usage(format!("backup failed: {}", format_doctor_error(&e))))?;

    Ok(CommandOutput::json(res))
}

fn execute_restore(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &["--backup-path", "--backup", "--database", "--target"],
        &[],
        &["--allow-replace", "--replace"],
    )?;
    let backup_path = options
        .one_path("--backup-path")
        .or_else(|| options.one_path("--backup"))
        .ok_or_else(|| CliError::Usage("missing required option: --backup-path".to_string()))?;

    let allow_replace = options.flag("--allow-replace") || options.flag("--replace");

    let database = options
        .one_path("--target")
        .or_else(|| options.one_path("--database"))
        .unwrap_or_else(|| {
            let now: DateTime<Utc> = SystemTime::now().into();
            let timestamp = now.format("%Y%m%dT%H%M%SZ").to_string();
            let default_db = default_database_path();
            let parent = default_db.parent().unwrap_or_else(|| Path::new("."));
            parent.join(format!("statememory-restored-{timestamp}.db"))
        });

    let res = crate::doctor::restore_database(&backup_path, &database, allow_replace)
        .map_err(|e| CliError::Usage(format!("restore failed: {}", format_doctor_error(&e))))?;

    Ok(CommandOutput::json(res))
}

fn validate_target_pid(pid: i32) -> Result<(), CliError> {
    if pid <= 1 {
        return Err(CliError::Usage(format!("invalid PID {pid}: must be > 1")));
    }
    let self_pid = std::process::id() as i32;
    if pid == self_pid {
        return Err(CliError::Usage(format!(
            "invalid PID {pid}: cannot signal self"
        )));
    }

    #[cfg(unix)]
    {
        let ret = unsafe { libc::kill(pid, 0) };
        if ret != 0 {
            let err = std::io::Error::last_os_error();
            return Err(CliError::Usage(format!(
                "PID {pid} is not accessible: {err}"
            )));
        }

        #[cfg(target_os = "linux")]
        {
            let comm_path = format!("/proc/{pid}/comm");
            let cmdline_path = format!("/proc/{pid}/cmdline");
            let is_statememory = if let Ok(comm) = std::fs::read_to_string(&comm_path) {
                comm.contains("statememory")
            } else if let Ok(cmdline) = std::fs::read_to_string(&cmdline_path) {
                cmdline.contains("statememory")
            } else {
                false
            };
            if !is_statememory {
                return Err(CliError::Usage(format!(
                    "PID {pid} does not appear to be a statememory process"
                )));
            }
        }
    }

    Ok(())
}

fn resolve_control_socket_path(options: &ParsedOptions) -> Result<PathBuf, CliError> {
    if let Some(sock) = options.one_path("--socket") {
        return Ok(sock);
    }
    let runtime_dir = if let Some(rt) = options.one_path("--runtime-dir") {
        rt
    } else {
        match crate::ipc::secure_runtime_directory(None) {
            Ok(p) => p,
            Err(_) => {
                #[cfg(unix)]
                let uid = unsafe { libc::getuid() };
                #[cfg(not(unix))]
                let uid = 1000;
                PathBuf::from(format!("/run/user/{uid}/logiclab/statememory"))
            }
        }
    };
    Ok(runtime_dir.join("control.sock"))
}

fn execute_pause(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(args, &["--socket", "--runtime-dir", "--pid"], &[], &[])?;
    if let Some(pid_str) = options.one("--pid") {
        let pid: i32 = pid_str
            .parse()
            .map_err(|_| CliError::Usage(format!("invalid PID '{pid_str}': must be an integer")))?;
        validate_target_pid(pid)?;
    }
    let sock = resolve_control_socket_path(&options)?;
    let val = crate::control_server::send_control_command(&sock, "pause")
        .map_err(|err| CliError::Usage(format!("failed to pause via control socket: {err}")))?;
    OBSERVE_PAUSED.store(true, Ordering::Release);
    Ok(CommandOutput::json(val))
}

fn execute_resume(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(args, &["--socket", "--runtime-dir", "--pid"], &[], &[])?;
    if let Some(pid_str) = options.one("--pid") {
        let pid: i32 = pid_str
            .parse()
            .map_err(|_| CliError::Usage(format!("invalid PID '{pid_str}': must be an integer")))?;
        validate_target_pid(pid)?;
    }
    let sock = resolve_control_socket_path(&options)?;
    let val = crate::control_server::send_control_command(&sock, "resume")
        .map_err(|err| CliError::Usage(format!("failed to resume via control socket: {err}")))?;
    OBSERVE_PAUSED.store(false, Ordering::Release);
    Ok(CommandOutput::json(val))
}

fn execute_purge(args: &[String]) -> Result<CommandOutput, CliError> {
    let options = parse_options(
        args,
        &[
            "--config",
            "--database",
            "--generated-root",
            "--confirm-purge",
        ],
        &[],
        &[],
    )?;

    let confirm = options.one("--confirm-purge").ok_or_else(|| {
        CliError::Usage(
            "Purge requires explicit confirmation flag: --confirm-purge <name> (e.g. --confirm-purge statememory)".to_string(),
        )
    })?;

    if confirm != "statememory" && confirm != "all" {
        return Err(CliError::Usage(format!(
            "invalid purge confirmation '{confirm}'; expected '--confirm-purge statememory'"
        )));
    }

    let config = load_observer_config(
        options.one_path("--config").as_deref(),
        options.one_path("--database").as_deref(),
        None,
        options.one_path("--generated-root").as_deref(),
        None,
    )?;

    let database_path = options
        .one_path("--database")
        .unwrap_or(config.database_path);
    let generated_root = options
        .one_path("--generated-root")
        .unwrap_or(config.generated_root);

    // CRITICAL: assert isolation protection
    if crate::config::is_production_path(&database_path)
        || crate::config::is_production_path(&generated_root)
    {
        return Err(CliError::Usage(
            "Purge blocked: targets protected production path!".to_string(),
        ));
    }
    crate::config::assert_dev_isolation(&database_path)
        .map_err(|e| CliError::Usage(format!("Purge blocked by isolation guard: {e}")))?;
    crate::config::assert_dev_isolation(&generated_root)
        .map_err(|e| CliError::Usage(format!("Purge blocked by isolation guard: {e}")))?;

    let mut db_targets = Vec::new();
    for ext in ["", "-wal", "-shm"] {
        let p = if ext.is_empty() {
            database_path.clone()
        } else {
            database_path.with_file_name(format!(
                "{}{}",
                database_path
                    .file_name()
                    .and_then(|f| f.to_str())
                    .unwrap_or("statememory.db"),
                ext
            ))
        };
        crate::storage::validate_no_symlink_ancestors(&p)?;
        match fs::symlink_metadata(&p) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(CliError::Usage(format!(
                        "Purge blocked: '{}' must not be a symlink",
                        p.display()
                    )));
                }
                if !meta.file_type().is_file() {
                    return Err(CliError::Usage(format!(
                        "Purge blocked: '{}' must be a regular file",
                        p.display()
                    )));
                }
                crate::storage::ensure_owned_by_current_user(
                    &p,
                    "Purge blocked: target database artifact is not owned by the current user",
                )?;
                db_targets.push(p);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(CliError::Io(err)),
        }
    }

    // Acquire exclusive maintenance lock ensuring no resident or active operations
    let _maint_lock = crate::database_lock::acquire_maintenance_lock(&database_path, true)
        .map_err(|e| CliError::Usage(e.to_string()))?;

    let mut purged = Vec::new();

    // 1. Purge validated regular database files
    for p in db_targets {
        if p.exists() {
            fs::remove_file(&p).map_err(CliError::Io)?;
            purged.push(p.to_string_lossy().into_owned());
        }
    }

    // 2. Safely purge only verified StateMemory-generated files and empty generated dirs
    if generated_root.is_dir() {
        let purged_files =
            crate::generated_cleanup::safe_purge_generated_directory(&generated_root)
                .map_err(CliError::Io)?;
        for p in purged_files {
            purged.push(p.to_string_lossy().into_owned());
        }
    }

    Ok(CommandOutput {
        rendered_text: None,
        value: json!({
            "status": "purged",
            "database": database_path.to_string_lossy(),
            "generated_root": generated_root.to_string_lossy(),
            "purged_items": purged,
        }),
    })
}

fn usage() -> String {
    "StateMemory V2 commands:\n  \
statememoryd scan [--config PATH] [--database PATH] [--projects-root PATH] [--generated-root PATH] [--project-metadata PATH] [--observed-at RFC3339] [--profile LIST] [--dry-run] [--acknowledge-privacy]\n  \
statememoryd reconcile [--config PATH] [--database PATH] [--projects-root PATH] [--generated-root PATH] [--project-metadata PATH] [--observed-at RFC3339] [--mise-executable PATH] [--context-snapshot PATH] [--profile LIST] [--dry-run] [--acknowledge-privacy]\n  \
statememoryd reconstruct-apt [--config PATH] [--database PATH] [--apt-dir PATH | --apt-log PATH ...] [--utc-offset OFFSET] [--history-start RFC3339] [--recorded-at RFC3339] [--profile LIST] [--dry-run] [--acknowledge-privacy]\n  \
statememoryd history [--database PATH] [--config PATH] [--profile LIST] (--summary | --events [--since RFC3339] [--until RFC3339] [--limit N] [--project NAME] [--include-global-context]) [--format json|text]\n  \
statememoryd v2-history [--database PATH] [--config PATH] [--profile LIST] (--summary | --events [--since RFC3339] [--until RFC3339] [--limit N] [--project NAME] [--include-global-context]) [--format json|text]\n  \
statememoryd historical-inspect [--config PATH] [--database PATH] (--scope LIST | --unresolved | --all) [--surface summary|v2-summary|computer-map|events|states] [--limit N] [--audit-log PATH]\n  \
statememoryd computer-map [--database PATH] [--config PATH] [--profile LIST] [--domain LIST] [--limit N] [--format json|text]\n  \
statememoryd ai-context --project NAME --authorize-export [--config PATH] [--profile LIST] [--budget-bytes N] [--format json|prompt-safe]\n  \
statememoryd evidence-preview [--config PATH] [--profile LIST]\n  \
statememoryd core-preview [--config PATH] [--profile LIST] [--acknowledge-privacy]\n  \
statememoryd core-scan [--config PATH] [--database PATH] [--observed-at RFC3339] [--profile LIST] [--dry-run] [--acknowledge-privacy]\n  \
statememoryd developer-preview [--config PATH] [--database PATH] [--profile LIST] [--acknowledge-privacy]\n  \
statememoryd developer-scan [--config PATH] [--database PATH] [--observed-at RFC3339] [--profile LIST] [--dry-run] [--acknowledge-privacy]\n  \
statememoryd toolchain-preview [--config PATH] [--database PATH] [--mise-executable PATH] [--profile LIST] [--acknowledge-privacy]\n  \
statememoryd toolchain-scan [--config PATH] [--database PATH] [--observed-at RFC3339] [--mise-executable PATH] [--profile LIST] [--dry-run] [--acknowledge-privacy]\n  \
statememoryd context-preview [--config PATH] [--context-snapshot PATH] [--profile LIST] [--acknowledge-privacy]\n  \
statememoryd context-scan [--config PATH] [--database PATH] [--context-snapshot PATH] [--observed-at RFC3339] [--profile LIST] [--dry-run] [--acknowledge-privacy]\n  \
statememoryd project-checkpoint --project NAME [--config PATH] [--profile LIST] [--database PATH] [--format json|text] (--success-source explicit-user|build-passed|tests-passed|build-and-tests-passed [--observed-at RFC3339] | --latest | --diff-latest | --list [--limit N])\n  \
statememoryd project-outcome --project NAME --kind build|tests --status failed|degraded --source LABEL [--config PATH] [--profile LIST] [--database PATH] [--observed-at RFC3339]\n  \
statememoryd project-incidents --project NAME [--config PATH] [--profile LIST] [--database PATH] [--limit N] [--format json|text]\n  \
statememoryd project-diagnose --project NAME [--config PATH] [--profile LIST] [--database PATH] [--checkpoint-id ID] [--limit N] [--pre-failure-window-minutes N] [--format json|text]\n  \
statememoryd observe [--config PATH] [--database PATH] [--projects-root PATH] [--generated-root PATH] [--runtime-dir PATH] [--profile LIST] [--acknowledge-privacy]\n  \
statememoryd preflight [--prefix PATH] [--config PATH] [--unit-dir PATH] [--format json|text]\n  \
statememoryd privacy [--config PATH] [--profile LIST] [--format json|text]\n  \
statememoryd install [--binary PATH] [--prefix PATH] [--config PATH] [--database PATH] [--projects-root PATH] [--vault PATH] [--generated-root PATH] [--unit-dir PATH] [--interval-minutes N] [--profile LIST] [--enable-developer] [--acknowledge-privacy] [--no-obsidian] [--no-systemd] [--init-db] [--dry-run] [--format json|text]\n  \
statememoryd setup [--config PATH] [--database PATH] [--projects-root PATH] [--vault PATH] [--generated-root PATH] [--profile LIST] [--enable-developer] [--acknowledge-privacy] [--no-obsidian] [--format json|text]\n  \
statememoryd service <status|enable|disable|start|stop|restart> [--config PATH] [--unit-dir PATH] [--runtime-dir PATH] [--systemctl PATH] [--dry-run] [--format json|text]\n  \
statememoryd rollback [--prefix PATH] [--unit-dir PATH] [--format json|text]\n  \
statememoryd uninstall [--prefix PATH] [--config PATH] [--database PATH] [--generated-root PATH] [--unit-dir PATH] [--purge-data] [--remove-config] [--confirm-destructive TOKEN] [--dry-run] [--format json|text]\n  \
statememoryd systemd-install [--executable PATH] [--unit-dir PATH] [--interval-minutes N] [--config PATH] [--dry-run]\n  \
statememoryd vault-verify [--config PATH] [--generated-root PATH]\n  \
statememoryd vault-init [--vault PATH] [--config PATH] [--profile LIST] [--no-obsidian]\n  \
statememoryd version\n  \
statememoryd status [--config PATH] [--database PATH] [--coverage [--profile LIST]] [--format json|text]\n  \
statememoryd doctor [--database PATH] [--config PATH [--profile LIST]] [--format json|text]\n  \
statememoryd inventory [--database PATH] [--config PATH] [--profile LIST] [--domain LIST] [--limit N] [--format json|text]\n  \
statememoryd backup [--database PATH] [--destination PATH]\n  \
statememoryd restore --backup-path PATH [--database PATH]\n  \
statememoryd pause [--pid PID]\n  \
statememoryd resume [--pid PID]\n  \
statememoryd purge --confirm-purge statememory [--database PATH] [--generated-root PATH]\n  \
statememoryd help".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::put_observed_state;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn option_parser_rejects_duplicate_single_value_options() {
        let args = vec![
            "--database".to_owned(),
            "one".to_owned(),
            "--database".to_owned(),
            "two".to_owned(),
        ];
        assert!(parse_options(&args, &["--database"], &[], &[]).is_err());
    }

    fn seed_checkpoint_project(database: &Path) {
        initialize_database(database).unwrap();
        put_observed_state(
            database,
            "project",
            "demo",
            "2026-09-20T20:00:00Z",
            &json!({
                "name": "demo",
                "path": "/tmp/demo",
                "types": ["rust"],
                "git": {
                    "is_repo": true,
                    "branch": "main",
                    "head": "0123456789abcdef0123456789abcdef01234567",
                    "last_commit_at": "2026-09-20T19:59:00Z",
                    "remote": null,
                    "dirty": false
                }
            }),
        )
        .unwrap();
    }

    #[test]
    fn developer_preview_is_non_persistent() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:latest\n").unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        put_observed_state(
            &database,
            "project",
            "demo",
            "2026-09-20T20:00:00Z",
            &json!({
                "name": "demo",
                "path": project.to_string_lossy(),
                "types": ["rust"]
            }),
        )
        .unwrap();

        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let output = execute(&[
            "developer-preview".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--acknowledge-privacy".to_owned(),
        ])
        .unwrap();

        assert_eq!(output.value["persisted"], false);
        assert_eq!(output.value["profile"], "developer");
        let connection = rusqlite::Connection::open(&database).unwrap();
        let has_v2_states: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'v2_states')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!has_v2_states);
    }

    #[test]
    fn developer_scan_persists_v2_state_and_profile() {
        let root = tempdir().unwrap();
        let project = root.path().join("demo");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("Dockerfile"), "FROM rust:latest\n").unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();
        put_observed_state(
            &database,
            "project",
            "demo",
            "2026-09-20T20:00:00Z",
            &json!({
                "name": "demo",
                "path": project.to_string_lossy(),
                "types": ["rust"]
            }),
        )
        .unwrap();

        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let output = execute(&[
            "developer-scan".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--observed-at".to_owned(),
            "2026-09-20T20:05:00Z".to_owned(),
            "--profile".to_owned(),
            "core,developer".to_owned(),
            "--acknowledge-privacy".to_owned(),
        ])
        .unwrap();

        assert_eq!(output.value["persisted"], true);
        let snapshot_path = database.parent().unwrap().join("export/current-v2.json");
        let snapshot: Value = serde_json::from_slice(&fs::read(snapshot_path).unwrap()).unwrap();
        assert_eq!(snapshot["profiles"], json!(["core", "developer"]));
    }

    #[test]
    fn project_checkpoint_requires_explicit_success_source() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        let result = execute(&[
            "project-checkpoint".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
        ]);
        assert!(result.is_err());
    }

    #[test]
    fn project_checkpoint_record_and_latest_round_trip() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        let recorded = execute(&[
            "project-checkpoint".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
            "--success-source".to_owned(),
            "build-and-tests-passed".to_owned(),
            "--observed-at".to_owned(),
            "2026-09-20T20:05:00Z".to_owned(),
        ])
        .unwrap();
        assert_eq!(recorded.value["recorded"], true);
        assert_eq!(recorded.value["checkpoint"]["status"], "known_good");

        let latest = execute(&[
            "project-checkpoint".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
            "--latest".to_owned(),
        ])
        .unwrap();

        assert_eq!(
            latest.value["latest"]["checkpoint_id"],
            recorded.value["checkpoint"]["checkpoint_id"]
        );
    }

    #[test]
    fn project_checkpoint_diff_latest_reports_changes_without_causation_claim() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        execute(&[
            "project-checkpoint".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
            "--success-source".to_owned(),
            "tests-passed".to_owned(),
            "--observed-at".to_owned(),
            "2026-09-20T20:05:00Z".to_owned(),
        ])
        .unwrap();

        put_observed_state(
            &database,
            "project",
            "demo",
            "2026-09-20T20:06:00Z",
            &json!({
                "name": "demo",
                "path": "/tmp/demo",
                "types": ["rust"],
                "git": {
                    "is_repo": true,
                    "branch": "main",
                    "head": "fedcba9876543210fedcba9876543210fedcba98",
                    "last_commit_at": "2026-09-20T20:06:00Z",
                    "remote": null,
                    "dirty": false
                }
            }),
        )
        .unwrap();

        let output = execute(&[
            "project-checkpoint".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
            "--diff-latest".to_owned(),
        ])
        .unwrap();

        assert_eq!(output.value["diff"]["changed"], true);
        assert_eq!(output.value["diff"]["git_head_changed"], true);
        assert_eq!(output.value["diff"]["causation"], "not-inferred");
    }

    #[test]
    fn project_outcome_records_only_bounded_failure_metadata() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        let output = execute(&[
            "project-outcome".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
            "--kind".to_owned(),
            "tests".to_owned(),
            "--status".to_owned(),
            "failed".to_owned(),
            "--source".to_owned(),
            "cargo-test".to_owned(),
            "--observed-at".to_owned(),
            "2026-09-20T20:10:00Z".to_owned(),
        ])
        .unwrap();

        assert_eq!(output.value["recorded"], true);
        assert_eq!(output.value["outcome"]["kind"], "tests");
        assert_eq!(output.value["outcome"]["status"], "failed");
        assert_eq!(output.value["outcome"]["source_label"], "cargo-test");
    }

    #[test]
    fn project_outcome_rejects_free_form_source_text() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        let result = execute(&[
            "project-outcome".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
            "--kind".to_owned(),
            "build".to_owned(),
            "--status".to_owned(),
            "failed".to_owned(),
            "--source".to_owned(),
            "cargo build --all".to_owned(),
        ]);
        assert!(result.is_err());
    }

    #[test]
    fn project_diagnose_requires_known_good_checkpoint() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        let output = execute(&[
            "project-diagnose".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
        ])
        .unwrap();

        assert!(output.value["diagnostic"].is_null());
    }

    #[test]
    fn project_diagnose_reports_candidate_changes_without_causal_claim() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        execute(&[
            "project-checkpoint".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
            "--success-source".to_owned(),
            "tests-passed".to_owned(),
            "--observed-at".to_owned(),
            "2026-09-20T20:05:00Z".to_owned(),
        ])
        .unwrap();

        put_observed_state(
            &database,
            "project",
            "demo",
            "2026-09-20T20:06:00Z",
            &json!({
                "name": "demo",
                "path": "/tmp/demo",
                "types": ["rust"],
                "git": {
                    "is_repo": true,
                    "branch": "main",
                    "head": "fedcba9876543210fedcba9876543210fedcba98",
                    "last_commit_at": "2026-09-20T20:06:00Z",
                    "remote": null,
                    "dirty": false
                }
            }),
        )
        .unwrap();

        let output = execute(&[
            "project-diagnose".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
            "--limit".to_owned(),
            "16".to_owned(),
        ])
        .unwrap();

        assert_eq!(output.value["diagnostic"]["changed_since_known_good"], true);
        assert_eq!(output.value["diagnostic"]["causation"], "not-inferred");
        assert_eq!(output.value["diagnostic"]["diff"]["git_head_changed"], true);
    }

    #[test]
    fn project_incidents_lists_recovered_and_open_history() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        let first = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();
        record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:06:00Z",
                kind: ProjectOutcomeKind::Tests,
                status: ProjectOutcomeStatus::Failed,
                source_label: "cargo-test",
            },
        )
        .unwrap();
        let recovery = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:07:00Z",
                success_source: CheckpointSuccessSource::BuildAndTestsPassed,
            },
        )
        .unwrap();
        record_project_outcome(
            &database,
            ProjectOutcomeRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:08:00Z",
                kind: ProjectOutcomeKind::Build,
                status: ProjectOutcomeStatus::Failed,
                source_label: "cargo-build",
            },
        )
        .unwrap();

        let output = execute(&[
            "project-incidents".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "demo".to_owned(),
        ])
        .unwrap();

        let incidents = output.value["incidents"].as_array().unwrap();
        assert_eq!(incidents.len(), 2);
        assert_eq!(incidents[0]["state"], "open");
        assert_eq!(
            incidents[0]["anchor"]["checkpoint_id"],
            recovery.checkpoint_id
        );
        assert_eq!(incidents[1]["state"], "recovered");
        assert_eq!(incidents[1]["anchor"]["checkpoint_id"], first.checkpoint_id);
        assert_eq!(
            incidents[1]["recovery"]["checkpoint_id"],
            recovery.checkpoint_id
        );
        assert_eq!(output.value["causation"], "not-inferred");
    }

    #[test]
    fn project_incidents_rejects_invalid_limit() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        for value in ["0", "129", "not-a-number"] {
            let result = execute(&[
                "project-incidents".to_owned(),
                "--profile".to_owned(),
                "developer".to_owned(),
                "--database".to_owned(),
                database.to_string_lossy().into_owned(),
                "--project".to_owned(),
                "demo".to_owned(),
                "--limit".to_owned(),
                value.to_owned(),
            ]);
            assert!(result.is_err(), "{value}");
        }
    }

    #[test]
    fn project_diagnose_rejects_checkpoint_from_other_project() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);
        let checkpoint = record_project_checkpoint(
            &database,
            ProjectCheckpointRequest {
                project_id: "demo",
                observed_at: "2026-09-20T20:05:00Z",
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();

        put_observed_state(
            &database,
            "project",
            "other",
            "2026-09-20T20:06:00Z",
            &json!({
                "name": "other",
                "path": "/tmp/other",
                "types": ["rust"]
            }),
        )
        .unwrap();

        let result = execute(&[
            "project-diagnose".to_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--project".to_owned(),
            "other".to_owned(),
            "--checkpoint-id".to_owned(),
            checkpoint.checkpoint_id,
        ]);
        assert!(result.is_err());
    }

    #[test]
    fn project_diagnose_rejects_invalid_pre_failure_window() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        seed_checkpoint_project(&database);

        for value in ["0", "10081", "not-a-number"] {
            let result = execute(&[
                "project-diagnose".to_owned(),
                "--profile".to_owned(),
                "developer".to_owned(),
                "--database".to_owned(),
                database.to_string_lossy().into_owned(),
                "--project".to_owned(),
                "demo".to_owned(),
                "--pre-failure-window-minutes".to_owned(),
                value.to_owned(),
            ]);
            assert!(result.is_err(), "{value}");
        }
    }

    #[test]
    fn v2_history_summary_is_empty_without_initializing_extension_tables() {
        let root = tempdir().unwrap();
        let cfg = root.path().join("config.json");
        fs::write(
            &cfg,
            json!({"profiles":["core"], "first_run_notice_acknowledged":true,
                   "consented_profiles":["core"]})
            .to_string(),
        )
        .unwrap();
        let database = root.path().join("state/statememory.db");
        initialize_database(&database).unwrap();

        let output = execute(&[
            "v2-history".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--summary".to_owned(),
        ])
        .unwrap();

        assert_eq!(output.value["total"], 0);
        let connection = crate::storage::open_database_read_only(&database).unwrap();
        let v2_tables: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name LIKE 'v2_%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(v2_tables, 0, "summary must not initialize V2 tables");
    }

    #[test]
    fn core_scan_dry_run_is_non_persistent() {
        let root = tempdir().unwrap();
        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let database = root.path().join("state/statememory.db");
        let output = execute(&[
            "core-scan".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--profile".to_owned(),
            "core".to_owned(),
            "--acknowledge-privacy".to_owned(),
            "--dry-run".to_owned(),
        ])
        .unwrap();

        assert_eq!(output.value["persisted"], false);
        assert!(!database.exists());
    }

    #[test]
    fn core_preview_is_explicitly_non_persistent() {
        let root = tempdir().unwrap();
        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let output = execute(&[
            "core-preview".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--profile".to_owned(),
            "core".to_owned(),
            "--acknowledge-privacy".to_owned(),
        ])
        .unwrap();
        assert_eq!(output.value["authority"], "observation-only");
        assert_eq!(output.value["persisted"], false);
        assert_eq!(output.value["profile"], "core");
        assert!(output.value["collectors"].is_array());
    }

    #[test]
    fn reconcile_dry_run_is_non_persistent_and_names_adapter_boundaries() {
        let root = tempdir().unwrap();
        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let projects = root.path().join("Projects");
        fs::create_dir_all(projects.join("demo")).unwrap();
        let database = root.path().join("state/statememory.db");
        let generated = root.path().join("Generated");

        let missing_context = root.path().join("missing-context.json");
        let output = execute(&[
            "reconcile".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--projects-root".to_owned(),
            projects.to_string_lossy().into_owned(),
            "--generated-root".to_owned(),
            generated.to_string_lossy().into_owned(),
            "--context-snapshot".to_owned(),
            missing_context.to_string_lossy().into_owned(),
            "--observed-at".to_owned(),
            "2026-09-21T20:00:00Z".to_owned(),
            "--profile".to_owned(),
            "core,developer,personal-desktop,ai".to_owned(),
            "--acknowledge-privacy".to_owned(),
            "--dry-run".to_owned(),
        ])
        .unwrap();

        assert_eq!(output.value["persisted"], false);
        assert_eq!(output.value["overall_status"], "preview");
        assert_eq!(
            output.value["adapters"]["compatibility-v1"]["status"],
            "preview"
        );
        assert_eq!(output.value["adapters"]["core-v2"]["status"], "preview");
        assert_eq!(
            output.value["adapters"]["developer-v2"]["reason_code"],
            "database_absent"
        );
        assert_eq!(
            output.value["adapters"]["toolchain-v2"]["reason_code"],
            "database_absent"
        );
        assert_eq!(output.value["adapters"]["context-v2"]["status"], "preview");
        assert_eq!(
            output.value["adapters"]["context-v2"]["metrics"]["coverage_status"],
            "unavailable"
        );
        assert_eq!(
            output.value["adapters"]["snapshot-v2"]["reason_code"],
            "dry_run"
        );
        assert!(!database.exists());
        assert!(!generated.exists());
    }

    #[test]
    fn reconcile_rejects_invalid_timestamp_before_persistence() {
        let root = tempdir().unwrap();
        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let database = root.path().join("state/statememory.db");

        let result = execute(&[
            "reconcile".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--observed-at".to_owned(),
            "not-a-timestamp".to_owned(),
            "--acknowledge-privacy".to_owned(),
        ]);

        assert!(result.is_err());
        assert!(!database.exists());
    }

    #[test]
    fn reconstruct_apt_dry_run_does_not_create_database() {
        let root = tempdir().unwrap();
        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let log = root.path().join("history.log");
        fs::write(
            &log,
            "Start-Date: 2026-08-18  18:33:00\n\
Commandline: apt install alpha\n\
Install: alpha:amd64 (1.2.3)\n\
End-Date: 2026-08-18  18:33:04\n",
        )
        .unwrap();
        let database = root.path().join("state/statememory.db");
        let args = vec![
            "reconstruct-apt".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--apt-log".to_owned(),
            log.to_string_lossy().into_owned(),
            "--utc-offset".to_owned(),
            "-04:00".to_owned(),
            "--profile".to_owned(),
            "core".to_owned(),
            "--acknowledge-privacy".to_owned(),
            "--dry-run".to_owned(),
        ];

        let output = execute(&args).unwrap();
        assert_eq!(output.value["eligible"], 1);
        assert_eq!(output.value["dry_run"], true);
        assert!(!database.exists());
    }

    #[test]
    fn scan_dry_run_does_not_create_database() {
        let root = tempdir().unwrap();
        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let projects = root.path().join("Projects");
        fs::create_dir_all(projects.join("demo")).unwrap();
        let database = root.path().join("state/statememory.db");
        let generated = root.path().join("Generated");
        let args = vec![
            "scan".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--projects-root".to_owned(),
            projects.to_string_lossy().into_owned(),
            "--generated-root".to_owned(),
            generated.to_string_lossy().into_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--acknowledge-privacy".to_owned(),
            "--dry-run".to_owned(),
        ];

        let output = execute(&args).unwrap();
        assert_eq!(output.value["dry_run"], true);
        assert_eq!(output.value["projects"], 1);
        assert_eq!(output.value["changes"], 0);
        assert!(!database.exists());
    }

    #[test]
    fn scan_command_uses_explicit_paths_and_publishes_snapshot() {
        let root = tempdir().unwrap();
        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let projects = root.path().join("Projects");
        fs::create_dir_all(projects.join("demo")).unwrap();
        let database = root.path().join("state/statememory.db");
        let generated = root.path().join("Generated");
        let args = vec![
            "scan".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--projects-root".to_owned(),
            projects.to_string_lossy().into_owned(),
            "--generated-root".to_owned(),
            generated.to_string_lossy().into_owned(),
            "--profile".to_owned(),
            "core,developer,ai".to_owned(),
            "--acknowledge-privacy".to_owned(),
            "--observed-at".to_owned(),
            "2026-08-19T19:00:00Z".to_owned(),
        ];

        let output = execute(&args).unwrap();
        assert_eq!(output.value["projects"], 1);
        assert!(output.value["generated_files"].as_u64().unwrap_or(0) >= 8);
        assert!(database.exists());
        assert!(generated.join("Dashboard.md").exists());
        assert!(generated.join("Systems/BEAR Runtime.md").exists());
        assert!(database
            .parent()
            .unwrap()
            .join("export/current-v1.json")
            .exists());
    }

    #[test]
    fn scan_dry_run_rejects_invalid_project_metadata_without_persistence() {
        let root = tempdir().unwrap();
        let cfg = root.path().join("config.json");
        fs::write(&cfg, "{}").unwrap();
        let projects = root.path().join("Projects");
        fs::create_dir_all(&projects).unwrap();
        let database = root.path().join("state/statememory.db");
        let generated = root.path().join("Generated");
        let metadata = root.path().join("projects.json");
        fs::write(
            &metadata,
            r#"{"schema_version":1,"projects":{"demo":{"category":"Tools","status":"invalid"}}}"#,
        )
        .unwrap();

        let args = vec![
            "scan".to_owned(),
            "--config".to_owned(),
            cfg.to_string_lossy().into_owned(),
            "--database".to_owned(),
            database.to_string_lossy().into_owned(),
            "--projects-root".to_owned(),
            projects.to_string_lossy().into_owned(),
            "--generated-root".to_owned(),
            generated.to_string_lossy().into_owned(),
            "--project-metadata".to_owned(),
            metadata.to_string_lossy().into_owned(),
            "--profile".to_owned(),
            "developer".to_owned(),
            "--acknowledge-privacy".to_owned(),
            "--dry-run".to_owned(),
        ];

        assert!(matches!(
            execute(&args),
            Err(CliError::Scan(ScanError::ProjectMetadata(_)))
        ));
        assert!(!database.exists());
        assert!(!generated.exists());
    }

    #[test]
    fn version_subcommand_outputs_metadata_and_schema_versions() {
        let output = execute(&["version".to_owned()]).unwrap();
        assert_eq!(output.value["product"], "LogicLab StateMemory");
        assert_eq!(output.value["schema_versions"]["v1_schema_version"], 4);
        assert_eq!(output.value["schema_versions"]["v2_schema_version"], 4);
    }

    #[test]
    fn doctor_and_status_subcommands_execute_cleanly() {
        let _dependencies = crate::doctor::HealthyDependencies::new();
        let root = tempdir().unwrap();
        let db = root.path().join("test.db");
        initialize_database(&db).unwrap();
        crate::v2_storage::initialize_v2_extension(&db).unwrap();

        let doc_output = execute(&[
            "doctor".to_owned(),
            "--database".to_owned(),
            db.to_string_lossy().to_string(),
        ])
        .unwrap();
        assert_eq!(doc_output.value["status"], "healthy");

        let status_output = execute(&[
            "status".to_owned(),
            "--database".to_owned(),
            db.to_string_lossy().to_string(),
        ])
        .unwrap();
        assert_eq!(status_output.value["product"], "LogicLab StateMemory");
        assert_eq!(
            status_output.value["database_path"],
            db.to_string_lossy().as_ref()
        );
    }

    #[test]
    fn backup_and_restore_subcommands_cycle_cleanly() {
        let root = tempdir().unwrap();
        let src_db = root.path().join("source.db");
        let backup_file = root.path().join("backup.db");
        let restored_db = root.path().join("restored.db");

        initialize_database(&src_db).unwrap();
        crate::v2_storage::initialize_v2_extension(&src_db).unwrap();

        let backup_out = execute(&[
            "backup".to_owned(),
            "--database".to_owned(),
            src_db.to_string_lossy().to_string(),
            "--destination".to_owned(),
            backup_file.to_string_lossy().to_string(),
        ])
        .unwrap();
        assert_eq!(backup_out.value["status"], "success");
        assert!(backup_file.is_file());

        let restore_out = execute(&[
            "restore".to_owned(),
            "--backup-path".to_owned(),
            backup_file.to_string_lossy().to_string(),
            "--database".to_owned(),
            restored_db.to_string_lossy().to_string(),
        ])
        .unwrap();
        assert_eq!(restore_out.value["status"], "success");
        assert!(restored_db.is_file());
    }

    #[test]
    fn vault_verify_subcommand_checks_generated_root() {
        let root = tempdir().unwrap();
        let gen = root.path().join("Generated");
        fs::create_dir_all(&gen).unwrap();

        let note = "---\n\
sm_schema: \"statememory.obsidian.v1\"\n\
sm_source: \"statememory\"\n\
sm_generated: true\n\
sm_type: \"orientation\"\n\
sm_observed_at: \"2026-09-21T01:00:00Z\"\n\
---\n\n\
# Welcome\n";
        fs::write(gen.join("Start Here.md"), note).unwrap();

        let output = execute(&[
            "vault-verify".to_owned(),
            "--generated-root".to_owned(),
            gen.to_string_lossy().to_string(),
        ])
        .unwrap();

        assert_eq!(output.value["status"], "clean");
        assert_eq!(output.value["markdown_files"], 1);
        assert_eq!(output.value["valid_frontmatter_files"], 1);
    }

    #[test]
    fn vault_init_subcommand_provisions_new_vault() {
        let root = tempdir().unwrap();
        let vault = root.path().join("Vault");

        let output = execute(&[
            "vault-init".to_owned(),
            "--vault".to_owned(),
            vault.to_string_lossy().to_string(),
        ])
        .unwrap();

        assert_eq!(output.value["status"], "success");
        assert!(vault.join(".obsidian/graph.json").is_file());
        assert!(vault.join(".obsidian/app.json").is_file());
        assert!(vault.join("Generated/Start Here.md").is_file());
        assert!(vault.join("Generated/Computer Map.canvas").is_file());
    }

    #[test]
    fn pause_and_resume_subcommands_toggle_state() {
        let temp = tempdir().unwrap();
        let sock = temp.path().join("control.sock");
        let flag = std::sync::Arc::new(AtomicBool::new(false));
        let mut server =
            crate::control_server::ControlServer::new(sock.clone(), std::sync::Arc::clone(&flag));
        server.start().unwrap();

        let pause_out = execute(&[
            "pause".to_owned(),
            "--socket".to_owned(),
            sock.to_string_lossy().to_string(),
        ])
        .unwrap();
        assert_eq!(pause_out.value["status"], "ok");
        assert_eq!(pause_out.value["paused"], true);
        assert!(OBSERVE_PAUSED.load(Ordering::Acquire));
        assert!(flag.load(Ordering::Acquire));

        let resume_out = execute(&[
            "resume".to_owned(),
            "--socket".to_owned(),
            sock.to_string_lossy().to_string(),
        ])
        .unwrap();
        assert_eq!(resume_out.value["status"], "ok");
        assert_eq!(resume_out.value["paused"], false);
        assert!(!OBSERVE_PAUSED.load(Ordering::Acquire));
        assert!(!flag.load(Ordering::Acquire));

        server.close();
    }

    #[test]
    fn purge_subcommand_requires_confirmation_flag() {
        let root = tempdir().unwrap();
        let db = root.path().join("dev.db");
        let gen = root.path().join("Generated");

        // Missing --confirm-purge
        let err = execute(&[
            "purge".to_owned(),
            "--database".to_owned(),
            db.to_string_lossy().to_string(),
            "--generated-root".to_owned(),
            gen.to_string_lossy().to_string(),
        ])
        .unwrap_err();
        assert!(err.to_string().contains("requires explicit confirmation"));

        // Invalid --confirm-purge
        let err = execute(&[
            "purge".to_owned(),
            "--database".to_owned(),
            db.to_string_lossy().to_string(),
            "--generated-root".to_owned(),
            gen.to_string_lossy().to_string(),
            "--confirm-purge".to_owned(),
            "wrong".to_owned(),
        ])
        .unwrap_err();
        assert!(err.to_string().contains("invalid purge confirmation"));
    }

    #[test]
    fn purge_subcommand_rejects_protected_production_database() {
        let prod_db = expand_user_path(Path::new(
            "~/.local/state/logiclab/statememory/statememory.db",
        ));
        let root = tempdir().unwrap();
        let gen = root.path().join("Generated");

        let err = execute(&[
            "purge".to_owned(),
            "--database".to_owned(),
            prod_db.to_string_lossy().to_string(),
            "--generated-root".to_owned(),
            gen.to_string_lossy().to_string(),
            "--confirm-purge".to_owned(),
            "statememory".to_owned(),
        ])
        .unwrap_err();

        assert!(
            err.to_string().contains("protected production path")
                || err.to_string().contains("isolation guard")
        );
    }

    #[test]
    fn purge_subcommand_removes_database_and_generated_tree() {
        let root = tempdir().unwrap();
        let db = root.path().join("dev.db");
        let db_wal = root.path().join("dev.db-wal");
        let gen = root.path().join("Generated");
        fs::create_dir_all(&gen).unwrap();
        fs::write(&db, "test db").unwrap();
        fs::write(&db_wal, "test wal").unwrap();
        // StateMemory-owned note seeded via authoritative manifest
        let sm_note = gen.join("Note.md");
        crate::generated_manifest::publish_manifest_file(
            &gen,
            Path::new("Note.md"),
            b"---\nsm_schema: \"statememory.obsidian.v1\"\nsm_source: \"statememory\"\nsm_generated: true\n---\n# Note\n",
            "note:demo",
            "core",
            "2026-09-20T12:00:00Z",
        )
        .unwrap();
        // Foreign user note (even with forged frontmatter) must NOT be deleted
        let user_note = gen.join("UserNote.md");
        fs::write(&user_note, "# User personal thoughts").unwrap();

        assert!(db.exists());
        assert!(db_wal.exists());
        assert!(gen.exists());

        let out = execute(&[
            "purge".to_owned(),
            "--database".to_owned(),
            db.to_string_lossy().to_string(),
            "--generated-root".to_owned(),
            gen.to_string_lossy().to_string(),
            "--confirm-purge".to_owned(),
            "statememory".to_owned(),
        ])
        .unwrap();

        assert_eq!(out.value["status"], "purged");
        assert!(!db.exists());
        assert!(!db_wal.exists());
        // StateMemory note was purged, but user note was preserved!
        assert!(!sm_note.exists());
        assert!(user_note.exists());
        assert!(gen.exists());

        // Now remove the user note and purge again: owned manifest/content are removed while the
        // managed root and stable manifest lockfile remain to preserve lock-inode identity.
        let lock_file = gen.join(crate::generated_manifest::MANIFEST_LOCK_FILENAME);
        let lock_before = fs::metadata(&lock_file).unwrap();
        fs::remove_file(&user_note).unwrap();
        let out2 = execute(&[
            "purge".to_owned(),
            "--database".to_owned(),
            db.to_string_lossy().to_string(),
            "--generated-root".to_owned(),
            gen.to_string_lossy().to_string(),
            "--confirm-purge".to_owned(),
            "statememory".to_owned(),
        ])
        .unwrap();
        assert_eq!(out2.value["status"], "purged");
        assert!(gen.exists());
        assert!(!gen
            .join(crate::generated_manifest::MANIFEST_FILENAME)
            .exists());
        assert!(lock_file.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let lock_after = fs::metadata(&lock_file).unwrap();
            assert_eq!(lock_before.dev(), lock_after.dev());
            assert_eq!(lock_before.ino(), lock_after.ino());
        }
    }

    #[test]
    fn pause_and_resume_rejects_invalid_pids() {
        let err = execute(&["pause".to_owned(), "--pid".to_owned(), "1".to_owned()]).unwrap_err();
        assert!(err.to_string().contains("invalid PID 1: must be > 1"));

        let self_pid = std::process::id();
        let err_self =
            execute(&["pause".to_owned(), "--pid".to_owned(), self_pid.to_string()]).unwrap_err();
        assert!(err_self.to_string().contains("cannot signal self"));

        let err_resume =
            execute(&["resume".to_owned(), "--pid".to_owned(), "0".to_owned()]).unwrap_err();
        assert!(err_resume
            .to_string()
            .contains("invalid PID 0: must be > 1"));
    }

    #[test]
    fn pause_and_resume_without_daemon_fails_safely() {
        let temp = tempdir().unwrap();
        let nonexistent_sock = temp.path().join("nonexistent.sock");
        let err = execute(&[
            "pause".to_owned(),
            "--socket".to_owned(),
            nonexistent_sock.to_string_lossy().to_string(),
        ])
        .unwrap_err();
        assert!(err
            .to_string()
            .contains("failed to pause via control socket"));
    }

    #[test]
    fn backup_and_restore_cli_replace_flags_and_safe_defaults() {
        let root = tempdir().unwrap();
        let src_db = root.path().join("source.db");
        let backup_file = root.path().join("backup.db");
        let target_db = root.path().join("restored.db");

        crate::storage::initialize_database(&src_db).unwrap();
        crate::v2_storage::initialize_v2_extension(&src_db).unwrap();

        // Backup
        let backup_out = execute(&[
            "backup".to_owned(),
            "--database".to_owned(),
            src_db.to_string_lossy().to_string(),
            "--destination".to_owned(),
            backup_file.to_string_lossy().to_string(),
        ])
        .unwrap();
        assert_eq!(backup_out.value["status"], "success");

        // Backup fails on duplicate destination without --allow-replace
        let dup_err = execute(&[
            "backup".to_owned(),
            "--database".to_owned(),
            src_db.to_string_lossy().to_string(),
            "--destination".to_owned(),
            backup_file.to_string_lossy().to_string(),
        ])
        .unwrap_err();
        assert!(dup_err.to_string().contains("already exists"));

        // Backup succeeds with --allow-replace
        let replace_out = execute(&[
            "backup".to_owned(),
            "--database".to_owned(),
            src_db.to_string_lossy().to_string(),
            "--destination".to_owned(),
            backup_file.to_string_lossy().to_string(),
            "--allow-replace".to_owned(),
        ])
        .unwrap();
        assert_eq!(replace_out.value["status"], "success");

        // Restore to explicit target
        let restore_out = execute(&[
            "restore".to_owned(),
            "--backup-path".to_owned(),
            backup_file.to_string_lossy().to_string(),
            "--target".to_owned(),
            target_db.to_string_lossy().to_string(),
        ])
        .unwrap();
        assert_eq!(restore_out.value["status"], "success");

        // Restore fails on duplicate target without --allow-replace
        let dup_restore_err = execute(&[
            "restore".to_owned(),
            "--backup-path".to_owned(),
            backup_file.to_string_lossy().to_string(),
            "--target".to_owned(),
            target_db.to_string_lossy().to_string(),
        ])
        .unwrap_err();
        assert!(dup_restore_err.to_string().contains("already exists"));

        // Restore succeeds with --allow-replace
        let replace_restore_out = execute(&[
            "restore".to_owned(),
            "--backup-path".to_owned(),
            backup_file.to_string_lossy().to_string(),
            "--target".to_owned(),
            target_db.to_string_lossy().to_string(),
            "--allow-replace".to_owned(),
        ])
        .unwrap();
        assert_eq!(replace_restore_out.value["status"], "success");
        assert!(replace_restore_out.value["rollback_path"].is_string());
    }

    #[test]
    fn vault_init_cli_supports_no_obsidian_flag() {
        let root = tempdir().unwrap();
        let vault = root.path().join("Vault");

        let out = execute(&[
            "vault-init".to_owned(),
            "--vault".to_owned(),
            vault.to_string_lossy().to_string(),
            "--no-obsidian".to_owned(),
        ])
        .unwrap();
        assert_eq!(out.value["status"], "success");
        assert!(!vault.join(".obsidian").exists());
        assert!(vault.join("Generated/Start Here.md").is_file());
    }
}

#[cfg(test)]
mod standalone_preview_publication_tests_03b02 {
    use super::*;
    #[test]
    fn common_final_gate_preserves_override_and_rejects_policy_changes() {
        for surface in [
            "core-preview",
            "developer-preview",
            "toolchain-preview",
            "context-preview",
        ] {
            for mutation in ["unchanged", "reduced", "missing", "malformed"] {
                let temp = tempfile::tempdir().unwrap();
                let root = temp.path();
                let path = root.join("policy.json");
                let mut value = json!({"database_path":root.join("state/db"),"projects_root":root.join("projects"),"generated_root":root.join("generated"),"project_metadata_path":root.join("meta.json"),"profiles":[],"first_run_notice_acknowledged":true,"consented_profiles":["developer"]});
                std::fs::write(&path, value.to_string()).unwrap();
                let args = vec![
                    "--config".into(),
                    path.to_string_lossy().into_owned(),
                    "--profile".into(),
                    "developer".into(),
                ];
                let options = parse_options(&args, &["--config", "--profile"], &[], &[]).unwrap();
                let (config, auth) =
                    authorize_direct_collector(&options, None, CollectorId::DeveloperDescriptorsV2)
                        .unwrap();
                match mutation {
                    "reduced" => {
                        value["consented_profiles"] = json!([]);
                        std::fs::write(&path, value.to_string()).unwrap();
                    }
                    "missing" => std::fs::remove_file(&path).unwrap(),
                    "malformed" => std::fs::write(&path, "invalid").unwrap(),
                    _ => (),
                }
                let result = finalize_direct_preview(
                    &options,
                    &config,
                    &auth,
                    json!({"surface":surface,"synthetic_evidence":"canary"}),
                );
                assert_eq!(
                    result.is_ok(),
                    mutation == "unchanged",
                    "{surface} {mutation}"
                );
                assert!(
                    !config.database_path.exists(),
                    "preview gate must not write storage"
                );
            }
        }
    }
}
