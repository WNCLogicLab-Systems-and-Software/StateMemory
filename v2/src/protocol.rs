use crate::coverage::{CoverageStatus, DeliveryMode};
use chrono::DateTime;
use serde_json::{Map, Value};
use std::fmt;

pub const SCHEMA_VERSION: u64 = 1;
pub const LIVE_SCHEMA_VERSION: u64 = 2;
pub const MAX_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_LIVE_EVENT_BYTES: usize = 64 * 1024;
pub const MAX_BEAR_PROVENANCE_BYTES: usize = 64 * 1024;
pub const MAX_ACK_BYTES: usize = 4 * 1024;
pub const MAX_SUBJECT_BYTES: usize = 512;
pub const MAX_TEXT_BYTES: usize = 512;
pub const MAX_PATH_BYTES: usize = 4096;
pub const MAX_REASON_CODE_BYTES: usize = 128;
pub const MAX_STATE_RECORDS_PER_CATEGORY: usize = 25_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolValidationError {
    pub code: &'static str,
    pub field: Option<String>,
}

impl ProtocolValidationError {
    fn new(code: &'static str) -> Self {
        Self { code, field: None }
    }

    fn field(code: &'static str, field: impl Into<String>) -> Self {
        Self {
            code,
            field: Some(field.into()),
        }
    }
}

impl fmt::Display for ProtocolValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.field {
            Some(field) => write!(formatter, "{}: {}", self.code, field),
            None => formatter.write_str(self.code),
        }
    }
}

impl std::error::Error for ProtocolValidationError {}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedBearEvent {
    pub event_id: String,
    pub origin: String,
    pub occurred_at: String,
    pub category: String,
    pub event_type: String,
    pub subject: String,
    pub details: Map<String, Value>,
}

impl ValidatedBearEvent {
    pub fn to_wire(&self) -> Value {
        serde_json::json!({
            "protocol": "bear-provenance",
            "schema_version": 1,
            "event_id": self.event_id,
            "origin": self.origin,
            "occurred_at": self.occurred_at,
            "category": self.category,
            "event_type": self.event_type,
            "subject": self.subject,
            "details": self.details,
        })
    }
}

pub fn canonical_json_bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("serde_json::Value must serialize")
}

pub fn validate_snapshot(snapshot: &Value) -> Result<(), ProtocolValidationError> {
    let root = mapping(snapshot, "snapshot")?;
    require_protocol(root, "logiclab-statememory")?;
    require_schema1(root)?;

    for field in [
        "snapshot_id",
        "revision",
        "generated_at",
        "coverage",
        "states",
    ] {
        require(root, field)?;
    }

    bounded_text(require(root, "snapshot_id")?, "snapshot_id", MAX_TEXT_BYTES)?;
    nonnegative_int(require(root, "revision")?, "revision")?;
    rfc3339(require(root, "generated_at")?, "generated_at")?;

    let coverage = mapping(require(root, "coverage")?, "coverage")?;
    for (collector_id, raw) in coverage {
        validate_text(collector_id, "collector_id", MAX_TEXT_BYTES)?;
        let item = mapping(raw, &format!("coverage.{collector_id}"))?;
        let delivery = bounded_text(
            require(item, "delivery_mode")?,
            "delivery_mode",
            MAX_TEXT_BYTES,
        )?;
        DeliveryMode::parse(delivery)
            .map_err(|_| ProtocolValidationError::new("invalid_delivery_mode"))?;
        let status = bounded_text(
            require(item, "coverage_status")?,
            "coverage_status",
            MAX_TEXT_BYTES,
        )?;
        CoverageStatus::parse(status)
            .map_err(|_| ProtocolValidationError::new("invalid_coverage_status"))?;

        if let Some(value) = item.get("last_success_at") {
            if !value.is_null() {
                rfc3339(value, "last_success_at")?;
            }
        }
        if let Some(value) = item.get("reason_code") {
            if !value.is_null() {
                bounded_text(value, "reason_code", MAX_REASON_CODE_BYTES)?;
            }
        }
    }

    let states = mapping(require(root, "states")?, "states")?;
    for category in [
        "system",
        "software",
        "runtimes",
        "projects",
        "git",
        "environments",
    ] {
        let records = require(states, category)?
            .as_array()
            .ok_or_else(|| ProtocolValidationError::new("invalid_state_collection"))?;
        if records.len() > MAX_STATE_RECORDS_PER_CATEGORY {
            return Err(ProtocolValidationError::new("too_many_state_records"));
        }
        if matches!(category, "system" | "software") && !records.is_empty() {
            return Err(ProtocolValidationError::new("unsupported_state_category"));
        }
        for record in records {
            match category {
                "runtimes" => validate_evidence_record(record, validate_runtime_state)?,
                "projects" => validate_evidence_record(record, validate_project_state)?,
                "git" => validate_evidence_record(record, validate_git_state)?,
                "environments" => validate_evidence_record(record, validate_environment_state)?,
                _ => {}
            }
        }
    }

    if canonical_json_bytes(snapshot).len() > MAX_SNAPSHOT_BYTES {
        return Err(ProtocolValidationError::new("snapshot_too_large"));
    }
    Ok(())
}

