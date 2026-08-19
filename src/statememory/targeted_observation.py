"""Targeted StateMemory re-observation for approved live watcher keys."""

from __future__ import annotations

from pathlib import Path

from statememory.config import ObserverConfig
from statememory.coverage import CoverageRecord
from statememory.database import (
    initialize_database,
    list_collector_coverage,
    put_collector_coverage,
)
from statememory.snapshot_export import publish_current_snapshot


LIVE_SOURCE = "statememory-live"


def run_targeted_observation(
    database_path: Path,
    collector_key: str,
    config: ObserverConfig,
    observed_at: str,
) -> list[int]:
    """Rerun exactly one approved collector and return newly durable event IDs."""
    database_path = Path(database_path)
    initialize_database(database_path)

    if collector_key == "projects":
        event_ids, complete, status = _observe_projects(
            database_path, config, observed_at
        )
    elif collector_key == "project-descriptors":
        if not config.provenance.project_descriptors:
            event_ids, complete, status = [], True, "disabled"
        else:
            event_ids, complete, status = _observe_descriptors(
                database_path, config, observed_at
            )
    elif collector_key == "project-python-environments":
        if not config.provenance.project_environments_enabled:
            event_ids, complete, status = [], True, "disabled"
        else:
            event_ids, complete, status = _observe_project_environments(
                database_path, config, observed_at
            )
    elif collector_key in {"nvm", "uv", "rustup"}:
        event_ids, complete, status = _observe_managed_runtime(
            database_path, collector_key, config, observed_at
        )
    else:
        raise ValueError(f"unsupported live collector: {collector_key}")

    _update_live_coverage(
        database_path,
        collector_key,
        complete=complete,
        status=status,
        observed_at=observed_at,
    )
    publish_current_snapshot(
        database_path,
        config.export_root / "current-v1.json",
        generated_at=observed_at,
    )
    return event_ids


def _observe_projects(
    database_path: Path,
    config: ObserverConfig,
    observed_at: str,
) -> tuple[list[int], bool, str | None]:
    result = _collect_projects(config.projects_root)
    event_ids: list[int] = []

    for project in result.projects:
        outcome = _record_observation(
            database_path,
            state_type="project",
            subject=str(project["name"]),
            state=dict(project),
            observed_at=observed_at,
            category="project",
            first_event_type="project_discovered",
            changed_event_type="project_state_changed",
            source=LIVE_SOURCE,
        )
        if outcome.event_id is not None:
            event_ids.append(outcome.event_id)

    removals = _reconcile_removals(
        database_path,
        state_type="project",
        current_subjects={str(project["name"]) for project in result.projects},
        complete=result.complete,
        observed_at=observed_at,
        category="project",
        removed_event_type="project_removed",
        source=LIVE_SOURCE,
    )
    event_ids.extend(
        result.event_id for result in removals if result.event_id is not None
    )
    return event_ids, result.complete, result.status


def _observe_descriptors(
    database_path: Path,
    config: ObserverConfig,
    observed_at: str,
) -> tuple[list[int], bool, str | None]:
    projects = _collect_projects(config.projects_root)
    if not projects.complete:
        return [], False, projects.status

    result = _collect_project_descriptors(projects.projects)
    event_ids: list[int] = []
    subjects: set[str] = set()
    for state in result.states:
        subject = str(state["project"])
        subjects.add(subject)
        outcome = _record_observation(
            database_path,
            state_type="project_environment",
            subject=subject,
            state=dict(state),
            observed_at=observed_at,
            category="project",
            first_event_type="project_environment_discovered",
            changed_event_type="project_environment_changed",
            source=LIVE_SOURCE,
        )
        if outcome.event_id is not None:
            event_ids.append(outcome.event_id)

    authoritative = result.complete and result.status != "disabled"
    removals = _reconcile_removals(
        database_path,
        state_type="project_environment",
        current_subjects=subjects,
        complete=authoritative,
        observed_at=observed_at,
        category="project",
        removed_event_type="project_environment_removed",
        source=LIVE_SOURCE,
    )
    event_ids.extend(
        removal.event_id for removal in removals if removal.event_id is not None
    )
    return event_ids, result.complete, result.status


