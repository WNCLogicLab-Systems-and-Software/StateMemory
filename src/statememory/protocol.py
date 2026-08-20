"""Versioned, bounded wire-contract validation for StateMemory ↔ BEAR."""

from __future__ import annotations

from dataclasses import dataclass
from datetime import datetime
import json
import re
from typing import Any, Callable

from statememory.coverage import COVERAGE_STATUSES, DELIVERY_MODES

SCHEMA_VERSION = 1
MAX_SNAPSHOT_BYTES = 8 * 1024 * 1024
MAX_LIVE_EVENT_BYTES = 64 * 1024
MAX_BEAR_PROVENANCE_BYTES = 64 * 1024
MAX_ACK_BYTES = 4 * 1024
MAX_SUBJECT_BYTES = 512
MAX_TEXT_BYTES = 512
MAX_PATH_BYTES = 4096
MAX_REASON_CODE_BYTES = 128
MAX_STATE_RECORDS_PER_CATEGORY = 25_000

_RFC3339_WITH_OFFSET = re.compile(
    r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$"
)
_HEX40 = re.compile(r"^[0-9a-fA-F]{40}$")
_HEX64 = re.compile(r"^[0-9a-fA-F]{64}$")


class ProtocolValidationError(ValueError):
    def __init__(self, code: str, message: str | None = None):
        self.code = code
        super().__init__(message or code)


@dataclass(frozen=True)
class ValidatedBearEvent:
    event_id: str
    origin: str
    occurred_at: str
    category: str
    event_type: str
    subject: str
    details: dict[str, Any]

    def to_wire(self) -> dict[str, Any]:
        return {
            "protocol": "bear-provenance",
            "schema_version": 1,
            "event_id": self.event_id,
            "origin": self.origin,
            "occurred_at": self.occurred_at,
            "category": self.category,
            "event_type": self.event_type,
            "subject": self.subject,
            "details": dict(self.details),
        }


_FORBIDDEN_DETAIL_KEYS = frozenset({
    "password", "token", "api_key", "authorization", "cookie",
    "private_key", "prompt", "response", "stdout", "stderr",
    "transcript", "clipboard", "environment", "env", "secret",
})

# event_type -> (category, required fields, optional fields)
_BEAR_EVENT_SCHEMAS: dict[str, tuple[str, dict[str, str], dict[str, str]]] = {
    "runtime.started": ("runtime", {}, {"build_version": "text", "instance_id": "text"}),
    "runtime.stopped": ("runtime", {}, {"reason_code": "reason"}),
    "runtime.recovered": ("runtime", {"recovery_mode": "text"}, {"reason_code": "reason"}),
    "runtime.failed": ("runtime", {"reason_code": "reason"}, {}),
    "service.health_changed": ("service-health", {"service": "text", "previous_status": "text", "status": "text"}, {}),
    "profile.activated": ("operating-profile", {"previous_profile": "text", "profile": "text", "activation": "text"}, {"reason_codes": "text_list"}),
    "profile.autonomy_changed": ("operating-profile", {"mode": "text"}, {}),
    "profile.lock_changed": ("operating-profile", {"locked": "bool"}, {"profile": "text", "expires_at_unix_seconds": "int"}),
    "resource.budget_proposed": ("resource-authority", {"hardware_changed": "bool"}, {}),
    "resource.budget_approved": ("resource-authority", {"overridden_resources": "int"}, {}),
    "resource.budget_rejected": ("resource-authority", {"reason_code": "reason"}, {}),
    "resource.authority_changed": ("resource-authority", {"resource": "text", "change": "text"}, {"value": "int"}),
    "hardware.profile_approved": ("hardware-profile", {}, {"fingerprint": "text"}),
    "capability.available": ("capability", {"capability_id": "text", "name": "text", "owner": "text"}, {}),
    "capability.approved": ("capability", {"requester": "text", "capability_id": "text", "grant_id": "text"}, {}),
    "capability.revoked": ("capability", {"requester": "text", "capability_id": "text", "grant_id": "text"}, {}),
    "model.loaded": ("model", {"model": "text"}, {"provider": "text"}),
    "model.unloaded": ("model", {"model": "text"}, {"provider": "text"}),
    "project.identity_approved": ("project", {"project_id": "text"}, {}),
    "project_memory.approved": ("project-memory", {"project_id": "text", "memory_id": "text", "kind": "text"}, {}),
    "project_memory.rejected": ("project-memory", {"project_id": "text", "kind": "text"}, {}),
    "project_memory.superseded": ("project-memory", {"project_id": "text", "previous_memory_id": "text", "memory_id": "text"}, {}),
    "project_memory.forgotten": ("project-memory", {"project_id": "text", "memory_id": "text"}, {}),
    "configuration.migrated": ("configuration", {"component": "text", "from_version": "int", "to_version": "int"}, {}),
    "performance.baseline_recorded": ("performance", {"name": "text"}, {"cpu_millis": "int", "rss_kib": "int", "duration_seconds": "int"}),
}


