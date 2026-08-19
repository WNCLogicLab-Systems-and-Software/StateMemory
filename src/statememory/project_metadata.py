"""Human-owned project organization metadata for LogicLab StateMemory."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any


DEFAULT_PROJECT_METADATA_PATH = Path(
    "~/.config/logiclab/statememory/projects.json"
).expanduser()

ALLOWED_PROJECT_STATUSES = {
    "active",
    "paused",
    "maintenance",
    "cold",
    "archived",
}


def load_project_metadata(path: Path | None = None) -> dict[str, dict[str, str]]:
    """Load explicit category/status metadata without inferring missing projects."""
    resolved = (
        Path(path).expanduser()
        if path is not None
        else DEFAULT_PROJECT_METADATA_PATH
    )
    if not resolved.exists():
        return {}

    payload = json.loads(resolved.read_text(encoding="utf-8"))
    if not isinstance(payload, dict):
        raise ValueError("project metadata root must be a JSON object")
    if payload.get("schema_version") != 1:
        raise ValueError("project metadata schema_version must be 1")

    projects = payload.get("projects")
    if not isinstance(projects, dict):
        raise ValueError("project metadata must contain a projects object")

    result: dict[str, dict[str, str]] = {}
    for raw_name, raw_metadata in projects.items():
        if not isinstance(raw_name, str) or not raw_name.strip():
            raise ValueError("project metadata names must be non-empty strings")
        if not isinstance(raw_metadata, dict):
            raise ValueError(f"metadata for {raw_name!r} must be an object")

        category = raw_metadata.get("category")
        status = raw_metadata.get("status")
        if not isinstance(category, str) or not category.strip():
            raise ValueError(f"project {raw_name!r} requires a non-empty category")
        if not isinstance(status, str) or status not in ALLOWED_PROJECT_STATUSES:
            allowed = ", ".join(sorted(ALLOWED_PROJECT_STATUSES))
            raise ValueError(
                f"project {raw_name!r} has invalid status; expected one of: {allowed}"
            )

        result[raw_name] = {
            "category": category.strip(),
            "status": status,
        }

    return result


def metadata_for_project(
    project_name: str,
    metadata: dict[str, dict[str, str]],
) -> dict[str, str]:
    """Return display metadata while keeping missing projects explicitly unclassified."""
    configured = metadata.get(project_name)
    if configured is None:
        return {
            "category": "Uncategorized",
            "status": "unclassified",
        }
    return {
        "category": configured["category"],
        "status": configured["status"],
    }
