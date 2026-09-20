use chrono::DateTime;
use serde_json::{Map, Value};
use std::fmt;

pub const V2_SCHEMA_VERSION: u64 = 1;
pub const MAX_V2_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_V2_COLLECTORS: usize = 128;
pub const MAX_V2_RECORDS_PER_COLLECTOR: usize = 25_000;
pub const MAX_V2_STATE_DEPTH: usize = 8;
pub const MAX_V2_OBJECT_FIELDS: usize = 128;
pub const MAX_V2_ARRAY_ITEMS: usize = 256;
pub const MAX_V2_KEY_BYTES: usize = 128;
pub const MAX_V2_TEXT_BYTES: usize = 4096;
pub const MAX_V2_SUBJECT_BYTES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V2ProtocolError {
    pub code: &'static str,
    pub field: Option<String>,
}

impl V2ProtocolError {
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

impl fmt::Display for V2ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.field {
            Some(field) => write!(formatter, "{}: {}", self.code, field),
            None => formatter.write_str(self.code),
        }
    }
}

impl std::error::Error for V2ProtocolError {}

pub fn validate_v2_timestamp_text(value: &str) -> Result<(), V2ProtocolError> {
    if value.is_empty()
        || value.len() > 512
        || value
            .chars()
            .any(|character| character.is_control() && character != '\t')
    {
        return Err(V2ProtocolError::field("invalid_timestamp", "timestamp"));
    }
    DateTime::parse_from_rfc3339(value)
        .map_err(|_| V2ProtocolError::field("invalid_timestamp", "timestamp"))?;
    Ok(())
}

pub fn validate_v2_subject_text(value: &str) -> Result<(), V2ProtocolError> {
    if value.is_empty()
        || value.len() > MAX_V2_SUBJECT_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(V2ProtocolError::field("invalid_subject", "subject"));
    }
    Ok(())
}

pub fn validate_v2_label_text(value: &str) -> Result<(), V2ProtocolError> {
    if value.is_empty()
        || value.len() > 128
        || value.chars().any(char::is_control)
    {
        return Err(V2ProtocolError::field("invalid_label", "label"));
    }
    Ok(())
}

pub fn validate_v2_structural_object(value: &Value) -> Result<(), V2ProtocolError> {
    if !value.is_object() {
        return Err(V2ProtocolError::field("invalid_state_type", "state"));
    }
    validate_state_value(value, "state", 0)
}

pub fn validate_v2_snapshot(snapshot: &Value) -> Result<(), V2ProtocolError> {
    let bytes = serde_json::to_vec(snapshot)
        .map_err(|_| V2ProtocolError::new("snapshot_serialization_failed"))?;
    if bytes.len() > MAX_V2_SNAPSHOT_BYTES {
        return Err(V2ProtocolError::new("snapshot_too_large"));
    }

    let root = object(snapshot, "snapshot")?;
    reject_unknown_fields(
        root,
        &[
            "protocol",
            "schema_version",
            "snapshot_id",
            "v1_compat_revision",
            "revision",
            "generated_at",
            "profiles",
            "coverage",
            "states",
        ],
    )?;

    if require(root, "protocol")?.as_str() != Some("logiclab-statememory-v2") {
        return Err(V2ProtocolError::new("invalid_protocol"));
    }
    if require(root, "schema_version")?.as_u64() != Some(V2_SCHEMA_VERSION) {
        return Err(V2ProtocolError::new("incompatible_schema"));
    }
    bounded_text(require(root, "snapshot_id")?, "snapshot_id", 128)?;
    nonnegative_integer(require(root, "v1_compat_revision")?, "v1_compat_revision")?;
    nonnegative_integer(require(root, "revision")?, "revision")?;
    rfc3339(require(root, "generated_at")?, "generated_at")?;
    validate_profiles(require(root, "profiles")?)?;
    validate_coverage(require(root, "coverage")?)?;
    validate_states(require(root, "states")?)?;
    Ok(())
}

fn validate_profiles(value: &Value) -> Result<(), V2ProtocolError> {
    let profiles = value
        .as_array()
        .ok_or_else(|| V2ProtocolError::field("invalid_type", "profiles"))?;
    if profiles.is_empty() || profiles.len() > 8 {
        return Err(V2ProtocolError::field("invalid_profiles", "profiles"));
    }

    for profile in profiles {
        let profile = bounded_text(profile, "profiles[]", 64)?;
        if !matches!(
            profile,
            "core" | "personal-desktop" | "developer" | "gaming"
        ) {
            return Err(V2ProtocolError::field("unsupported_profile", profile));
        }
    }
    Ok(())
}

