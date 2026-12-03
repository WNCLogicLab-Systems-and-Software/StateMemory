//! Ordinary desktop-session projection. Historical bytes and comparison reads stay raw.
use serde_json::{json, Value};

pub const SESSION_STATE_TYPE: &str = "core-desktop-session";

/// Environment-derived values are unavailable under the ordinary collection policy.
/// Replace the complete payload, including unexpected retained fields, without
/// interpreting its old contents. This also handles malformed historical JSON.
pub fn unavailable_session_state() -> Value {
    json!({
        "current_desktop": null,
        "session_desktop": null,
        "session_type": null,
        "desktop_session": null,
        "kde_session_version": null,
        "kde_full_session": null
    })
}

pub fn project_state(state_type: &str, state: Value) -> Value {
    if state_type == SESSION_STATE_TYPE {
        unavailable_session_state()
    } else {
        crate::command_failure_projection::project_state(state_type, state)
    }
}

/// Report current ordinary availability without rewriting retained coverage/clocks.
pub fn project_coverage(
    mut record: crate::v2_storage::V2CoverageRecord,
) -> crate::v2_storage::V2CoverageRecord {
    let (status, reason) = project_coverage_fields(
        &record.collector_id,
        record.coverage_status,
        record.reason_code,
    );
    record.coverage_status = status;
    record.reason_code = reason;
    record
}

/// Shared ordinary status semantics for summaries that read scoped SQL rows.
pub fn project_coverage_fields(
    collector_id: &str,
    status: String,
    reason: Option<String>,
) -> (String, Option<String>) {
    if collector_id == SESSION_STATE_TYPE {
        (
            "unavailable".to_owned(),
            Some("environment-values-not-collected".to_owned()),
        )
    } else {
        (
            status,
            crate::command_failure_projection::project_coverage_reason(collector_id, reason),
        )
    }
}
