"""One bounded StateMemory workstation observation pass."""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from statememory.database import (
    delete_observed_state,
    get_observed_state,
    initialize_database,
    list_observed_states,
    put_observed_state,
)
from statememory.history import (
    list_events_by_types,
    list_events_for_date,
    summarize_history,
)
from statememory.lifecycle import record_removal, reconcile_removals
from statememory.nvm_scan import collect_nvm
from statememory.observer import record_observation
from statememory.project_descriptors import collect_project_descriptors
from statememory.project_environment_scan import collect_project_python_environments
from statememory.project_metadata_views import render_project_metadata_views
from statememory.project_scan import collect_projects
from statememory.provenance import CollectorResult, ProvenanceConfig
from statememory.provenance_views import render_system_provenance
from statememory.renderers import render_generated_views
from statememory.runtime_identity import reconcile_runtime_evidence, runtime_subject
from statememory.runtime_scan import DEFAULT_RUNTIME_SPECS, RuntimeSpec, scan_runtimes
from statememory.rustup_scan import collect_rustup_toolchains
from statememory.snapshot_export import (
    persist_periodic_scan_coverage,
    publish_current_snapshot,
)
from statememory.uv_scan import collect_uv_pythons


_SETUP_EVENT_TYPES = (
    "software_installed",
    "software_upgraded",
    "software_removed",
    "software_purged",
)

_PROVENANCE_EVENT_TYPES = (
    "runtime_discovered",
    "runtime_state_changed",
    "runtime_removed",
    "project_discovered",
    "project_state_changed",
    "project_removed",
    "project_environment_discovered",
    "project_environment_changed",
    "project_environment_removed",
)


@dataclass(frozen=True)
class ScanResult:
    projects: int
    runtimes: int
    changes: int
    generated_files: int
    dry_run: bool
    project_environments: int = 0
    project_descriptors: int = 0
    coverage: dict[str, dict[str, object]] = field(default_factory=dict)