fn validate_coverage(value: &Value) -> Result<(), V2ProtocolError> {
    let coverage = object(value, "coverage")?;
    if coverage.len() > MAX_V2_COLLECTORS {
        return Err(V2ProtocolError::new("too_many_collectors"));
    }

    for (collector_id, record) in coverage {
        validate_key(collector_id, "coverage.collector_id")?;
        let record = object(record, "coverage.record")?;
        reject_unknown_fields(
            record,
            &["coverage_status", "observed_at", "reason_code"],
        )?;

        let status = bounded_text(
            require(record, "coverage_status")?,
            "coverage.coverage_status",
            32,
        )?;
        if !matches!(status, "healthy" | "degraded" | "unavailable") {
            return Err(V2ProtocolError::field(
                "invalid_coverage_status",
                collector_id,
            ));
        }
        rfc3339(require(record, "observed_at")?, "coverage.observed_at")?;

        if let Some(reason) = record.get("reason_code") {
            if !reason.is_null() {
                bounded_text(reason, "coverage.reason_code", 128)?;
            }
        }
    }
    Ok(())
}

fn validate_states(value: &Value) -> Result<(), V2ProtocolError> {
    let states = object(value, "states")?;
    if states.len() > MAX_V2_COLLECTORS {
        return Err(V2ProtocolError::new("too_many_state_collections"));
    }

    for (collector_id, records) in states {
        validate_key(collector_id, "states.collector_id")?;
        let records = records
            .as_array()
            .ok_or_else(|| V2ProtocolError::field("invalid_type", collector_id))?;
        if records.len() > MAX_V2_RECORDS_PER_COLLECTOR {
            return Err(V2ProtocolError::field(
                "too_many_state_records",
                collector_id,
            ));
        }

        for record in records {
            let record = object(record, "state_record")?;
            reject_unknown_fields(record, &["subject", "observed_at", "state"])?;
            bounded_text(
                require(record, "subject")?,
                "state_record.subject",
                MAX_V2_SUBJECT_BYTES,
            )?;
            rfc3339(
                require(record, "observed_at")?,
                "state_record.observed_at",
            )?;
            let state = require(record, "state")?;
            if !state.is_object() {
                return Err(V2ProtocolError::field(
                    "invalid_state_type",
                    format!("states.{collector_id}.state"),
                ));
            }
            validate_state_value(
                state,
                &format!("states.{collector_id}.state"),
                0,
            )?;
        }
    }
    Ok(())
}

fn validate_state_value(
    value: &Value,
    field: &str,
    depth: usize,
) -> Result<(), V2ProtocolError> {
    if depth > MAX_V2_STATE_DEPTH {
        return Err(V2ProtocolError::field("state_too_deep", field));
    }

    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => Ok(()),
        Value::String(_) => {
            bounded_text(value, field, MAX_V2_TEXT_BYTES)?;
            Ok(())
        }
        Value::Array(values) => {
            if values.len() > MAX_V2_ARRAY_ITEMS {
                return Err(V2ProtocolError::field("array_too_large", field));
            }
            for (index, item) in values.iter().enumerate() {
                validate_state_value(item, &format!("{field}[{index}]"), depth + 1)?;
            }
            Ok(())
        }
        Value::Object(values) => {
            if values.len() > MAX_V2_OBJECT_FIELDS {
                return Err(V2ProtocolError::field("object_too_large", field));
            }
            for (key, item) in values {
                validate_key(key, field)?;
                if is_forbidden_state_key(key) {
                    return Err(V2ProtocolError::field(
                        "forbidden_state_field",
                        format!("{field}.{key}"),
                    ));
                }
                validate_state_value(item, &format!("{field}.{key}"), depth + 1)?;
            }
            Ok(())
        }
    }
}

fn is_forbidden_state_key(key: &str) -> bool {
    let normalized = key
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|character| {
            if matches!(character, '-' | ' ') {
                '_'
            } else {
                character
            }
        })
        .collect::<String>();

    if matches!(
        normalized.as_str(),
        "password"
            | "passwd"
            | "token"
            | "api_key"
            | "apikey"
            | "authorization"
            | "cookie"
            | "private_key"
            | "secret"
            | "credential"
            | "credentials"
            | "prompt"
            | "response"
            | "stdout"
            | "stderr"
            | "transcript"
            | "clipboard"
            | "environment"
            | "env"
            | "serial"
            | "serial_number"
            | "product_serial"
            | "uuid"
            | "product_uuid"
            | "machine_id"
            | "wwn"
            | "ssid"
            | "bssid"
            | "wifi_ssid"
            | "wifi_password"
            | "psk"
            | "mac"
            | "mac_address"
            | "ip"
            | "ip_address"
            | "ipv4"
            | "ipv6"
            | "gateway"
            | "hostname"
            | "host_name"
            | "username"
            | "user_name"
            | "edid"
            | "uniq"
            | "imei"
            | "imsi"
    ) {
        return true;
    }

    normalized.ends_with("_password")
        || normalized.ends_with("_token")
        || normalized.ends_with("_secret")
        || normalized.ends_with("_serial")
        || normalized.ends_with("_serial_number")
        || normalized.ends_with("_uuid")
        || normalized.starts_with("serial_")
        || normalized.starts_with("uuid_")
}