pub fn validate_live_event(event: &Value) -> Result<(), ProtocolValidationError> {
    if canonical_json_bytes(event).len() > MAX_LIVE_EVENT_BYTES {
        return Err(ProtocolValidationError::new("live_event_too_large"));
    }

    let root = mapping(event, "live_event")?;
    require_protocol(root, "logiclab-statememory-event")?;
    let schema = require(root, "schema_version")?;
    match schema.as_u64() {
        Some(SCHEMA_VERSION) | Some(LIVE_SCHEMA_VERSION) => {}
        Some(_) => return Err(ProtocolValidationError::new("incompatible_schema")),
        None => return Err(ProtocolValidationError::new("invalid_schema")),
    }

    for field in [
        "event_id",
        "revision",
        "origin",
        "occurred_at",
        "observed_at",
        "category",
        "event_type",
        "subject",
        "confidence",
        "before",
        "after",
    ] {
        require(root, field)?;
    }

    if require(root, "origin")?.as_str() != Some("statememory") {
        return Err(ProtocolValidationError::new("invalid_origin"));
    }

    bounded_text(require(root, "event_id")?, "event_id", MAX_TEXT_BYTES)?;
    let revision = nonnegative_int(require(root, "revision")?, "revision")?;
    if schema.as_u64() == Some(LIVE_SCHEMA_VERSION) {
        let expected_id = format!("sm-visible-{revision}");
        if revision == 0 || require(root, "event_id")?.as_str() != Some(expected_id.as_str()) {
            return Err(ProtocolValidationError::new(
                "invalid_visible_event_identity",
            ));
        }
    }
    rfc3339(require(root, "occurred_at")?, "occurred_at")?;
    rfc3339(require(root, "observed_at")?, "observed_at")?;
    let category = bounded_text(require(root, "category")?, "category", MAX_TEXT_BYTES)?;
    bounded_text(require(root, "event_type")?, "event_type", MAX_TEXT_BYTES)?;
    bounded_text(require(root, "subject")?, "subject", MAX_SUBJECT_BYTES)?;
    bounded_text(require(root, "confidence")?, "confidence", MAX_TEXT_BYTES)?;

    for field in ["before", "after"] {
        let value = require(root, field)?;
        if value.is_null() {
            continue;
        }
        let object = mapping(value, field)?;
        match category {
            "git" => validate_git_state(object)?,
            "project" => validate_project_state(object)?,
            "runtime" => validate_runtime_state(object)?,
            "environment" => validate_environment_state(object)?,
            _ => return Err(ProtocolValidationError::new("invalid_event_category")),
        }
    }

    if !matches!(category, "git" | "project" | "runtime" | "environment") {
        return Err(ProtocolValidationError::new("invalid_event_category"));
    }
    Ok(())
}

pub fn validate_bear_provenance(
    event: &Value,
) -> Result<ValidatedBearEvent, ProtocolValidationError> {
    if canonical_json_bytes(event).len() > MAX_BEAR_PROVENANCE_BYTES {
        return Err(ProtocolValidationError::new("bear_provenance_too_large"));
    }

    let root = mapping(event, "bear_provenance")?;
    require_protocol(root, "bear-provenance")?;
    require_schema1(root)?;
    for field in [
        "event_id",
        "origin",
        "occurred_at",
        "category",
        "event_type",
        "subject",
        "details",
    ] {
        require(root, field)?;
    }

    if require(root, "origin")?.as_str() != Some("bear") {
        return Err(ProtocolValidationError::new("invalid_origin"));
    }

    let event_id = bounded_text(require(root, "event_id")?, "event_id", MAX_TEXT_BYTES)?.to_owned();
    let occurred_at = rfc3339(require(root, "occurred_at")?, "occurred_at")?.to_owned();
    let category = bounded_text(require(root, "category")?, "category", MAX_TEXT_BYTES)?.to_owned();
    let event_type =
        bounded_text(require(root, "event_type")?, "event_type", MAX_TEXT_BYTES)?.to_owned();
    let subject = bounded_text(require(root, "subject")?, "subject", MAX_SUBJECT_BYTES)?.to_owned();
    let details = mapping(require(root, "details")?, "details")?;

    if event_type == "user_action.rejected" {
        for key in root.keys() {
            if !matches!(
                key.as_str(),
                "protocol"
                    | "schema_version"
                    | "event_id"
                    | "origin"
                    | "occurred_at"
                    | "category"
                    | "event_type"
                    | "subject"
                    | "details"
            ) {
                return Err(ProtocolValidationError::new("unknown_bear_field"));
            }
        }
    }

    let schema = bear_schema(&event_type)
        .ok_or_else(|| ProtocolValidationError::new("unsupported_bear_event_type"))?;
    if category != schema.category {
        return Err(ProtocolValidationError::new("invalid_bear_category"));
    }

    for key in details.keys() {
        if is_forbidden_detail_key(key) {
            return Err(ProtocolValidationError::new("forbidden_field"));
        }
    }

    for key in details.keys() {
        if !schema
            .required
            .iter()
            .chain(schema.optional.iter())
            .any(|spec| spec.name == key)
        {
            return Err(ProtocolValidationError::new("unknown_detail_field"));
        }
    }

    for spec in &schema.required {
        if !details.contains_key(spec.name) {
            return Err(ProtocolValidationError::new("missing_detail_field"));
        }
    }

    for spec in schema.required.iter().chain(schema.optional.iter()) {
        if let Some(value) = details.get(spec.name) {
            validate_detail_value(spec.name, value, spec.kind)?;
        }
    }

    validate_bear_event_semantics(&event_type, &subject, details)?;

    Ok(ValidatedBearEvent {
        event_id,
        origin: "bear".to_owned(),
        occurred_at,
        category,
        event_type,
        subject,
        details: details.clone(),
    })
}