def canonical_json_bytes(value: object) -> bytes:
    return json.dumps(
        value,
        ensure_ascii=False,
        sort_keys=True,
        separators=(",", ":"),
    ).encode("utf-8")


def validate_snapshot(snapshot: dict[str, Any]) -> dict[str, Any]:
    _require_mapping(snapshot, "snapshot")
    _require_protocol(snapshot, "logiclab-statememory")
    _require_schema1(snapshot)
    for field in ("snapshot_id", "revision", "generated_at", "coverage", "states"):
        _require_field(snapshot, field)

    _bounded_text(snapshot["snapshot_id"], "snapshot_id", MAX_TEXT_BYTES)
    _nonnegative_int(snapshot["revision"], "revision")
    _rfc3339(snapshot["generated_at"], "generated_at")

    coverage = _require_mapping(snapshot["coverage"], "coverage")
    for collector_id, raw in coverage.items():
        _bounded_text(collector_id, "collector_id", MAX_TEXT_BYTES)
        item = _require_mapping(raw, f"coverage.{collector_id}")
        for field in ("delivery_mode", "coverage_status"):
            _require_field(item, field)
        if item["delivery_mode"] not in DELIVERY_MODES:
            raise ProtocolValidationError("invalid_delivery_mode")
        if item["coverage_status"] not in COVERAGE_STATUSES:
            raise ProtocolValidationError("invalid_coverage_status")
        if item.get("last_success_at") is not None:
            _rfc3339(item["last_success_at"], "last_success_at")
        if item.get("reason_code") is not None:
            _bounded_text(item["reason_code"], "reason_code", MAX_REASON_CODE_BYTES)

    states = _require_mapping(snapshot["states"], "states")
    categories: dict[str, Callable[[dict[str, Any]], None] | None] = {
        "system": None,
        "software": None,
        "runtimes": _validate_runtime_state,
        "projects": _validate_project_state,
        "git": _validate_git_state,
        "environments": _validate_environment_state,
    }
    for category, state_validator in categories.items():
        _require_field(states, category)
        records = states[category]
        if not isinstance(records, list):
            raise ProtocolValidationError("invalid_state_collection")
        if len(records) > MAX_STATE_RECORDS_PER_CATEGORY:
            raise ProtocolValidationError("too_many_state_records")
        if state_validator is None and records:
            raise ProtocolValidationError("unsupported_state_category")
        for record in records:
            _validate_evidence_record(record, state_validator)

    if len(canonical_json_bytes(snapshot)) > MAX_SNAPSHOT_BYTES:
        raise ProtocolValidationError("snapshot_too_large")
    return snapshot


def validate_live_event(event: dict[str, Any]) -> dict[str, Any]:
    _require_mapping(event, "live_event")
    if len(canonical_json_bytes(event)) > MAX_LIVE_EVENT_BYTES:
        raise ProtocolValidationError("live_event_too_large")
    _require_protocol(event, "logiclab-statememory-event")
    _require_schema1(event)
    for field in (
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
    ):
        _require_field(event, field)
    if event["origin"] != "statememory":
        raise ProtocolValidationError("invalid_origin")
    _bounded_text(event["event_id"], "event_id", MAX_TEXT_BYTES)
    _nonnegative_int(event["revision"], "revision")
    _rfc3339(event["occurred_at"], "occurred_at")
    _rfc3339(event["observed_at"], "observed_at")
    category = _bounded_text(event["category"], "category", MAX_TEXT_BYTES)
    _bounded_text(event["event_type"], "event_type", MAX_TEXT_BYTES)
    _bounded_text(event["subject"], "subject", MAX_SUBJECT_BYTES)
    _bounded_text(event["confidence"], "confidence", MAX_TEXT_BYTES)

    validators = {
        "git": _validate_git_state,
        "project": _validate_project_state,
        "runtime": _validate_runtime_state,
        "environment": _validate_environment_state,
    }
    validator = validators.get(category)
    if validator is None:
        raise ProtocolValidationError("invalid_event_category")
    for field in ("before", "after"):
        value = event[field]
        if value is not None:
            validator(_require_mapping(value, field))
    return event