def _observe_project_environments(
    database_path: Path,
    config: ObserverConfig,
    observed_at: str,
) -> tuple[list[int], bool, str | None]:
    projects = _collect_projects(config.projects_root)
    if not projects.complete:
        return [], False, projects.status
    result = _collect_project_python_environments(
        projects.projects,
        config.provenance.project_environment_names,
    )
    return _persist_runtime_result(database_path, result, observed_at)


def _observe_managed_runtime(
    database_path: Path,
    key: str,
    config: ObserverConfig,
    observed_at: str,
) -> tuple[list[int], bool, str | None]:
    collectors = {
        "nvm": _collect_nvm,
        "uv": _collect_uv,
        "rustup": _collect_rustup,
    }
    result = collectors[key](config.provenance)
    return _persist_runtime_result(database_path, result, observed_at)


def _persist_runtime_result(
    database_path: Path,
    result,
    observed_at: str,
) -> tuple[list[int], bool, str | None]:
    event_ids: list[int] = []
    subjects: set[str] = set()
    for state in result.states:
        subject = _runtime_subject(state)
        subjects.add(subject)
        outcome = _record_observation(
            database_path,
            state_type="runtime",
            subject=subject,
            state=dict(state),
            observed_at=observed_at,
            category="software",
            first_event_type="runtime_discovered",
            changed_event_type="runtime_state_changed",
            source=LIVE_SOURCE,
            ignored_fields=("active_on_path",),
        )
        if outcome.event_id is not None:
            event_ids.append(outcome.event_id)

    authoritative = result.complete and result.status != "disabled"
    source = (
        "project-venv"
        if result.collector_id == "project-python-environments"
        else result.collector_id
    )
    removals = _reconcile_removals(
        database_path,
        state_type="runtime",
        current_subjects=subjects,
        complete=authoritative,
        observed_at=observed_at,
        category="software",
        removed_event_type="runtime_removed",
        source=LIVE_SOURCE,
        state_filter=lambda _subject, state: str(state.get("source") or "") == source,
    )
    event_ids.extend(
        removal.event_id for removal in removals if removal.event_id is not None
    )
    return event_ids, result.complete, result.status


def _update_live_coverage(
    database_path: Path,
    collector_id: str,
    *,
    complete: bool,
    status: str | None,
    observed_at: str,
) -> None:
    existing = {
        record.collector_id: record
        for record in list_collector_coverage(database_path)
    }
    previous = existing.get(collector_id)
    status_text = str(status) if status is not None else None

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

    put_collector_coverage(
        database_path,
        CoverageRecord(
            collector_id=collector_id,
            delivery_mode="live_watched",
            coverage_status=coverage_status,
            last_success_at=(
                observed_at
                if coverage_status == "healthy"
                else previous.last_success_at if previous is not None else None
            ),
            reason_code=(
                None
                if coverage_status == "healthy"
                else (status_text or "incomplete")[:128]
            ),
        ),
    )


def _collect_projects(root: Path):
    from statememory.project_scan import collect_projects

    return collect_projects(root)


def _collect_project_descriptors(projects):
    from statememory.project_descriptors import collect_project_descriptors

    return collect_project_descriptors(projects)


def _collect_project_python_environments(projects, names):
    from statememory.project_environment_scan import collect_project_python_environments

    return collect_project_python_environments(projects, names=names)


def _collect_nvm(config):
    from statememory.nvm_scan import collect_nvm

    return collect_nvm(config)


def _collect_uv(config):
    from statememory.uv_scan import collect_uv_pythons

    return collect_uv_pythons(config)


def _collect_rustup(config):
    from statememory.rustup_scan import collect_rustup_toolchains

    return collect_rustup_toolchains(config)


def _runtime_subject(state):
    from statememory.runtime_identity import runtime_subject

    return runtime_subject(state)


def _record_observation(*args, **kwargs):
    from statememory.observer import record_observation

    return record_observation(*args, **kwargs)


def _reconcile_removals(*args, **kwargs):
    from statememory.lifecycle import reconcile_removals

    return reconcile_removals(*args, **kwargs)