fn validate_bear_event_semantics(
    event_type: &str,
    subject: &str,
    details: &Map<String, Value>,
) -> Result<(), ProtocolValidationError> {
    if event_type == "window.focus" {
        validate_window_focus_provenance(subject, details)?;
    }
    if event_type == "user_action.rejected" {
        validate_user_action_rejection_provenance(subject, details)?;
    }
    Ok(())
}

// Kept in agreement with BEAR's pre-effect rejection vocabulary. A failure
// after an attempted launch cannot truthfully be represented as a rejection.
const USER_ACTION_REJECTION_REASONS: [&str; 23] = [
    "boottime_unavailable",
    "stale_request",
    "future_request",
    "request_predates_process",
    "replayed_request",
    "invalid_user_intent",
    "requester_identity_unavailable",
    "requester_policy_unconfigured",
    "requester_not_trusted",
    "application_adapter_unavailable",
    "application_adapter_malformed",
    "application_adapter_failed",
    "application_id_mismatch",
    "application_ineligible",
    "stale_target",
    "window_id_mismatch",
    "window_ineligible",
    "context_change_required",
    "context_changed_unexpectedly",
    "window_adapter_unavailable",
    "window_adapter_malformed",
    "window_adapter_failed",
    "operation_invariant_failed",
];

fn validate_user_action_rejection_provenance(
    subject: &str,
    details: &Map<String, Value>,
) -> Result<(), ProtocolValidationError> {
    let action = details.get("action").and_then(Value::as_str);
    if !matches!(
        action,
        Some("application.launch" | "window.focus" | "unsupported")
    ) {
        return Err(ProtocolValidationError::field(
            "invalid_detail_value",
            "action",
        ));
    }
    if Some(subject) != action {
        return Err(ProtocolValidationError::field(
            "invalid_detail_value",
            "subject",
        ));
    }
    if details.get("outcome").and_then(Value::as_str) != Some("rejected") {
        return Err(ProtocolValidationError::field(
            "invalid_detail_value",
            "outcome",
        ));
    }
    if !details
        .get("reason_code")
        .and_then(Value::as_str)
        .is_some_and(|reason| USER_ACTION_REJECTION_REASONS.contains(&reason))
    {
        return Err(ProtocolValidationError::field(
            "invalid_detail_value",
            "reason_code",
        ));
    }
    Ok(())
}

fn validate_window_focus_provenance(
    subject: &str,
    details: &Map<String, Value>,
) -> Result<(), ProtocolValidationError> {
    let application = details
        .get("application")
        .and_then(Value::as_str)
        .ok_or_else(|| ProtocolValidationError::field("invalid_detail_value", "application"))?;
    if !canonical_application_identity(application) {
        return Err(ProtocolValidationError::field(
            "invalid_detail_value",
            "application",
        ));
    }

    let window_id = details
        .get("window_id")
        .and_then(Value::as_str)
        .ok_or_else(|| ProtocolValidationError::field("invalid_detail_value", "window_id"))?;
    if !canonical_kwin_window_id(window_id) {
        return Err(ProtocolValidationError::field(
            "invalid_detail_value",
            "window_id",
        ));
    }

    if details.get("outcome").and_then(Value::as_str) != Some("succeeded") {
        return Err(ProtocolValidationError::field(
            "invalid_detail_value",
            "outcome",
        ));
    }
    if details.get("authority").and_then(Value::as_str) != Some("explicit-user-request") {
        return Err(ProtocolValidationError::field(
            "invalid_detail_value",
            "authority",
        ));
    }
    if subject != application {
        return Err(ProtocolValidationError::field(
            "invalid_detail_value",
            "subject",
        ));
    }

    Ok(())
}

fn canonical_application_identity(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && trimmed == value
        && trimmed.chars().count() <= 256
        && !trimmed.chars().any(char::is_control)
        && !trimmed.contains('/')
        && !trimmed.contains('\\')
        && !trimmed.contains("://")
        && !trimmed.chars().any(|ch| {
            matches!(ch, ';' | '|' | '&' | '<' | '>') || matches!(u32::from(ch), 0x24 | 0x60)
        })
}

fn canonical_kwin_window_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }

    bytes.iter().enumerate().all(|(index, byte)| match index {
        8 | 13 | 18 | 23 => *byte == b'-',
        _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(byte),
    })
}

fn validate_evidence_record(
    record: &Value,
    state_validator: fn(&Map<String, Value>) -> Result<(), ProtocolValidationError>,
) -> Result<(), ProtocolValidationError> {
    let item = mapping(record, "state_record")?;
    for field in [
        "subject",
        "observed_at",
        "source",
        "confidence",
        "delivery_mode",
        "state",
    ] {
        require(item, field)?;
    }

    bounded_text(require(item, "subject")?, "subject", MAX_SUBJECT_BYTES)?;
    rfc3339(require(item, "observed_at")?, "observed_at")?;
    bounded_text(require(item, "source")?, "source", MAX_TEXT_BYTES)?;
    bounded_text(require(item, "confidence")?, "confidence", MAX_TEXT_BYTES)?;
    let mode = bounded_text(
        require(item, "delivery_mode")?,
        "delivery_mode",
        MAX_TEXT_BYTES,
    )?;
    DeliveryMode::parse(mode).map_err(|_| ProtocolValidationError::new("invalid_delivery_mode"))?;

    state_validator(mapping(require(item, "state")?, "state")?)
}