def validate_bear_provenance(event: dict[str, Any]) -> ValidatedBearEvent:
    """Validate and normalize one allowlisted BEAR provenance event."""
    _require_mapping(event, "bear_provenance")
    if len(canonical_json_bytes(event)) > MAX_BEAR_PROVENANCE_BYTES:
        raise ProtocolValidationError("bear_provenance_too_large")
    _require_protocol(event, "bear-provenance")
    _require_schema1(event)
    for field in (
        "event_id", "origin", "occurred_at", "category",
        "event_type", "subject", "details",
    ):
        _require_field(event, field)
    if event["origin"] != "bear":
        raise ProtocolValidationError("invalid_origin")

    event_id = _bounded_text(event["event_id"], "event_id", MAX_TEXT_BYTES)
    occurred_at = _rfc3339(event["occurred_at"], "occurred_at")
    category = _bounded_text(event["category"], "category", MAX_TEXT_BYTES)
    event_type = _bounded_text(event["event_type"], "event_type", MAX_TEXT_BYTES)
    subject = _bounded_text(event["subject"], "subject", MAX_SUBJECT_BYTES)

    schema = _BEAR_EVENT_SCHEMAS.get(event_type)
    if schema is None:
        raise ProtocolValidationError("unsupported_bear_event_type")
    expected_category, required, optional = schema
    if category != expected_category:
        raise ProtocolValidationError("invalid_bear_category")

    raw_details = _require_mapping(event["details"], "details")
    normalized_keys = {_normalize_field_name(key) for key in raw_details}
    if normalized_keys & _FORBIDDEN_DETAIL_KEYS:
        raise ProtocolValidationError("forbidden_field")
    allowed = set(required) | set(optional)
    if set(raw_details) - allowed:
        raise ProtocolValidationError("unknown_detail_field")
    missing = set(required) - set(raw_details)
    if missing:
        raise ProtocolValidationError("missing_detail_field")

    normalized: dict[str, Any] = {}
    field_types = {**required, **optional}
    for key, value in raw_details.items():
        normalized[key] = _validate_detail_value(key, value, field_types[key])

    return ValidatedBearEvent(
        event_id=event_id,
        origin="bear",
        occurred_at=occurred_at,
        category=category,
        event_type=event_type,
        subject=subject,
        details=normalized,
    )


def _normalize_field_name(value: object) -> str:
    text = str(value).strip().lower().replace("-", "_")
    return text


def _validate_detail_value(field: str, value: object, kind: str) -> Any:
    if kind == "text":
        return _bounded_text(value, field, MAX_TEXT_BYTES)
    if kind == "reason":
        return _bounded_text(value, field, MAX_REASON_CODE_BYTES)
    if kind == "int":
        return _nonnegative_int(value, field)
    if kind == "bool":
        if not isinstance(value, bool):
            raise ProtocolValidationError("invalid_detail_value", field)
        return value
    if kind == "text_list":
        if not isinstance(value, list) or len(value) > 16:
            raise ProtocolValidationError("invalid_detail_value", field)
        return [_bounded_text(item, field, MAX_REASON_CODE_BYTES) for item in value]
    raise ProtocolValidationError("invalid_detail_schema", field)


def _validate_evidence_record(
    record: dict[str, Any],
    state_validator: Callable[[dict[str, Any]], None] | None,
) -> None:
    item = _require_mapping(record, "state_record")
    for field in ("subject", "observed_at", "source", "confidence", "delivery_mode", "state"):
        _require_field(item, field)
    _bounded_text(item["subject"], "subject", MAX_SUBJECT_BYTES)
    _rfc3339(item["observed_at"], "observed_at")
    _bounded_text(item["source"], "source", MAX_TEXT_BYTES)
    _bounded_text(item["confidence"], "confidence", MAX_TEXT_BYTES)
    if item["delivery_mode"] not in DELIVERY_MODES:
        raise ProtocolValidationError("invalid_delivery_mode")
    state = _require_mapping(item["state"], "state")
    if state_validator is not None:
        state_validator(state)


def _validate_project_state(state: dict[str, Any]) -> None:
    _reject_unknown_fields(state, {"name", "path", "types"})
    _bounded_text(state.get("name"), "project.name", MAX_SUBJECT_BYTES)
    _bounded_text(state.get("path"), "project.path", MAX_PATH_BYTES)
    types = state.get("types")
    if not isinstance(types, list) or len(types) > 32:
        raise ProtocolValidationError("invalid_project_types")
    for item in types:
        _bounded_text(item, "project.type", MAX_TEXT_BYTES)