def run_scan(
    *,
    database_path: Path,
    projects_root: Path,
    generated_root: Path,
    observed_at: str,
    dry_run: bool = False,
    runtime_search_path: str | None = None,
    runtime_specs: (
        tuple[RuntimeSpec, ...]
        | tuple[tuple[str, tuple[str, ...], tuple[str, ...]], ...]
    ) = DEFAULT_RUNTIME_SPECS,
    project_metadata: dict[str, dict[str, str]] | None = None,
    provenance_config: ProvenanceConfig | None = None,
) -> ScanResult:
    """Collect bounded workstation provenance and persist only meaningful changes."""
    normalized_specs = tuple(
        spec if isinstance(spec, RuntimeSpec) else RuntimeSpec(*spec)
        for spec in runtime_specs
    )
    project_result = collect_projects(Path(projects_root))
    projects = list(project_result.projects)
    path_runtimes = scan_runtimes(
        specs=normalized_specs,
        search_path=runtime_search_path,
    )

    provenance_enabled = provenance_config is not None
    config = provenance_config or ProvenanceConfig(
        nvm_enabled=False,
        uv_enabled=False,
        rustup_enabled=False,
        project_environments_enabled=False,
        project_descriptors=False,
    )

    if provenance_enabled:
        manager_results = [
            collect_nvm(config),
            collect_uv_pythons(config),
            collect_rustup_toolchains(config),
        ]
        project_environment_result = (
            collect_project_python_environments(
                projects,
                names=config.project_environment_names,
            )
            if config.project_environments_enabled
            else CollectorResult(
                "project-python-environments",
                True,
                (),
                "disabled",
            )
        )
        descriptor_result = (
            collect_project_descriptors(projects)
            if config.project_descriptors
            else CollectorResult(
                "project-descriptors",
                True,
                (),
                "disabled",
            )
        )
    else:
        manager_results = []
        project_environment_result = CollectorResult(
            "project-python-environments",
            True,
            (),
            "disabled",
        )
        descriptor_result = CollectorResult(
            "project-descriptors",
            True,
            (),
            "disabled",
        )

    descriptor_states = list(descriptor_result.states)
    runtimes = reconcile_runtime_evidence(
        path_runtimes,
        [*manager_results, project_environment_result],
    )
    coverage = _coverage(
        project_result_complete=project_result.complete,
        project_result_status=project_result.status,
        manager_results=manager_results,
        project_environment_result=project_environment_result,
        project_descriptor_result=descriptor_result,
    )

    if dry_run:
        return ScanResult(
            projects=len(projects),
            runtimes=len(runtimes),
            changes=0,
            generated_files=0,
            dry_run=True,
            project_environments=len(project_environment_result.states),
            project_descriptors=len(descriptor_states),
            coverage=coverage,
        )

    database_path = Path(database_path)
    initialize_database(database_path)
    changes = 0

    for project in projects:
        result = record_observation(
            database_path,
            state_type="project",
            subject=str(project["name"]),
            state=project,
            observed_at=observed_at,
            category="project",
            first_event_type="project_discovered",
            changed_event_type="project_state_changed",
        )
        changes += int(result.changed)

    for runtime in runtimes:
        subject = runtime_subject(runtime)
        _migrate_legacy_runtime_current_state(
            database_path,
            runtime=runtime,
            subject=subject,
            observed_at=observed_at,
        )
        result = record_observation(
            database_path,
            state_type="runtime",
            subject=subject,
            state=runtime,
            observed_at=observed_at,
            category="software",
            first_event_type="runtime_discovered",
            changed_event_type="runtime_state_changed",
            ignored_fields=("active_on_path",),
        )
        changes += int(result.changed)

    descriptor_subjects: set[str] = set()
    for state in descriptor_states:
        subject = str(state["project"])
        descriptor_subjects.add(subject)
        result = record_observation(
            database_path,
            state_type="project_environment",
            subject=subject,
            state=state,
            observed_at=observed_at,
            category="project",
            first_event_type="project_environment_discovered",
            changed_event_type="project_environment_changed",
        )
        changes += int(result.changed)

    changes += len(
        reconcile_removals(
            database_path,
            state_type="project",
            current_subjects={str(project["name"]) for project in projects},
            complete=project_result.complete,
            observed_at=observed_at,
            category="project",
            removed_event_type="project_removed",
        )
    )

    descriptor_removal_complete = (
        provenance_enabled
        and config.project_descriptors
        and project_result.complete
        and descriptor_result.complete
        and descriptor_result.status != "disabled"
    )
    changes += len(
        reconcile_removals(
            database_path,
            state_type="project_environment",
            current_subjects=descriptor_subjects,
            complete=descriptor_removal_complete,
            observed_at=observed_at,
            category="project",
            removed_event_type="project_environment_removed",
        )
    )

    current_by_source = _runtime_subjects_by_source(runtimes)
    path_results, retained_path_states = _reconcile_path_runtime_absence(
        database_path,
        current_subjects=current_by_source.get("path", set()),
        observed_at=observed_at,
    )
    changes += len(path_results)
    if retained_path_states:
        existing_subjects = {runtime_subject(runtime) for runtime in runtimes}
        for state in retained_path_states:
            if runtime_subject(state) not in existing_subjects:
                runtimes.append(state)
        runtimes.sort(key=runtime_subject)
        current_by_source = _runtime_subjects_by_source(runtimes)

    for manager_result in manager_results:
        authoritative = manager_result.complete and manager_result.status != "disabled"
        changes += len(
            reconcile_removals(
                database_path,
                state_type="runtime",
                current_subjects=current_by_source.get(manager_result.collector_id, set()),
                complete=authoritative,
                observed_at=observed_at,
                category="software",
                removed_event_type="runtime_removed",
                state_filter=lambda _subject, state, source=manager_result.collector_id: _runtime_owned_by(
                    state, source
                ),
            )
        )

    project_environment_complete = (
        provenance_enabled
        and config.project_environments_enabled
        and project_result.complete
        and project_environment_result.complete
        and project_environment_result.status != "disabled"
    )
    changes += len(
        reconcile_removals(
            database_path,
            state_type="runtime",
            current_subjects=current_by_source.get("project-venv", set()),
            complete=project_environment_complete,
            observed_at=observed_at,
            category="software",
            removed_event_type="runtime_removed",
            state_filter=lambda _subject, state: _runtime_owned_by(
                state, "project-venv"
            ),
        )
    )

    daily_events = list_events_for_date(
        database_path,
        local_date=observed_at[:10],
    )
    history_summary = summarize_history(database_path)
    recent_setup_events = list_events_by_types(
        database_path,
        event_types=_SETUP_EVENT_TYPES,
        limit=20,
    )
    recent_provenance_events = list_events_by_types(
        database_path,
        event_types=_PROVENANCE_EVENT_TYPES,
        limit=30,
    )
    generated_paths = set(
        render_generated_views(
            Path(generated_root),
            observed_at=observed_at,
            projects=projects,
            runtimes=runtimes,
            daily_events=daily_events,
            history_summary=history_summary,
            recent_setup_events=recent_setup_events,
            project_environment_states=descriptor_states,
        )
    )

    if project_metadata is not None and project_result.complete:
        generated_paths.update(
            render_project_metadata_views(
                Path(generated_root),
                observed_at=observed_at,
                projects=projects,
                metadata=project_metadata,
                daily_events=daily_events,
                runtimes=runtimes,
                project_environment_states=descriptor_states,
            )
        )

    generated_paths.update(
        render_system_provenance(
            Path(generated_root),
            observed_at=observed_at,
            runtimes=runtimes,
            projects=projects,
            project_environment_states=descriptor_states,
            coverage=coverage,
            recent_events=recent_provenance_events,
        )
    )

    persist_periodic_scan_coverage(
        database_path,
        coverage,
        observed_at=observed_at,
    )
    publish_current_snapshot(
        database_path,
        database_path.parent / "export" / "current-v1.json",
        generated_at=observed_at,
    )

    return ScanResult(
        projects=len(projects),
        runtimes=len(runtimes),
        changes=changes,
        generated_files=len(generated_paths),
        dry_run=False,
        project_environments=len(project_environment_result.states),
        project_descriptors=len(descriptor_states),
        coverage=coverage,
    )


