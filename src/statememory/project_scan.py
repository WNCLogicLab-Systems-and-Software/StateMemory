"""Privacy-bounded project and Git metadata observation."""

from __future__ import annotations

import os
import subprocess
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


def scan_projects(projects_root: Path) -> list[dict[str, object]]:
    """Observe one level of project directories without reading source contents."""
    root = Path(projects_root).expanduser()
    if not root.exists():
        return []

    projects: list[dict[str, object]] = []
    for path in sorted(
        (item for item in root.iterdir() if item.is_dir()),
        key=lambda p: p.name.lower(),
    ):
        projects.append(
            {
                "name": path.name,
                "path": str(path),
                "types": _detect_types(path),
                "git": _git_state(path),
            }
        )
    return projects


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
