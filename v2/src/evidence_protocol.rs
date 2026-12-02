//! Experimental, read-only evidence wire contract. No policy admission here.
//! Callers must supply a currently authorized scope and revalidate before output.
use crate::attribution::{classify_v2_coverage, classify_v2_state, Attribution};
use crate::profile::{is_collector_authorized, is_state_authorized, Profile};
use crate::v2_protocol::{
    validate_v2_label_text, validate_v2_structural_object, validate_v2_subject_text,
    validate_v2_timestamp_text, MAX_V2_COLLECTORS, MAX_V2_RECORDS_PER_COLLECTOR,
    MAX_V2_SNAPSHOT_BYTES,
};
use crate::v2_storage::V2EvidenceRecords;
use chrono::{DateTime, FixedOffset};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fmt;

pub const EVIDENCE_PROTOCOL: &str = "logiclab-statememory-evidence";
pub const EVIDENCE_SCHEMA_VERSION: u64 = 1;
pub const MAX_EVIDENCE_BYTES: usize = MAX_V2_SNAPSHOT_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvidenceProtocolError(pub &'static str);

impl fmt::Display for EvidenceProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for EvidenceProtocolError {}

type Result<T> = std::result::Result<T, EvidenceProtocolError>;
type Clock = DateTime<FixedOffset>;

fn fail<T>(code: &'static str) -> Result<T> {
    Err(EvidenceProtocolError(code))
}

fn exact_fields(value: &Value, fields: &[&str]) -> Result<()> {
    let object = value
        .as_object()
        .ok_or(EvidenceProtocolError("invalid_object"))?;
    if object.len() != fields.len() || fields.iter().any(|key| !object.contains_key(*key)) {
        return fail("invalid_fields");
    }
    Ok(())
}

fn text(value: &Value) -> Result<&str> {
    value.as_str().ok_or(EvidenceProtocolError("invalid_text"))
}

fn label(value: &Value) -> Result<&str> {
    let value = text(value)?;
    validate_v2_label_text(value).map_err(|_| EvidenceProtocolError("invalid_label"))?;
    Ok(value)
}

fn timestamp(value: &Value) -> Result<Clock> {
    let value = text(value)?;
    validate_v2_timestamp_text(value).map_err(|_| EvidenceProtocolError("invalid_timestamp"))?;
    DateTime::parse_from_rfc3339(value).map_err(|_| EvidenceProtocolError("invalid_timestamp"))
}

// Schema 1 has no persisted proof of producer or precise clock semantics.
// A stored value is not evidence that it was directly observed rather than backfilled.
fn stored_clock(value: Option<&str>) -> Value {
    match value {
        Some(value) => json!({"value": value, "basis": "legacy_unqualified"}),
        None => json!({"value": null, "basis": "unknown"}),
    }
}

fn read_clock(value: &Value) -> Result<Option<Clock>> {
    exact_fields(value, &["value", "basis"])?;
    match value["basis"].as_str() {
        Some("unknown") if value["value"].is_null() => Ok(None),
        Some("legacy_unqualified") => timestamp(&value["value"]).map(Some),
        _ => fail("unsupported_clock_basis_or_value"),
    }
}

fn after(left: &Option<Clock>, right: &Option<Clock>) -> bool {
    matches!((left, right), (Some(left), Some(right)) if left > right)
}

fn future(clock: &Option<Clock>, generated: &Clock) -> bool {
    clock.as_ref().is_some_and(|value| value > generated)
}

fn state_chronology(value: &Value, generated: &Clock) -> Result<&'static str> {
    let observed = read_clock(&value["observed_at"])?;
    let first = read_clock(&value["first_observed_at"])?;
    let changed = read_clock(&value["last_changed_at"])?;
    let verified = read_clock(&value["last_verified_at"])?;
    if observed.is_none() {
        return fail("missing_observed_at");
    }
    if after(&first, &changed)
        || after(&first, &verified)
        || after(&changed, &verified)
        || [&observed, &first, &changed, &verified]
            .iter()
            .any(|clock| future(clock, generated))
    {
        Ok("ambiguous")
    } else {
        // Even ordered legacy clocks cannot establish a reliable chronology.
        Ok("unknown")
    }
}