fn validate_project_state(state: &Map<String, Value>) -> Result<(), ProtocolValidationError> {
    reject_unknown_fields(state, &["name", "path", "types"])?;
    bounded_text(require(state, "name")?, "project.name", MAX_SUBJECT_BYTES)?;
    bounded_text(require(state, "path")?, "project.path", MAX_PATH_BYTES)?;

    let types = require(state, "types")?
        .as_array()
        .ok_or_else(|| ProtocolValidationError::new("invalid_project_types"))?;
    if types.len() > 32 {
        return Err(ProtocolValidationError::new("invalid_project_types"));
    }
    for value in types {
        bounded_text(value, "project.type", MAX_TEXT_BYTES)?;
    }
    Ok(())
}

fn validate_git_state(state: &Map<String, Value>) -> Result<(), ProtocolValidationError> {
    reject_unknown_fields(
        state,
        &[
            "is_repo",
            "branch",
            "head",
            "last_commit_at",
            "remote",
            "dirty",
            "detached",
            "is_worktree",
            "common_dir",
            "git_dir",
            "probe_status",
            "probe_error",
        ],
    )?;
    let is_repo_valid = matches!(
        state.get("is_repo"),
        Some(Value::Bool(_)) | Some(Value::Null) | None
    );
    let dirty_valid = matches!(
        state.get("dirty"),
        Some(Value::Bool(_)) | Some(Value::Null) | None
    );
    if !is_repo_valid || !dirty_valid {
        return Err(ProtocolValidationError::new("invalid_git_state"));
    }

    for field in ["branch", "remote"] {
        if let Some(value) = state.get(field) {
            if !value.is_null() {
                bounded_text(value, &format!("git.{field}"), MAX_PATH_BYTES)?;
            }
        }
    }

    if let Some(value) = state.get("head") {
        if !value.is_null() {
            let head = bounded_text(value, "git.head", 64)?;
            if head.len() != 40 || !head.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(ProtocolValidationError::new("invalid_git_head"));
            }
        }
    }

    if let Some(value) = state.get("last_commit_at") {
        if !value.is_null() {
            rfc3339(value, "git.last_commit_at")?;
        }
    }
    Ok(())
}

fn validate_runtime_state(state: &Map<String, Value>) -> Result<(), ProtocolValidationError> {
    reject_unknown_fields(
        state,
        &[
            "name",
            "version",
            "executable_path",
            "real_path",
            "manager",
            "source",
            "scope",
            "project",
            "active_on_path",
        ],
    )?;
    bounded_text(require(state, "name")?, "runtime.name", MAX_TEXT_BYTES)?;

    for field in ["version", "manager", "source", "scope", "project"] {
        if let Some(value) = state.get(field) {
            if !value.is_null() {
                bounded_text(value, &format!("runtime.{field}"), MAX_TEXT_BYTES)?;
            }
        }
    }
    for field in ["executable_path", "real_path"] {
        if let Some(value) = state.get(field) {
            if !value.is_null() {
                bounded_text(value, &format!("runtime.{field}"), MAX_PATH_BYTES)?;
            }
        }
    }
    if !matches!(state.get("active_on_path"), Some(Value::Bool(_))) {
        return Err(ProtocolValidationError::new("invalid_runtime_state"));
    }
    Ok(())
}