def _validate_git_state(state: dict[str, Any]) -> None:
    allowed = {"is_repo", "branch", "head", "last_commit_at", "remote", "dirty"}
    _reject_unknown_fields(state, allowed)
    if not isinstance(state.get("is_repo"), bool):
        raise ProtocolValidationError("invalid_git_state")
    if not isinstance(state.get("dirty"), bool):
        raise ProtocolValidationError("invalid_git_state")
    for field, limit in (("branch", MAX_PATH_BYTES), ("remote", MAX_PATH_BYTES)):
        if state.get(field) is not None:
            _bounded_text(state[field], f"git.{field}", limit)
    if state.get("head") is not None:
        head = _bounded_text(state["head"], "git.head", 64)
        if not _HEX40.fullmatch(head):
            raise ProtocolValidationError("invalid_git_head")
    if state.get("last_commit_at") is not None:
        _rfc3339(state["last_commit_at"], "git.last_commit_at")


def _validate_runtime_state(state: dict[str, Any]) -> None:
    allowed = {
        "name",
        "version",
        "executable_path",
        "real_path",
        "manager",
        "source",
        "scope",
        "project",
        "active_on_path",
    }
    _reject_unknown_fields(state, allowed)
    _bounded_text(state.get("name"), "runtime.name", MAX_TEXT_BYTES)
    for field in ("version", "manager", "source", "scope", "project"):
        if state.get(field) is not None:
            _bounded_text(state[field], f"runtime.{field}", MAX_TEXT_BYTES)
    for field in ("executable_path", "real_path"):
        if state.get(field) is not None:
            _bounded_text(state[field], f"runtime.{field}", MAX_PATH_BYTES)
    if not isinstance(state.get("active_on_path"), bool):
        raise ProtocolValidationError("invalid_runtime_state")


def _validate_environment_state(state: dict[str, Any]) -> None:
    allowed = {
        "project",
        "project_path",
        "descriptor_path",
        "size",
        "sha256",
        "requirements",
    }
    _reject_unknown_fields(state, allowed)
    _bounded_text(state.get("project"), "environment.project", MAX_SUBJECT_BYTES)
    _bounded_text(state.get("project_path"), "environment.project_path", MAX_PATH_BYTES)
    _bounded_text(state.get("descriptor_path"), "environment.descriptor_path", MAX_PATH_BYTES)
    size = state.get("size")
    if isinstance(size, bool) or not isinstance(size, int) or size < 0:
        raise ProtocolValidationError("invalid_environment_size")
    digest = _bounded_text(state.get("sha256"), "environment.sha256", 64)
    if not _HEX64.fullmatch(digest):
        raise ProtocolValidationError("invalid_environment_sha256")
    requirements = state.get("requirements", {})
    requirements = _require_mapping(requirements, "environment.requirements")
    if set(requirements) - {"node", "python", "rust", "godot"}:
        raise ProtocolValidationError("invalid_environment_requirement")
    for key, value in requirements.items():
        _bounded_text(value, f"environment.requirements.{key}", MAX_TEXT_BYTES)


def _require_mapping(value: object, field: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise ProtocolValidationError("invalid_type", field)
    return value


def _require_field(mapping: dict[str, Any], field: str) -> None:
    if field not in mapping:
        raise ProtocolValidationError("missing_field", field)


def _require_protocol(mapping: dict[str, Any], expected: str) -> None:
    _require_field(mapping, "protocol")
    if mapping["protocol"] != expected:
        raise ProtocolValidationError("invalid_protocol")


def _require_schema1(mapping: dict[str, Any]) -> None:
    _require_field(mapping, "schema_version")
    version = mapping["schema_version"]
    if isinstance(version, bool) or not isinstance(version, int):
        raise ProtocolValidationError("invalid_schema")
    if version != SCHEMA_VERSION:
        raise ProtocolValidationError("incompatible_schema")


def _bounded_text(value: object, field: str, byte_limit: int) -> str:
    if not isinstance(value, str) or not value:
        raise ProtocolValidationError("invalid_text", field)
    if len(value.encode("utf-8")) > byte_limit:
        raise ProtocolValidationError("text_too_large", field)
    if any(ord(character) < 32 and character not in "\t" for character in value):
        raise ProtocolValidationError("invalid_text", field)
    return value


def _nonnegative_int(value: object, field: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        raise ProtocolValidationError("invalid_integer", field)
    return value


def _rfc3339(value: object, field: str) -> str:
    text = _bounded_text(value, field, MAX_TEXT_BYTES)
    if not _RFC3339_WITH_OFFSET.fullmatch(text):
        raise ProtocolValidationError("invalid_timestamp", field)
    try:
        datetime.fromisoformat(text.replace("Z", "+00:00"))
    except ValueError as error:
        raise ProtocolValidationError("invalid_timestamp", field) from error
    return text


def _reject_unknown_fields(mapping: dict[str, Any], allowed: set[str]) -> None:
    if set(mapping) - allowed:
        raise ProtocolValidationError("unknown_state_field")
