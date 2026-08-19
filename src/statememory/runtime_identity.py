"""Stable runtime installation identity and evidence reconciliation."""

from __future__ import annotations

from collections.abc import Iterable

from statememory.provenance import CollectorResult


def runtime_identity_key(state: dict[str, object]) -> tuple[str, str, str, str]:
    """Return an installation-context identity independent of PATH aliases."""
    kind = str(state.get("kind") or state.get("name") or "unknown")
    manager = str(state.get("manager") or "path")
    project = str(state.get("project") or "")
    real_path = str(state.get("real_path") or state.get("executable_path") or "")
    install_root = str(state.get("install_root") or "")

    # System runtimes are installation-identical by their canonical executable.
    # Managed/project runtimes are installation-identical by the manager-owned
    # root so a venv never collapses into its base interpreter.
    anchor = real_path if manager == "system" else (install_root or real_path)
    return kind, manager, anchor, project


def runtime_subject(state: dict[str, object]) -> str:
    """Build a durable human-readable subject for one runtime installation."""
    kind, manager, anchor, project = runtime_identity_key(state)
    subject = f"{kind} [{manager}] @ {anchor or 'unknown'}"
    if project:
        subject += f" (project {project})"
    return subject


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
