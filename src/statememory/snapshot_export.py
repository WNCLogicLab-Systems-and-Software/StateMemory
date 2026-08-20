"""Build and atomically publish the bounded StateMemory schema-v1 snapshot."""

from __future__ import annotations

import os
from pathlib import Path
import tempfile
from typing import Any

from statememory.coverage import CoverageRecord
from statememory.database import (
    ObservedStateRecord,
    current_revision,
    list_collector_coverage,
    list_observed_state_records,
    put_collector_coverage,
)
from statememory.protocol import (
    MAX_SNAPSHOT_BYTES,
    ProtocolValidationError,
    canonical_json_bytes as _canonical_json_bytes,
    validate_snapshot,
)


def build_current_snapshot(database_path: Path, *, generated_at: str) -> dict[str, Any]:
    coverage_records = list_collector_coverage(database_path)
    coverage = {
        record.collector_id: {
            "delivery_mode": record.delivery_mode,
            "coverage_status": record.coverage_status,
            "last_success_at": record.last_success_at,
            **({"reason_code": record.reason_code} if record.reason_code is not None else {}),
        }
        for record in coverage_records
    }
    coverage_by_id = {record.collector_id: record for record in coverage_records}

    states: dict[str, list[dict[str, Any]]] = {
        "system": [],
        "software": [],
        "runtimes": [],
        "projects": [],
        "git": [],
        "environments": [],
    }

    for record in list_observed_state_records(database_path):
        if record.state_type == "project":
            _append_project(states, record, coverage_by_id)
        elif record.state_type == "runtime":
            _append_runtime(states, record, coverage_by_id)
        elif record.state_type == "project_environment":
            _append_environment(states, record, coverage_by_id)

    for values in states.values():
        values.sort(key=lambda item: (str(item["subject"]), str(item["state"])))

    revision = current_revision(database_path)
    snapshot = {
        "protocol": "logiclab-statememory",
        "schema_version": 1,
        "snapshot_id": f"snap-{revision}",
        "revision": revision,
        "generated_at": generated_at,
        "coverage": coverage,
        "states": states,
    }
    return validate_snapshot(snapshot)


def persist_periodic_scan_coverage(
    database_path: Path,
    coverage: dict[str, dict[str, object]],
    *,
    observed_at: str,
) -> None:
    """Persist a full-scan coverage result without downgrading live delivery mode."""
    existing = {record.collector_id: record for record in list_collector_coverage(database_path)}
    for collector_id, raw in sorted(coverage.items()):
        previous = existing.get(collector_id)
        complete = bool(raw.get("complete", False))
        raw_status = raw.get("status")
        status_text = str(raw_status) if raw_status is not None else None
        if status_text == "disabled":
            coverage_status = "unavailable"
        elif complete:
            coverage_status = "healthy"
        elif status_text is not None and (
            "unavailable" in status_text or "not-readable" in status_text
        ):
            coverage_status = "unavailable"
        else:
            coverage_status = "degraded"
        last_success_at = (
            observed_at
            if coverage_status == "healthy"
            else previous.last_success_at if previous is not None else None
        )
        reason_code = None if coverage_status == "healthy" else (status_text or "incomplete")[:128]
        put_collector_coverage(
            database_path,
            CoverageRecord(
                collector_id=collector_id,
                delivery_mode=(previous.delivery_mode if previous is not None else "periodic"),
                coverage_status=coverage_status,
                last_success_at=last_success_at,
                reason_code=reason_code,
            ),
        )


def publish_current_snapshot(
    database_path: Path,
    export_path: Path,
    *,
    generated_at: str,
) -> Path:
    """Publish a complete validated snapshot by same-directory atomic replace."""
    candidate = build_current_snapshot(database_path, generated_at=generated_at)
    payload = canonical_json_bytes(candidate)
    if len(payload) > MAX_SNAPSHOT_BYTES:
        raise ProtocolValidationError("snapshot_too_large")

    export_path = Path(export_path)

    if export_path.parent.is_symlink():
        raise RuntimeError("StateMemory export directory must not be a symlink")

    export_path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)

    if export_path.parent.stat().st_uid != os.geteuid():
        raise RuntimeError("StateMemory export directory is not owned by the current user")

    export_path.parent.chmod(0o700)
    temporary_path: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="wb",
            prefix=f".{export_path.name}.",
            suffix=".tmp",
            dir=export_path.parent,
            delete=False,
        ) as handle:
            temporary_path = Path(handle.name)
            handle.write(payload)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary_path, export_path)
        temporary_path = None
        export_path.chmod(0o600)
        return export_path
    finally:
        if temporary_path is not None:
            try:
                temporary_path.unlink()
            except FileNotFoundError:
                pass


