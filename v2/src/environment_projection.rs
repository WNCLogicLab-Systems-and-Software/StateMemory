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
        state
    }
}

/// Report current ordinary availability without rewriting retained coverage/clocks.
pub fn project_coverage(
    mut record: crate::v2_storage::V2CoverageRecord,
) -> crate::v2_storage::V2CoverageRecord {
    if record.collector_id == SESSION_STATE_TYPE {
        record.coverage_status = "unavailable".to_owned();
        record.reason_code = Some("environment-values-not-collected".to_owned());
    }
    record
}