fn coverage_chronology(value: &Value, generated: &Clock) -> Result<&'static str> {
    let observed = read_clock(&value["observed_at"])?;
    let success = read_clock(&value["last_success_at"])?;
    let attempt = read_clock(&value["last_attempt_at"])?;
    if observed.is_none() {
        return fail("missing_observed_at");
    }
    if after(&success, &attempt)
        || [&observed, &success, &attempt]
            .iter()
            .any(|clock| future(clock, generated))
    {
        Ok("ambiguous")
    } else {
        Ok("unknown")
    }
}

fn scope_names(profiles: &[Profile]) -> Result<Vec<&'static str>> {
    let names: BTreeSet<_> = profiles.iter().map(|profile| profile.as_str()).collect();
    if names.len() != profiles.len() {
        return fail("duplicate_profile");
    }
    Ok(names.into_iter().collect())
}

fn check_attribution(
    value: &Value,
    attribution: Attribution,
    profiles: &[Profile],
    domain_allowed: bool,
) -> Result<()> {
    if !attribution.is_visible_in_ordinary_view(profiles)
        || value.as_str() != Some(attribution.profile_str())
        || !domain_allowed
    {
        return fail("unauthorized_attribution");
    }
    Ok(())
}

/// Validate a parsed JSON value against an externally authorized ordinary scope.
/// This is not a raw JSON parser, policy authorizer, or provenance authenticator.
/// A successful value is bounded in its compact JSON representation.
pub fn validate_evidence_preview(value: &Value, profiles: &[Profile]) -> Result<()> {
    exact_fields(
        value,
        &[
            "protocol",
            "schema_version",
            "generated_at",
            "access_mode",
            "profiles",
            "exporter",
            "states",
            "coverage",
        ],
    )?;
    if value["protocol"].as_str() != Some(EVIDENCE_PROTOCOL)
        || value["schema_version"].as_u64() != Some(EVIDENCE_SCHEMA_VERSION)
        || value["access_mode"].as_str() != Some("ordinary")
    {
        return fail("unsupported_evidence_contract");
    }
    let generated = timestamp(&value["generated_at"])?;
    if value["profiles"] != json!(scope_names(profiles)?) {
        return fail("invalid_profile_scope");
    }
    let exporter = &value["exporter"];
    exact_fields(exporter, &["engine_version", "build_id"])?;
    label(&exporter["engine_version"])?;
    if !exporter["build_id"].is_null() {
        return fail("unsupported_build_provenance");
    }
    let states = value["states"]
        .as_array()
        .ok_or(EvidenceProtocolError("invalid_states"))?;
    let coverage = value["coverage"]
        .as_array()
        .ok_or(EvidenceProtocolError("invalid_coverage"))?;
    if states.len() > MAX_V2_RECORDS_PER_COLLECTOR || coverage.len() > MAX_V2_COLLECTORS {
        return fail("evidence_record_limit");
    }
    let mut identities = BTreeSet::new();
    let mut state_types = BTreeSet::new();
    for record in states {
        exact_fields(
            record,
            &[
                "state_type",
                "subject",
                "profile",
                "kind",
                "producer_id",
                "producer_build_id",
                "observed_at",
                "first_observed_at",
                "last_changed_at",
                "last_verified_at",
                "chronology",
                "state",
            ],
        )?;
        let state_type = label(&record["state_type"])?;
        check_attribution(
            &record["profile"],
            classify_v2_state(state_type),
            profiles,
            is_state_authorized(profiles, state_type),
        )?;
        let subject = text(&record["subject"])?;
        validate_v2_subject_text(subject).map_err(|_| EvidenceProtocolError("invalid_subject"))?;
        if !identities.insert((state_type, subject)) {
            return fail("duplicate_state_identity");
        }
        state_types.insert(state_type);
        if state_types.len() > MAX_V2_COLLECTORS {
            return fail("state_type_limit");
        }
        if record["kind"].as_str() != Some("unknown")
            || !record["producer_id"].is_null()
            || !record["producer_build_id"].is_null()
        {
            return fail("unsupported_producer_provenance");
        }
        if record["chronology"].as_str() != Some(state_chronology(record, &generated)?) {
            return fail("invalid_chronology");
        }
        validate_v2_structural_object(&record["state"])
            .map_err(|_| EvidenceProtocolError("invalid_state_payload"))?;
    }
    let mut collectors = BTreeSet::new();
    for record in coverage {
        exact_fields(
            record,
            &[
                "collector_id",
                "profile",
                "coverage_status",
                "reason_code",
                "observed_at",
                "last_success_at",
                "last_attempt_at",
                "chronology",
            ],
        )?;
        let collector = label(&record["collector_id"])?;
        check_attribution(
            &record["profile"],
            classify_v2_coverage(collector),
            profiles,
            is_collector_authorized(profiles, collector),
        )?;
        if !collectors.insert(collector) {
            return fail("duplicate_collector_identity");
        }
        if !matches!(
            record["coverage_status"].as_str(),
            Some("healthy" | "degraded" | "unavailable")
        ) {
            return fail("invalid_coverage_status");
        }
        if !record["reason_code"].is_null() {
            label(&record["reason_code"])?;
        }
        if record["chronology"].as_str() != Some(coverage_chronology(record, &generated)?) {
            return fail("invalid_chronology");
        }
    }
    // Count the actual compact encoding without allocating a second full payload.
    let mut counter = BoundedCount(0);
    serde_json::to_writer(&mut counter, value)
        .map_err(|_| EvidenceProtocolError("evidence_byte_limit_or_encoding"))?;
    Ok(())
}