fn object<'a>(
    value: &'a Value,
    field: &str,
) -> Result<&'a Map<String, Value>, V2ProtocolError> {
    value
        .as_object()
        .ok_or_else(|| V2ProtocolError::field("invalid_type", field))
}

fn require<'a>(
    object: &'a Map<String, Value>,
    field: &str,
) -> Result<&'a Value, V2ProtocolError> {
    object
        .get(field)
        .ok_or_else(|| V2ProtocolError::field("missing_field", field))
}

fn reject_unknown_fields(
    object: &Map<String, Value>,
    allowed: &[&str],
) -> Result<(), V2ProtocolError> {
    if let Some(field) = object
        .keys()
        .find(|key| !allowed.contains(&key.as_str()))
    {
        return Err(V2ProtocolError::field("unknown_field", field));
    }
    Ok(())
}

fn validate_key(key: &str, field: &str) -> Result<(), V2ProtocolError> {
    if key.is_empty()
        || key.len() > MAX_V2_KEY_BYTES
        || key.chars().any(char::is_control)
    {
        return Err(V2ProtocolError::field("invalid_key", field));
    }
    Ok(())
}

fn bounded_text<'a>(
    value: &'a Value,
    field: &str,
    max_bytes: usize,
) -> Result<&'a str, V2ProtocolError> {
    let text = value
        .as_str()
        .ok_or_else(|| V2ProtocolError::field("invalid_text", field))?;
    if text.is_empty()
        || text.len() > max_bytes
        || text
            .chars()
            .any(|character| character.is_control() && character != '\t')
    {
        return Err(V2ProtocolError::field("invalid_text", field));
    }
    Ok(text)
}

fn nonnegative_integer(value: &Value, field: &str) -> Result<u64, V2ProtocolError> {
    value
        .as_u64()
        .ok_or_else(|| V2ProtocolError::field("invalid_integer", field))
}

fn rfc3339<'a>(value: &'a Value, field: &str) -> Result<&'a str, V2ProtocolError> {
    let text = bounded_text(value, field, 512)?;
    validate_v2_timestamp_text(text)
        .map_err(|_| V2ProtocolError::field("invalid_timestamp", field))?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid_snapshot() -> Value {
        json!({
            "protocol": "logiclab-statememory-v2",
            "schema_version": 1,
            "snapshot_id": "v2-snap-3",
            "v1_compat_revision": 42,
            "revision": 3,
            "generated_at": "2026-09-20T20:30:00Z",
            "profiles": ["core"],
            "coverage": {
                "core-os": {
                    "coverage_status": "healthy",
                    "observed_at": "2026-09-20T20:30:00Z",
                    "reason_code": null
                }
            },
            "states": {
                "core-os": [{
                    "subject": "system:os",
                    "observed_at": "2026-09-20T20:30:00Z",
                    "state": {
                        "id": "kubuntu",
                        "kernel_release": "7.0.0-31-generic"
                    }
                }]
            }
        })
    }

    #[test]
    fn accepts_bounded_core_snapshot() {
        validate_v2_snapshot(&valid_snapshot()).unwrap();
    }

    #[test]
    fn rejects_secret_prone_fields_recursively() {
        for key in [
            "password",
            "token",
            "serial_number",
            "product_uuid",
            "ssid",
            "mac_address",
            "hostname",
            "machine_id",
            "device_serial",
            "monitor_uuid",
            "edid",
            "uniq",
        ] {
            let mut snapshot = valid_snapshot();
            snapshot["states"]["core-os"][0]["state"][key] = json!("must-not-publish");
            assert_eq!(
                validate_v2_snapshot(&snapshot).unwrap_err().code,
                "forbidden_state_field"
            );
        }
    }

    #[test]
    fn rejects_scalar_state_records() {
        let mut snapshot = valid_snapshot();
        snapshot["states"]["core-os"][0]["state"] = json!("not-an-object");
        assert_eq!(
            validate_v2_snapshot(&snapshot).unwrap_err().code,
            "invalid_state_type"
        );
    }

    #[test]
    fn rejects_unbounded_text_even_under_innocent_key() {
        let mut snapshot = valid_snapshot();
        snapshot["states"]["core-os"][0]["state"]["name"] = json!("x".repeat(5000));
        assert_eq!(
            validate_v2_snapshot(&snapshot).unwrap_err().code,
            "invalid_text"
        );
    }

    #[test]
    fn rejects_unknown_root_fields() {
        let mut snapshot = valid_snapshot();
        snapshot["unexpected"] = json!(true);
        assert_eq!(
            validate_v2_snapshot(&snapshot).unwrap_err().code,
            "unknown_field"
        );
    }
}