def canonical_json_bytes(value: object) -> bytes:
    return _canonical_json_bytes(value)


def _append_project(
    states: dict[str, list[dict[str, Any]]],
    record: ObservedStateRecord,
    coverage_by_id: dict[str, object],
) -> None:
    state = record.state
    delivery_mode = _delivery_mode(coverage_by_id, "projects")
    project_state = {
        "name": str(state.get("name") or record.subject),
        "path": str(state.get("path") or ""),
        "types": sorted(str(item) for item in state.get("types", []) if isinstance(item, str)),
    }
    states["projects"].append(_envelope(record, delivery_mode, project_state))

    git = state.get("git")
    if isinstance(git, dict):
        git_state = {
            "is_repo": bool(git.get("is_repo", False)),
            "branch": _optional_string(git.get("branch")),
            "head": _optional_string(git.get("head")),
            "last_commit_at": _optional_string(git.get("last_commit_at")),
            "remote": _optional_string(git.get("remote")),
            "dirty": bool(git.get("dirty", False)),
        }
        states["git"].append(_envelope(record, delivery_mode, git_state))


def _append_runtime(
    states: dict[str, list[dict[str, Any]]],
    record: ObservedStateRecord,
    coverage_by_id: dict[str, object],
) -> None:
    state = record.state
    collector_id = str(state.get("source") or "path")
    if collector_id == "project-venv":
        collector_id = "project-python-environments"
    delivery_mode = _delivery_mode(coverage_by_id, collector_id)
    projected = {
        "name": str(state.get("name") or record.subject),
        "version": _optional_string(state.get("version")),
        "executable_path": _optional_string(state.get("executable_path")),
        "real_path": _optional_string(state.get("real_path")),
        "manager": _optional_string(state.get("manager")),
        "source": _optional_string(state.get("source")),
        "scope": _optional_string(state.get("scope")),
        "project": _optional_string(state.get("project")),
        "active_on_path": bool(state.get("active_on_path", False)),
    }
    states["runtimes"].append(_envelope(record, delivery_mode, projected))


def _append_environment(
    states: dict[str, list[dict[str, Any]]],
    record: ObservedStateRecord,
    coverage_by_id: dict[str, object],
) -> None:
    state = record.state
    delivery_mode = _delivery_mode(coverage_by_id, "project-descriptors")
    project = str(state.get("project") or record.subject)
    project_path = str(state.get("project_path") or "")
    descriptors = state.get("descriptors", [])
    if not isinstance(descriptors, list):
        return
    for descriptor in descriptors:
        if not isinstance(descriptor, dict):
            continue
        descriptor_path = descriptor.get("path")
        digest = descriptor.get("sha256")
        size = descriptor.get("size")
        if not isinstance(descriptor_path, str) or not isinstance(digest, str):
            continue
        if isinstance(size, bool) or not isinstance(size, int):
            continue
        requirements = descriptor.get("requirements")
        if not isinstance(requirements, dict):
            requirements = {}
        projected_requirements = {
            str(key): str(value)
            for key, value in requirements.items()
            if key in {"node", "python", "rust", "godot"} and isinstance(value, str)
        }
        environment_record = ObservedStateRecord(
            state_type=record.state_type,
            subject=f"{project}:{descriptor_path}",
            observed_at=record.observed_at,
            state=record.state,
        )
        projected = {
            "project": project,
            "project_path": project_path,
            "descriptor_path": descriptor_path,
            "size": size,
            "sha256": digest,
            "requirements": projected_requirements,
        }
        states["environments"].append(
            _envelope(environment_record, delivery_mode, projected)
        )


def _envelope(
    record: ObservedStateRecord,
    delivery_mode: str,
    state: dict[str, Any],
) -> dict[str, Any]:
    return {
        "subject": record.subject,
        "observed_at": record.observed_at,
        "source": "statememory",
        "confidence": "direct",
        "delivery_mode": delivery_mode,
        "state": state,
    }


def _delivery_mode(coverage_by_id: dict[str, object], collector_id: str) -> str:
    record = coverage_by_id.get(collector_id)
    mode = getattr(record, "delivery_mode", None)
    return mode if mode in {"live_watched", "periodic"} else "periodic"


def _optional_string(value: object) -> str | None:
    return value if isinstance(value, str) and value else None