struct BoundedCount(usize);

impl std::io::Write for BoundedCount {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_EVIDENCE_BYTES.saturating_sub(self.0) {
            return Err(std::io::Error::other("evidence byte limit"));
        }
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Build a validated schema-1 value from the bounded raw storage reader.
/// Reject a conflicting row instead of silently broadening the admitted scope.
pub fn build_evidence_preview(
    records: V2EvidenceRecords,
    profiles: &[Profile],
    generated_at: &str,
) -> Result<Value> {
    let names = scope_names(profiles)?;
    let generated = timestamp(&json!(generated_at))?;
    if records.states.len() > MAX_V2_RECORDS_PER_COLLECTOR
        || records.coverage.len() > MAX_V2_COLLECTORS
    {
        return fail("evidence_record_limit");
    }
    let mut states = Vec::new();
    for mut record in records.states {
        record.state =
            crate::environment_projection::project_state(&record.state_type, record.state);
        if !record.attribution.is_visible_in_ordinary_view(profiles)
            || classify_v2_state(&record.state_type) != record.attribution
            || !is_state_authorized(profiles, &record.state_type)
        {
            return fail("unauthorized_attribution");
        }
        let mut entry = json!({
            "state_type": record.state_type,
            "subject": record.subject,
            "profile": record.attribution.profile_str(),
            "kind": "unknown",
            "producer_id": null,
            "producer_build_id": null,
            "observed_at": stored_clock(Some(&record.observed_at)),
            "first_observed_at": stored_clock(record.first_observed_at.as_deref()),
            "last_changed_at": stored_clock(record.last_changed_at.as_deref()),
            "last_verified_at": stored_clock(record.last_verified_at.as_deref()),
            "state": record.state,
        });
        entry["chronology"] = json!(state_chronology(&entry, &generated)?);
        states.push(entry);
    }
    let mut coverage = Vec::new();
    for record in records.coverage {
        let record = crate::environment_projection::project_coverage(record);
        if !record.attribution.is_visible_in_ordinary_view(profiles)
            || classify_v2_coverage(&record.collector_id) != record.attribution
            || !is_collector_authorized(profiles, &record.collector_id)
        {
            return fail("unauthorized_attribution");
        }
        let mut entry = json!({
            "collector_id": record.collector_id,
            "profile": record.attribution.profile_str(),
            "coverage_status": record.coverage_status,
            "reason_code": record.reason_code,
            "observed_at": stored_clock(Some(&record.observed_at)),
            "last_success_at": stored_clock(record.last_success_at.as_deref()),
            "last_attempt_at": stored_clock(record.last_attempt_at.as_deref()),
        });
        entry["chronology"] = json!(coverage_chronology(&entry, &generated)?);
        coverage.push(entry);
    }
    let value = json!({
        "protocol": EVIDENCE_PROTOCOL,
        "schema_version": EVIDENCE_SCHEMA_VERSION,
        "generated_at": generated_at,
        "access_mode": "ordinary",
        "profiles": names,
        "exporter": {"engine_version": crate::BUILD_INFO.version, "build_id": null},
        "states": states,
        "coverage": coverage,
    });
    validate_evidence_preview(&value, profiles)?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v2_storage::{V2CoverageRecord, V2StateRecord};

    const EARLY: &str = "2026-09-20T19:00:00Z";
    const LATE: &str = "2026-09-20T20:00:00Z";
    const SCOPE: &[Profile] = &[Profile::Core];

    fn records() -> V2EvidenceRecords {
        V2EvidenceRecords {
            states: vec![V2StateRecord {
                state_type: "core-os".into(),
                subject: "system:os".into(),
                observed_at: EARLY.into(),
                state: json!({"kernel_release": "synthetic"}),
                first_observed_at: None,
                last_changed_at: None,
                last_verified_at: Some(EARLY.into()),
                attribution: Attribution::resolved(Profile::Core),
            }],
            coverage: vec![V2CoverageRecord {
                collector_id: "core-os".into(),
                coverage_status: "degraded".into(),
                observed_at: LATE.into(),
                reason_code: Some("synthetic-unavailable".into()),
                last_success_at: Some(EARLY.into()),
                last_attempt_at: Some(LATE.into()),
                attribution: Attribution::resolved(Profile::Core),
            }],
        }
    }

    fn sample() -> Value {
        build_evidence_preview(records(), SCOPE, LATE).unwrap()
    }

    #[test]
    fn evidence_protocol_preserves_unknown_and_legacy_clocks() {
        let value = sample();
        assert_eq!(value["states"][0]["last_changed_at"], stored_clock(None));
        assert_eq!(
            value["states"][0]["last_verified_at"],
            stored_clock(Some(EARLY))
        );
        assert_eq!(
            value["coverage"][0]["last_success_at"],
            stored_clock(Some(EARLY))
        );
        assert_eq!(
            value["coverage"][0]["last_attempt_at"],
            stored_clock(Some(LATE))
        );
        assert_eq!(value["states"][0]["kind"], "unknown");
        assert!(value["states"][0]["producer_id"].is_null());
        assert!(value["exporter"]["build_id"].is_null());
        assert!(validate_evidence_preview(&value, SCOPE).is_ok());
    }

    #[test]
    fn evidence_protocol_rejects_invalid_schema_and_scope() {
        let value = sample();
        assert!(validate_evidence_preview(&value, &[]).is_err());
        assert!(validate_evidence_preview(&value, &[Profile::Core, Profile::Core]).is_err());
        for (key, invalid) in [
            ("schema_version", json!(2)),
            ("access_mode", json!("explicit_historical")),
            ("profiles", json!(["core", "core"])),
            ("generated_at", json!("not-a-time")),
        ] {
            let mut changed = value.clone();
            changed[key] = invalid;
            assert!(validate_evidence_preview(&changed, SCOPE).is_err(), "{key}");
        }
        let mut changed = value.clone();
        changed["revision"] = json!(42);
        assert!(validate_evidence_preview(&changed, SCOPE).is_err());
        let mut changed = value;
        changed["states"][0]["state_type"] = json!("developer-descriptors");
        assert!(validate_evidence_preview(&changed, SCOPE).is_err());
    }

    #[test]
    fn evidence_protocol_rejects_invalid_clocks_payloads_and_duplicates() {
        let value = sample();
        for invalid in [
            json!({"value": EARLY, "basis": "unknown"}),
            json!({"value": null, "basis": "legacy_unqualified"}),
            json!({"value": EARLY, "basis": "recorded"}),
            json!({"value": "invalid", "basis": "legacy_unqualified"}),
        ] {
            let mut changed = value.clone();
            changed["states"][0]["last_changed_at"] = invalid;
            assert!(validate_evidence_preview(&changed, SCOPE).is_err());
        }
        let mut changed = value.clone();
        changed["states"][0]["state"]["nested"] = json!({"serial_number": "synthetic"});
        assert!(validate_evidence_preview(&changed, SCOPE).is_err());
        let mut changed = value.clone();
        changed["states"][0]["producer_id"] = json!("invented");
        assert!(validate_evidence_preview(&changed, SCOPE).is_err());
        let mut changed = value.clone();
        changed["states"]
            .as_array_mut()
            .unwrap()
            .push(value["states"][0].clone());
        assert!(validate_evidence_preview(&changed, SCOPE).is_err());
        let mut changed = value.clone();
        changed["coverage"]
            .as_array_mut()
            .unwrap()
            .push(value["coverage"][0].clone());
        assert!(validate_evidence_preview(&changed, SCOPE).is_err());
        let mut changed = value;
        changed["coverage"][0]["coverage_status"] = json!("invented");
        assert!(validate_evidence_preview(&changed, SCOPE).is_err());
    }

    #[test]
    fn evidence_protocol_detects_clock_conflicts_by_instant() {
        let mut input = records();
        input.states[0].first_observed_at = Some(LATE.into());
        input.coverage[0].last_success_at = Some(LATE.into());
        input.coverage[0].last_attempt_at = Some(EARLY.into());
        let mut value = build_evidence_preview(input, SCOPE, LATE).unwrap();
        assert_eq!(value["states"][0]["chronology"], "ambiguous");
        assert_eq!(value["coverage"][0]["chronology"], "ambiguous");
        value["states"][0]["chronology"] = json!("unknown");
        assert!(validate_evidence_preview(&value, SCOPE).is_err());
        let mut input = records();
        input.states[0].first_observed_at = Some("2026-09-20T21:00:00+02:00".into());
        let value = build_evidence_preview(input, SCOPE, LATE).unwrap();
        assert_eq!(value["states"][0]["chronology"], "unknown");
    }

    #[test]
    fn evidence_protocol_rejects_conflicting_rows_and_bounds_output() {
        let mut input = records();
        input.states[0].attribution = Attribution::resolved(Profile::Developer);
        assert!(build_evidence_preview(input, SCOPE, LATE).is_err());
        let empty = V2EvidenceRecords {
            states: vec![],
            coverage: vec![],
        };
        let value = build_evidence_preview(empty, &[], LATE).unwrap();
        assert_eq!(value["profiles"], json!([]));
        assert_eq!(value["states"], json!([]));
        let mut input = records();
        let large = "x".repeat(4096);
        input.states[0].state = json!({"items": vec![large; 256]});
        let mut states = Vec::new();
        for i in 0..10 {
            let mut record = input.states[0].clone();
            record.subject = format!("system:synthetic-{i}");
            states.push(record);
        }
        input.states = states;
        assert_eq!(
            build_evidence_preview(input, SCOPE, LATE),
            Err(EvidenceProtocolError("evidence_byte_limit_or_encoding"))
        );
    }
}