fn validate_environment_state(state: &Map<String, Value>) -> Result<(), ProtocolValidationError> {
    reject_unknown_fields(
        state,
        &[
            "project",
            "project_path",
            "descriptor_path",
            "size",
            "sha256",
            "requirements",
        ],
    )?;

    bounded_text(
        require(state, "project")?,
        "environment.project",
        MAX_SUBJECT_BYTES,
    )?;
    bounded_text(
        require(state, "project_path")?,
        "environment.project_path",
        MAX_PATH_BYTES,
    )?;
    bounded_text(
        require(state, "descriptor_path")?,
        "environment.descriptor_path",
        MAX_PATH_BYTES,
    )?;
    nonnegative_int(require(state, "size")?, "environment.size")?;

    let digest = bounded_text(require(state, "sha256")?, "environment.sha256", 64)?;
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ProtocolValidationError::new("invalid_environment_sha256"));
    }

    let requirements = match state.get("requirements") {
        Some(value) => mapping(value, "environment.requirements")?,
        None => return Ok(()),
    };
    for (key, value) in requirements {
        if !matches!(key.as_str(), "node" | "python" | "rust" | "godot") {
            return Err(ProtocolValidationError::new(
                "invalid_environment_requirement",
            ));
        }
        bounded_text(
            value,
            &format!("environment.requirements.{key}"),
            MAX_TEXT_BYTES,
        )?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum DetailKind {
    Text,
    Reason,
    Int,
    Bool,
    TextList,
}

#[derive(Debug, Clone)]
struct FieldSpec {
    name: &'static str,
    kind: DetailKind,
}

#[derive(Debug, Clone)]
struct BearSchema {
    category: &'static str,
    required: Vec<FieldSpec>,
    optional: Vec<FieldSpec>,
}

fn spec(name: &'static str, kind: DetailKind) -> FieldSpec {
    FieldSpec { name, kind }
}

fn bear_schema(event_type: &str) -> Option<BearSchema> {
    use DetailKind::*;
    let schema = match event_type {
        "runtime.started" => BearSchema {
            category: "runtime",
            required: vec![],
            optional: vec![spec("build_version", Text), spec("instance_id", Text)],
        },
        "runtime.stopped" => BearSchema {
            category: "runtime",
            required: vec![],
            optional: vec![spec("reason_code", Reason)],
        },
        "runtime.recovered" => BearSchema {
            category: "runtime",
            required: vec![spec("recovery_mode", Text)],
            optional: vec![spec("reason_code", Reason)],
        },
        "runtime.failed" => BearSchema {
            category: "runtime",
            required: vec![spec("reason_code", Reason)],
            optional: vec![],
        },
        "service.health_changed" => BearSchema {
            category: "service-health",
            required: vec![
                spec("service", Text),
                spec("previous_status", Text),
                spec("status", Text),
            ],
            optional: vec![],
        },
        "profile.activated" => BearSchema {
            category: "operating-profile",
            required: vec![
                spec("previous_profile", Text),
                spec("profile", Text),
                spec("activation", Text),
            ],
            optional: vec![spec("reason_codes", TextList)],
        },
        "profile.autonomy_changed" => BearSchema {
            category: "operating-profile",
            required: vec![spec("mode", Text)],
            optional: vec![],
        },
        "profile.lock_changed" => BearSchema {
            category: "operating-profile",
            required: vec![spec("locked", Bool)],
            optional: vec![spec("profile", Text), spec("expires_at_unix_seconds", Int)],
        },
        "resource.budget_proposed" => BearSchema {
            category: "resource-authority",
            required: vec![spec("hardware_changed", Bool)],
            optional: vec![],
        },
        "resource.budget_approved" => BearSchema {
            category: "resource-authority",
            required: vec![spec("overridden_resources", Int)],
            optional: vec![],
        },
        "resource.budget_rejected" => BearSchema {
            category: "resource-authority",
            required: vec![spec("reason_code", Reason)],
            optional: vec![],
        },
        "resource.authority_changed" => BearSchema {
            category: "resource-authority",
            required: vec![spec("resource", Text), spec("change", Text)],
            optional: vec![spec("value", Int)],
        },
        "hardware.profile_approved" => BearSchema {
            category: "hardware-profile",
            required: vec![],
            optional: vec![spec("fingerprint", Text)],
        },
        "capability.available" => BearSchema {
            category: "capability",
            required: vec![
                spec("capability_id", Text),
                spec("name", Text),
                spec("owner", Text),
            ],
            optional: vec![],
        },
        "capability.approved" | "capability.revoked" => BearSchema {
            category: "capability",
            required: vec![
                spec("requester", Text),
                spec("capability_id", Text),
                spec("grant_id", Text),
            ],
            optional: vec![],
        },
        "model.loaded" | "model.unloaded" => BearSchema {
            category: "model",
            required: vec![spec("model", Text)],
            optional: vec![spec("provider", Text)],
        },
        "project.identity_approved" => BearSchema {
            category: "project",
            required: vec![spec("project_id", Text)],
            optional: vec![],
        },
        "project_memory.approved" => BearSchema {
            category: "project-memory",
            required: vec![
                spec("project_id", Text),
                spec("memory_id", Text),
                spec("kind", Text),
            ],
            optional: vec![],
        },
        "project_memory.rejected" => BearSchema {
            category: "project-memory",
            required: vec![spec("project_id", Text), spec("kind", Text)],
            optional: vec![],
        },
        "project_memory.superseded" => BearSchema {
            category: "project-memory",
            required: vec![
                spec("project_id", Text),
                spec("previous_memory_id", Text),
                spec("memory_id", Text),
            ],
            optional: vec![],
        },
        "project_memory.forgotten" => BearSchema {
            category: "project-memory",
            required: vec![spec("project_id", Text), spec("memory_id", Text)],
            optional: vec![],
        },
        "configuration.migrated" => BearSchema {
            category: "configuration",
            required: vec![
                spec("component", Text),
                spec("from_version", Int),
                spec("to_version", Int),
            ],
            optional: vec![],
        },
        "performance.baseline_recorded" => BearSchema {
            category: "performance",
            required: vec![spec("name", Text)],
            optional: vec![
                spec("cpu_millis", Int),
                spec("rss_kib", Int),
                spec("duration_seconds", Int),
            ],
        },
        "user_action.rejected" => BearSchema {
            category: "user-action",
            required: vec![
                spec("action", Text),
                spec("outcome", Text),
                spec("reason_code", Reason),
            ],
            optional: vec![],
        },
        "application.launch" => BearSchema {
            category: "user-action",
            required: vec![
                spec("application", Text),
                spec("outcome", Text),
                spec("authority", Text),
            ],
            optional: vec![],
        },
        "game.launch" => BearSchema {
            category: "user-action",
            required: vec![
                spec("game", Text),
                spec("source", Text),
                spec("app_id", Int),
                spec("outcome", Text),
                spec("authority", Text),
            ],
            optional: vec![],
        },
        "window.focus" => BearSchema {
            category: "user-action",
            required: vec![
                spec("application", Text),
                spec("window_id", Text),
                spec("outcome", Text),
                spec("authority", Text),
            ],
            optional: vec![],
        },
        _ => return None,
    };
    Some(schema)
}

fn is_forbidden_detail_key(key: &str) -> bool {
    let normalized = key.trim().to_lowercase().replace('-', "_");
    matches!(
        normalized.as_str(),
        "password"
            | "token"
            | "api_key"
            | "authorization"
            | "cookie"
            | "private_key"
            | "prompt"
            | "response"
            | "stdout"
            | "stderr"
            | "transcript"
            | "clipboard"
            | "environment"
            | "env"
            | "secret"
    )
}

fn validate_detail_value(
    field: &str,
    value: &Value,
    kind: DetailKind,
) -> Result<(), ProtocolValidationError> {
    match kind {
        DetailKind::Text => {
            bounded_text(value, field, MAX_TEXT_BYTES)?;
        }
        DetailKind::Reason => {
            bounded_text(value, field, MAX_REASON_CODE_BYTES)?;
        }
        DetailKind::Int => {
            nonnegative_int(value, field)?;
        }
        DetailKind::Bool => {
            if !value.is_boolean() {
                return Err(ProtocolValidationError::field(
                    "invalid_detail_value",
                    field,
                ));
            }
        }
        DetailKind::TextList => {
            let values = value
                .as_array()
                .ok_or_else(|| ProtocolValidationError::field("invalid_detail_value", field))?;
            if values.len() > 16 {
                return Err(ProtocolValidationError::field(
                    "invalid_detail_value",
                    field,
                ));
            }
            for item in values {
                bounded_text(item, field, MAX_REASON_CODE_BYTES)?;
            }
        }
    }
    Ok(())
}

fn mapping<'a>(
    value: &'a Value,
    field: &str,
) -> Result<&'a Map<String, Value>, ProtocolValidationError> {
    value
        .as_object()
        .ok_or_else(|| ProtocolValidationError::field("invalid_type", field))
}

