"""Privacy-bounded project and Git metadata observation."""

from __future__ import annotations

import os
import subprocess
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import urlsplit, urlunsplit


_MANIFESTS = (
    ("Cargo.toml", "rust"),
    ("package.json", "node"),
    ("project.godot", "godot"),
    ("pyproject.toml", "python"),
    ("requirements.txt", "python"),
    ("setup.py", "python"),
)


@dataclass(frozen=True)
class ProjectScanResult:
    """Project observations plus whether absence is authoritative."""

    complete: bool
    projects: tuple[dict[str, object], ...]
    status: str | None = None


def collect_projects(projects_root: Path) -> ProjectScanResult:
    """Observe one project-directory level and report root coverage."""
    root = Path(projects_root).expanduser()
    if not root.exists() or not root.is_dir():
        return ProjectScanResult(False, (), "root-unavailable")
    if not os.access(root, os.R_OK | os.X_OK):
        return ProjectScanResult(False, (), "root-unavailable")

    try:
        paths = sorted(
            (item for item in root.iterdir() if item.is_dir()),
            key=lambda path: path.name.casefold(),
        )
    except OSError:
        return ProjectScanResult(False, (), "root-unavailable")

    projects = tuple(
        {
            "name": path.name,
            "path": str(path),
            "types": _detect_types(path),
            "git": _git_state(path),
        }
        for path in paths
    )
    return ProjectScanResult(True, projects)


def scan_projects(projects_root: Path) -> list[dict[str, object]]:
    """Compatibility wrapper returning only currently visible projects."""
    return list(collect_projects(projects_root).projects)


def _detect_types(path: Path) -> list[str]:
    types = {
        project_type
        for filename, project_type in _MANIFESTS
        if (path / filename).exists()
    }
    return sorted(types)


def _git_state(path: Path) -> dict[str, object]:
    inside = _git(path, "rev-parse", "--is-inside-work-tree")
    if inside != "true":
        return {
            "is_repo": False,
            "branch": None,
            "head": None,
            "last_commit_at": None,
            "remote": None,
            "dirty": False,
        }

    branch = _git(path, "symbolic-ref", "--short", "-q", "HEAD") or None
    head = _git(path, "rev-parse", "HEAD") or None
    last_commit_at = _git(path, "log", "-1", "--format=%cI") or None
    remote = _sanitize_remote(_git(path, "remote", "get-url", "origin"))
    dirty = bool(_git(path, "status", "--porcelain", "--untracked-files=normal"))
    return {
        "is_repo": True,
        "branch": branch,
        "head": head,
        "last_commit_at": last_commit_at,
        "remote": remote,
        "dirty": dirty,
    }


def _git(path: Path, *arguments: str) -> str:
    environment = os.environ.copy()
    environment["GIT_TERMINAL_PROMPT"] = "0"
    completed = subprocess.run(
        ["git", "-C", str(path), *arguments],
        capture_output=True,
        text=True,
        timeout=4,
        check=False,
        env=environment,
    )
    if completed.returncode != 0:
        return ""
    return completed.stdout.strip()


def _sanitize_remote(remote: str) -> str | None:
    remote = remote.strip()
    if not remote:
        return None
    if "://" in remote:
        parsed = urlsplit(remote)
        hostname = parsed.hostname or ""
        if parsed.port is not None:
            hostname = f"{hostname}:{parsed.port}"
        return urlunsplit(
            (parsed.scheme, hostname, parsed.path, parsed.query, parsed.fragment)
        )
    return remote
