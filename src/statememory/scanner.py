"""One bounded StateMemory workstation observation pass."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

from statememory.database import initialize_database
from statememory.observer import record_observation
from statememory.project_scan import scan_projects
from statememory.renderers import render_generated_views
from statememory.runtime_scan import DEFAULT_RUNTIME_SPECS, RuntimeSpec, scan_runtimes


@dataclass(frozen=True)
class ScanResult:
    projects: int
    runtimes: int
    changes: int
    generated_files: int
    dry_run: bool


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
) -> ScanResult:
    """Collect projects/runtimes, persist only changes, and render generated views."""
    normalized_specs = tuple(
        spec if isinstance(spec, RuntimeSpec) else RuntimeSpec(*spec)
        for spec in runtime_specs
    )
    projects = scan_projects(Path(projects_root))
    runtimes = scan_runtimes(
        specs=normalized_specs,
        search_path=runtime_search_path,
    )

    if dry_run:
        return ScanResult(
            projects=len(projects),
            runtimes=len(runtimes),
            changes=0,
            generated_files=0,
            dry_run=True,
        )

    initialize_database(Path(database_path))
    changes = 0
    for project in projects:
        result = record_observation(
            Path(database_path),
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
        subject = f"{runtime['name']} @ {runtime['executable_path']}"
        result = record_observation(
            Path(database_path),
            state_type="runtime",
            subject=subject,
            state=runtime,
            observed_at=observed_at,
            category="software",
            first_event_type="runtime_discovered",
            changed_event_type="runtime_state_changed",
        )
        changes += int(result.changed)

    generated = render_generated_views(
        Path(generated_root),
        observed_at=observed_at,
        projects=projects,
        runtimes=runtimes,
    )
    return ScanResult(
        projects=len(projects),
        runtimes=len(runtimes),
        changes=changes,
        generated_files=len(generated),
        dry_run=False,
    )
