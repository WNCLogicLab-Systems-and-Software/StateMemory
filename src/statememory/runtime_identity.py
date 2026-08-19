"""Stable runtime installation identity and evidence reconciliation."""

from __future__ import annotations

import hashlib
import re
from collections.abc import Iterable

from statememory.provenance import CollectorResult


def runtime_identity_key(state: dict[str, object]) -> tuple[str, str, str, str]:
    """Return an installation-context identity independent of PATH aliases."""
    kind = str(state.get("kind") or state.get("name") or "unknown")
    manager = str(state.get("manager") or "path")
    project = str(state.get("project") or "")
    real_path = str(state.get("real_path") or state.get("executable_path") or "")
    install_root = str(state.get("install_root") or "")

    # System/fallback PATH evidence represents the resolved executable itself,
    # so equivalent wrappers remain one installation. Manager/project runtimes
    # are installation-identical by their manager-owned root, keeping a venv
    # distinct from the interpreter it ultimately resolves to.
    anchor = (
        real_path
        if manager in {"system", "path", "snap"}
        else (install_root or real_path)
    )
    return kind, manager, anchor, project


def runtime_subject(state: dict[str, object]) -> str:
    """Build a durable human-readable subject for one runtime installation."""
    kind, manager, anchor, project = runtime_identity_key(state)
    subject = f"{kind} [{manager}] @ {anchor or 'unknown'}"
    if project:
        subject += f" (project {project})"
    return subject


def runtime_detail_filename(
    state: dict[str, object],
    *,
    duplicate_name_count: int,
) -> str:
    """Return a human-safe detail filename unique to one installation identity."""
    name = str(state.get("name") or state.get("kind") or "runtime")
    if duplicate_name_count <= 1:
        return _safe_filename(name)

    manager = str(state.get("manager") or "path")
    project = str(state.get("project") or "")
    toolchain = str(state.get("toolchain") or "")
    qualifier = project or toolchain or manager
    identity = "\0".join(runtime_identity_key(state)).encode("utf-8")
    suffix = hashlib.sha256(identity).hexdigest()[:8]
    return _safe_filename(f"{name} — {qualifier} — {suffix}")


def reconcile_runtime_evidence(
    path_states: Iterable[dict[str, object]],
    managed_results: Iterable[CollectorResult],
) -> list[dict[str, object]]:
    """Merge PATH activation with manager-owned installation evidence."""
    reconciled: dict[tuple[str, str, str, str], dict[str, object]] = {}

    for result in managed_results:
        for state in result.states:
            normalized = dict(state)
            normalized["active_on_path"] = False
            reconciled[runtime_identity_key(normalized)] = normalized

    for path_state in path_states:
        state = dict(path_state)
        state["active_on_path"] = True
        key = runtime_identity_key(state)
        existing = reconciled.get(key)
        if existing is None:
            reconciled[key] = state
            continue

        # Keep manager-owned provenance as the authoritative installation record
        # while carrying only the volatile activation fact from PATH evidence.
        existing["active_on_path"] = True
        if not existing.get("version") and state.get("version"):
            existing["version"] = state["version"]

    return sorted(reconciled.values(), key=runtime_subject)


def _safe_filename(value: str) -> str:
    cleaned = re.sub(r"[<>:\"/\\|?*]", "-", value)
    cleaned = re.sub(r"\s+", " ", cleaned).strip().strip(".")
    return cleaned or "runtime"