fn require<'a>(
    mapping: &'a Map<String, Value>,
    field: &str,
) -> Result<&'a Value, ProtocolValidationError> {
    mapping
        .get(field)
        .ok_or_else(|| ProtocolValidationError::field("missing_field", field))
}

fn require_protocol(
    mapping: &Map<String, Value>,
    expected: &str,
) -> Result<(), ProtocolValidationError> {
    if require(mapping, "protocol")?.as_str() != Some(expected) {
        return Err(ProtocolValidationError::new("invalid_protocol"));
    }
    Ok(())
}

fn require_schema1(mapping: &Map<String, Value>) -> Result<(), ProtocolValidationError> {
    let value = require(mapping, "schema_version")?;
    if value.as_u64().is_none() {
        return Err(ProtocolValidationError::new("invalid_schema"));
    }
    if value.as_u64() != Some(SCHEMA_VERSION) {
        return Err(ProtocolValidationError::new("incompatible_schema"));
    }
    Ok(())
}

fn bounded_text<'a>(
    value: &'a Value,
    field: &str,
    byte_limit: usize,
) -> Result<&'a str, ProtocolValidationError> {
    let text = value
        .as_str()
        .ok_or_else(|| ProtocolValidationError::field("invalid_text", field))?;
    validate_text(text, field, byte_limit)?;
    Ok(text)
}

fn validate_text(
    text: &str,
    field: &str,
    byte_limit: usize,
) -> Result<(), ProtocolValidationError> {
    if text.is_empty() {
        return Err(ProtocolValidationError::field("invalid_text", field));
    }
    if text.len() > byte_limit {
        return Err(ProtocolValidationError::field("text_too_large", field));
    }
    if text
        .chars()
        .any(|character| character.is_control() && character != '\t')
    {
        return Err(ProtocolValidationError::field("invalid_text", field));
    }
    Ok(())
}

fn nonnegative_int(value: &Value, field: &str) -> Result<u64, ProtocolValidationError> {
    value
        .as_u64()
        .ok_or_else(|| ProtocolValidationError::field("invalid_integer", field))
}

fn rfc3339<'a>(value: &'a Value, field: &str) -> Result<&'a str, ProtocolValidationError> {
    let text = bounded_text(value, field, MAX_TEXT_BYTES)?;
    if !(text.ends_with('Z')
        || (text.len() >= 6
            && matches!(text.as_bytes()[text.len() - 6], b'+' | b'-')
            && text.as_bytes()[text.len() - 3] == b':'))
    {
        return Err(ProtocolValidationError::field("invalid_timestamp", field));
    }
    DateTime::parse_from_rfc3339(text)
        .map_err(|_| ProtocolValidationError::field("invalid_timestamp", field))?;
    Ok(text)
}