def _coverage(
    *,
    project_result_complete: bool,
    project_result_status: str | None,
    manager_results: list[CollectorResult],
    project_environment_result: CollectorResult,
    project_descriptor_result: CollectorResult,
) -> dict[str, dict[str, object]]:
    result: dict[str, dict[str, object]] = {
        "projects": {
            "complete": project_result_complete,
            "status": project_result_status,
        },
        "path": {"complete": True, "status": None},
    }
    for collector in manager_results:
        result[collector.collector_id] = {
            "complete": collector.complete,
            "status": collector.status,
        }
    result[project_environment_result.collector_id] = {
        "complete": project_environment_result.complete and project_result_complete,
        "status": (
            project_result_status
            if not project_result_complete
            else project_environment_result.status
        ),
    }
    descriptor_disabled = project_descriptor_result.status == "disabled"
    result[project_descriptor_result.collector_id] = {
        "complete": (
            True
            if descriptor_disabled
            else project_descriptor_result.complete and project_result_complete
        ),
        "status": (
            "disabled"
            if descriptor_disabled
            else (
                project_result_status
                if not project_result_complete
                else project_descriptor_result.status
            )
        ),
    }
    return result


def _runtime_subjects_by_source(
    runtimes: list[dict[str, object]],
) -> dict[str, set[str]]:
    result: dict[str, set[str]] = {}
    for runtime in runtimes:
        source = str(runtime.get("source") or "path")
        result.setdefault(source, set()).add(runtime_subject(runtime))
    return result


def _reconcile_path_runtime_absence(
    database_path: Path,
    *,
    current_subjects: set[str],
    observed_at: str,
) -> tuple[list[object], list[dict[str, Any]]]:
    """Distinguish PATH deactivation from disappearance of the executable itself."""
    removals: list[object] = []
    retained: list[dict[str, Any]] = []

    for subject, state in list_observed_states(database_path, state_type="runtime"):
        if not _runtime_owned_by(state, "path") or subject in current_subjects:
            continue

        existence = _runtime_executable_exists(state)
        if existence is not False:
            inactive = dict(state)
            inactive["active_on_path"] = False
            put_observed_state(
                database_path,
                state_type="runtime",
                subject=subject,
                observed_at=observed_at,
                state=inactive,
            )
            retained.append(inactive)
            continue

        removals.append(
            record_removal(
                database_path,
                state_type="runtime",
                subject=subject,
                previous_state=state,
                observed_at=observed_at,
                category="software",
                removed_event_type="runtime_removed",
            )
        )

    return removals, retained


def _runtime_executable_exists(state: dict[str, Any]) -> bool | None:
    raw_path = state.get("real_path") or state.get("executable_path")
    if not isinstance(raw_path, str) or not raw_path:
        return None
    try:
        Path(raw_path).stat()
    except FileNotFoundError:
        return False
    except OSError:
        return None
    return True


def _runtime_owned_by(state: dict[str, Any], source: str) -> bool:
    stored_source = state.get("source")
    if stored_source == source:
        return True
    if stored_source is not None:
        return False

    legacy_hint = str(state.get("provenance_hint") or "")
    legacy_sources = {
        "path": {"system-path", "path", "snap", "rustup-or-cargo"},
        "nvm": {"nvm"},
        "uv": {"uv"},
        "rustup": set(),
        "project-venv": set(),
    }
    return legacy_hint in legacy_sources.get(source, set())


def _migrate_legacy_runtime_current_state(
    database_path: Path,
    *,
    runtime: dict[str, object],
    subject: str,
    observed_at: str,
) -> None:
    """Move matching pre-provenance current state without fabricating history."""
    if get_observed_state(database_path, state_type="runtime", subject=subject) is not None:
        return
    if runtime.get("source") == "project-venv":
        return

    matches: list[str] = []
    for legacy_subject, state in list_observed_states(database_path, state_type="runtime"):
        if state.get("manager") is not None:
            continue
        if str(state.get("name") or "") != str(runtime.get("name") or ""):
            continue
        if str(state.get("real_path") or "") != str(runtime.get("real_path") or ""):
            continue
        runtime_source = str(runtime.get("source") or "path")
        if runtime_source != "path" and str(state.get("provenance_hint") or "") != str(
            runtime.get("provenance_hint") or ""
        ):
            continue
        matches.append(legacy_subject)

    if not matches:
        return
    for legacy_subject in matches:
        delete_observed_state(
            database_path,
            state_type="runtime",
            subject=legacy_subject,
        )
    put_observed_state(
        database_path,
        state_type="runtime",
        subject=subject,
        observed_at=observed_at,
        state=runtime,
    )
