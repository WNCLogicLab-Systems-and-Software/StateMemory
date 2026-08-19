"""Read-only inventory of conventional project-local Python environments."""

from __future__ import annotations

import os
from collections.abc import Iterable
from pathlib import Path

from statememory.provenance import CollectorResult
from statememory.version_probe import probe_version


def collect_project_python_environments(
    projects: Iterable[dict[str, object]],
    names: tuple[str, ...] = (".venv", "venv"),
) -> CollectorResult:
    """Inventory bounded project-local Python environments without package scans."""
    states: list[dict[str, object]] = []
    complete = True
    status: str | None = None

    for project in projects:
        project_name = str(project["name"])
        project_path = Path(str(project["path"]))
        if not project_path.is_dir() or not os.access(project_path, os.R_OK | os.X_OK):
            complete = False
            status = "project-not-readable"
            continue

        for name in names:
            environment = project_path / name
            if not environment.exists():
                continue
            if not environment.is_dir() or not os.access(environment, os.R_OK | os.X_OK):
                complete = False
                status = "environment-not-readable"
                continue

            executable = _python_executable(environment)
            has_config = (environment / "pyvenv.cfg").is_file()
            if executable is None and not has_config:
                continue

            if executable is None:
                version = None
                probe_status = "probe-missing"
                executable_path: str | None = None
                real_path: str | None = None
            else:
                version, probe_status = probe_version(executable)
                executable_path = str(executable)
                real_path = str(executable.resolve())

            states.append(
                {
                    "kind": "python",
                    "name": "python3",
                    "version": version,
                    "manager": "venv",
                    "scope": "project",
                    "source": "project-venv",
                    "install_root": str(environment),
                    "executable_path": executable_path,
                    "real_path": real_path,
                    "project": project_name,
                    "active_on_path": False,
                    "provenance_hint": "project-venv",
                    "probe_status": probe_status,
                }
            )

    states.sort(key=lambda state: (str(state["project"]), str(state["install_root"])))
    return CollectorResult(
        "project-python-environments",
        complete,
        tuple(states),
        status,
    )


def _python_executable(environment: Path) -> Path | None:
    bin_dir = environment / "bin"
    for candidate in (bin_dir / "python", bin_dir / "python3"):
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate
    try:
        candidates = sorted(bin_dir.glob("python3.*"))
    except OSError:
        return None
    for candidate in candidates:
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate
    return None