fn reject_unknown_fields(
    mapping: &Map<String, Value>,
    allowed: &[&str],
) -> Result<(), ProtocolValidationError> {
    if mapping.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(ProtocolValidationError::new("unknown_state_field"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn window_focus_fixture() -> Value {
        serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-window-focus-valid.ndjson"
        ))
        .unwrap()
    }

    #[test]
    fn schema1_snapshot_fixture_is_accepted() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/snapshot-valid.json"
        ))
        .unwrap();
        validate_snapshot(&fixture).unwrap();
        assert_eq!(fixture["revision"], 42);
    }

    #[test]
    fn schema2_snapshot_fixture_is_rejected_as_incompatible() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/schema2-invalid.json"
        ))
        .unwrap();
        assert_eq!(
            validate_snapshot(&fixture).unwrap_err().code,
            "incompatible_schema"
        );
    }

    #[test]
    fn live_event_fixture_is_accepted() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/live-event-valid.ndjson"
        ))
        .unwrap();
        validate_live_event(&fixture).unwrap();
        assert_eq!(fixture["event_id"], "sm-43");
    }

    #[test]
    fn bear_fixture_validates_and_secret_fields_are_rejected() {
        let mut fixture: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-valid.ndjson"
        ))
        .unwrap();
        let validated = validate_bear_provenance(&fixture).unwrap();
        assert_eq!(validated.event_id, "bear-fixture-1");
        assert_eq!(validated.event_type, "profile.activated");

        fixture["details"]["token"] = json!("do-not-store");
        assert_eq!(
            validate_bear_provenance(&fixture).unwrap_err().code,
            "forbidden_field"
        );
    }

    #[test]
    fn frozen_bear_user_action_fixtures_validate_exact_contract() {
        let application: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-application-launch-valid.ndjson"
        ))
        .unwrap();
        let validated_application = validate_bear_provenance(&application).unwrap();
        assert_eq!(validated_application.category, "user-action");
        assert_eq!(validated_application.event_type, "application.launch");
        assert_eq!(
            validated_application
                .details
                .keys()
                .map(String::as_str)
                .collect::<std::collections::BTreeSet<_>>(),
            std::collections::BTreeSet::from(["application", "authority", "outcome"])
        );

        let game: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-game-launch-valid.ndjson"
        ))
        .unwrap();
        let validated_game = validate_bear_provenance(&game).unwrap();
        assert_eq!(validated_game.category, "user-action");
        assert_eq!(validated_game.event_type, "game.launch");
        assert_eq!(validated_game.details["app_id"], json!(489830));
        assert!(validated_game.details.get("appid").is_none());

        let window = window_focus_fixture();
        let validated_window = validate_bear_provenance(&window).unwrap();
        assert_eq!(validated_window.category, "user-action");
        assert_eq!(validated_window.event_type, "window.focus");
        assert_eq!(validated_window.subject, "org.kde.konsole");
        assert_eq!(
            validated_window
                .details
                .keys()
                .map(String::as_str)
                .collect::<std::collections::BTreeSet<_>>(),
            std::collections::BTreeSet::from(["application", "authority", "outcome", "window_id",])
        );
        assert_eq!(validated_window.details["application"], "org.kde.konsole");
        assert_eq!(
            validated_window.details["window_id"],
            "12345678-1234-1234-1234-123456789abc"
        );
        assert_eq!(validated_window.details["outcome"], "succeeded");
        assert_eq!(
            validated_window.details["authority"],
            "explicit-user-request"
        );
    }

    #[test]
    fn window_focus_contract_rejects_missing_unknown_and_private_fields() {
        let fixture = window_focus_fixture();

        for field in ["application", "window_id", "outcome", "authority"] {
            let mut candidate = fixture.clone();
            candidate["details"].as_object_mut().unwrap().remove(field);
            assert_eq!(
                validate_bear_provenance(&candidate).unwrap_err().code,
                "missing_detail_field",
                "missing {field} should fail"
            );
        }

        for field in [
            "caption",
            "title",
            "pid",
            "path",
            "executable",
            "command",
            "cmdline",
            "argv",
            "args",
            "shell",
            "geometry",
            "x",
            "y",
            "activity",
            "desktop",
            "original_user_turn",
            "unexpected",
        ] {
            let mut candidate = fixture.clone();
            candidate["details"][field] = json!("not-allowed");
            assert_eq!(
                validate_bear_provenance(&candidate).unwrap_err().code,
                "unknown_detail_field",
                "unexpected field {field} should fail"
            );
        }

        for field in [
            "prompt",
            "response",
            "transcript",
            "env",
            "environment",
            "token",
            "authorization",
            "cookie",
            "secret",
        ] {
            let mut candidate = fixture.clone();
            candidate["details"][field] = json!("private");
            assert_eq!(
                validate_bear_provenance(&candidate).unwrap_err().code,
                "forbidden_field",
                "private field {field} should fail"
            );
        }
    }

    #[test]
    fn window_focus_contract_rejects_malformed_identity_and_fixed_values() {
        let fixture = window_focus_fixture();

        for window_id in [
            "{12345678-1234-1234-1234-123456789abc}",
            "12345678-1234-1234-1234-123456789ABC",
            "12345678-1234-1234-1234-123456789ab",
            "12345678-1234-1234-1234-123456789abcd",
            "123456781234-1234-1234-123456789abc",
            "12345678-1234-1234-1234-123456789abg",
            " 12345678-1234-1234-1234-123456789abc",
            "12345678-1234-1234-1234-123456789abc ",
            "banana",
        ] {
            let mut candidate = fixture.clone();
            candidate["details"]["window_id"] = json!(window_id);
            let error = validate_bear_provenance(&candidate).unwrap_err();
            assert_eq!(error.code, "invalid_detail_value", "{window_id}");
            assert_eq!(error.field.as_deref(), Some("window_id"));
        }

        for (application, expected) in [
            ("", "invalid_text"),
            (" org.kde.konsole", "invalid_detail_value"),
            ("org.kde.konsole ", "invalid_detail_value"),
            ("org/kde/konsole", "invalid_detail_value"),
            (r"org\kde\konsole", "invalid_detail_value"),
            ("https://org.kde.konsole", "invalid_detail_value"),
            ("org.kde.konsole;echo", "invalid_detail_value"),
            ("org.kde.konsole|echo", "invalid_detail_value"),
            ("org.kde.konsole&echo", "invalid_detail_value"),
            ("org.kde.konsole$HOME", "invalid_detail_value"),
            ("org.kde.\nkonsole", "invalid_text"),
        ] {
            let mut candidate = fixture.clone();
            candidate["details"]["application"] = json!(application);
            let error = validate_bear_provenance(&candidate).unwrap_err();
            assert_eq!(error.code, expected, "{application:?}");
            assert_eq!(error.field.as_deref(), Some("application"));
        }

        for outcome in ["ok", "failed", "unknown", "success", "focused", "attempted"] {
            let mut candidate = fixture.clone();
            candidate["details"]["outcome"] = json!(outcome);
            let error = validate_bear_provenance(&candidate).unwrap_err();
            assert_eq!(error.code, "invalid_detail_value", "{outcome}");
            assert_eq!(error.field.as_deref(), Some("outcome"));
        }

        for authority in [
            "model-approved",
            "surface",
            "automatic",
            "trusted",
            "krunner",
            "admin",
        ] {
            let mut candidate = fixture.clone();
            candidate["details"]["authority"] = json!(authority);
            let error = validate_bear_provenance(&candidate).unwrap_err();
            assert_eq!(error.code, "invalid_detail_value", "{authority}");
            assert_eq!(error.field.as_deref(), Some("authority"));
        }

        let mut mismatch = fixture;
        mismatch["subject"] = json!("org.kde.dolphin");
        let error = validate_bear_provenance(&mismatch).unwrap_err();
        assert_eq!(error.code, "invalid_detail_value");
        assert_eq!(error.field.as_deref(), Some("subject"));
    }

    #[test]
    fn bear_user_action_allowlists_reject_executable_and_private_material() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-application-launch-valid.ndjson"
        ))
        .unwrap();

        for (key, expected) in [
            ("path", "unknown_detail_field"),
            ("executable", "unknown_detail_field"),
            ("command", "unknown_detail_field"),
            ("cmdline", "unknown_detail_field"),
            ("shell", "unknown_detail_field"),
            ("args", "unknown_detail_field"),
            ("env", "forbidden_field"),
            ("prompt", "forbidden_field"),
            ("response", "forbidden_field"),
            ("model_generated_executable", "unknown_detail_field"),
            ("unexpected", "unknown_detail_field"),
        ] {
            let mut candidate = fixture.clone();
            candidate["details"][key] = json!("not-allowed");
            assert_eq!(
                validate_bear_provenance(&candidate).unwrap_err().code,
                expected,
                "unexpected validation result for {key}"
            );
        }
    }

    #[test]
    fn bear_user_action_game_contract_rejects_appid_missing_and_malformed_values() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-game-launch-valid.ndjson"
        ))
        .unwrap();

        let mut bad_name = fixture.clone();
        let app_id = bad_name["details"]
            .as_object_mut()
            .unwrap()
            .remove("app_id")
            .unwrap();
        bad_name["details"]["appid"] = app_id;
        assert_eq!(
            validate_bear_provenance(&bad_name).unwrap_err().code,
            "unknown_detail_field"
        );

        for (field, value, expected) in [
            ("app_id", json!("489830"), "invalid_integer"),
            ("app_id", json!(true), "invalid_integer"),
            ("app_id", json!(-1), "invalid_integer"),
            ("game", json!(489830), "invalid_text"),
            ("source", json!({}), "invalid_text"),
            ("outcome", json!(false), "invalid_text"),
            ("authority", json!([]), "invalid_text"),
        ] {
            let mut candidate = fixture.clone();
            candidate["details"][field] = value;
            assert_eq!(
                validate_bear_provenance(&candidate).unwrap_err().code,
                expected,
                "unexpected validation result for {field}"
            );
        }

        let application: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-application-launch-valid.ndjson"
        ))
        .unwrap();
        let mut missing = application.clone();
        missing["details"]
            .as_object_mut()
            .unwrap()
            .remove("application");
        assert_eq!(
            validate_bear_provenance(&missing).unwrap_err().code,
            "missing_detail_field"
        );

        let mut malformed = application;
        malformed["details"]["application"] = json!(123);
        assert_eq!(
            validate_bear_provenance(&malformed).unwrap_err().code,
            "invalid_text"
        );
    }

    #[test]
    fn unknown_bear_event_type_is_rejected() {
        let mut fixture: Value = serde_json::from_str(include_str!(
            "../../docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-valid.ndjson"
        ))
        .unwrap();
        fixture["event_type"] = json!("debug.log");
        assert_eq!(
            validate_bear_provenance(&fixture).unwrap_err().code,
            "unsupported_bear_event_type"
        );
    }
}
