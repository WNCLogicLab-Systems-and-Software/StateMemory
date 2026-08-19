"""Privacy-bounded fingerprints for approved project environment descriptors."""

from __future__ import annotations

import hashlib
import json
import tomllib
from pathlib import Path
from typing import Any

_DESCRIPTOR_PATHS = (
    "package.json",
    "package-lock.json",
    ".nvmrc",
    ".node-version",
    "pyproject.toml",
    "uv.lock",
    "requirements.txt",
    ".python-version",
    ".venv/pyvenv.cfg",
    "venv/pyvenv.cfg",
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "rust-toolchain",
    "project.godot",
)
_MAX_PARSE_BYTES = 1_000_000
_MAX_SELECTOR_BYTES = 4096


def fingerprint_project_environment(
    project: dict[str, object],
) -> dict[str, object] | None:
    """Fingerprint approved descriptors without persisting their contents."""
    project_path = Path(str(project["path"]))
    descriptors: list[dict[str, object]] = []

    for relative_path in _DESCRIPTOR_PATHS:
        path = project_path / relative_path
        if not path.is_file():
            continue
        try:
            descriptor = _fingerprint(path, relative_path)
        except OSError:
            continue
        requirements = _requirements(path, relative_path, int(descriptor["size"]))
        if requirements:
            descriptor["requirements"] = requirements
        descriptors.append(descriptor)

    if not descriptors:
        return None
    return {
        "project": str(project["name"]),
        "project_path": str(project_path),
        "descriptors": descriptors,
    }


def _fingerprint(path: Path, relative_path: str) -> dict[str, object]:
    digest = hashlib.sha256()
    size = 0
    with path.open("rb") as handle:
        while True:
            chunk = handle.read(65536)
            if not chunk:
                break
            size += len(chunk)
            digest.update(chunk)
    return {"path": relative_path, "size": size, "sha256": digest.hexdigest()}


def _requirements(path: Path, relative_path: str, size: int) -> dict[str, str]:
    try:
        if relative_path == "package.json" and size <= _MAX_PARSE_BYTES:
            payload = json.loads(path.read_text(encoding="utf-8"))
            engines = payload.get("engines") if isinstance(payload, dict) else None
            node = engines.get("node") if isinstance(engines, dict) else None
            return {"node": node.strip()} if isinstance(node, str) and node.strip() else {}
        if relative_path == "pyproject.toml" and size <= _MAX_PARSE_BYTES:
            payload = tomllib.loads(path.read_text(encoding="utf-8"))
            project = payload.get("project") if isinstance(payload, dict) else None
            value = project.get("requires-python") if isinstance(project, dict) else None
            return {"python": value.strip()} if isinstance(value, str) and value.strip() else {}
        if relative_path == "rust-toolchain.toml" and size <= _MAX_PARSE_BYTES:
            payload = tomllib.loads(path.read_text(encoding="utf-8"))
            toolchain = payload.get("toolchain") if isinstance(payload, dict) else None
            value = toolchain.get("channel") if isinstance(toolchain, dict) else None
            return {"rust": value.strip()} if isinstance(value, str) and value.strip() else {}
        selectors = {
            ".nvmrc": "node",
            ".node-version": "node",
            ".python-version": "python",
            "rust-toolchain": "rust",
        }
        key = selectors.get(relative_path)
        if key and size <= _MAX_SELECTOR_BYTES:
            value = path.read_text(encoding="utf-8").splitlines()[0].strip()
            return {key: value} if value else {}
    except (OSError, UnicodeDecodeError, json.JSONDecodeError, tomllib.TOMLDecodeError, IndexError):
        return {}
    return {}
