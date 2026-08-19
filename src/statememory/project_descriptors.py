"""Privacy-bounded fingerprints for approved project environment descriptors."""

from __future__ import annotations

import hashlib
import json
import stat
import tomllib
from collections.abc import Iterable
from pathlib import Path

from statememory.provenance import CollectorResult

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
_MAX_REQUIREMENT_CHARS = 240


def collect_project_descriptors(
    projects: Iterable[dict[str, object]],
) -> CollectorResult:
    """Fingerprint approved project descriptors and report trustworthy coverage."""
    states: list[dict[str, object]] = []
    complete = True
    status: str | None = None

    for project in projects:
        try:
            state = _fingerprint_project_environment(project)
        except OSError:
            complete = False
            status = "descriptor-read-failed"
            continue
        if state is not None:
            states.append(state)

    states.sort(key=lambda state: str(state.get("project") or "").casefold())
    return CollectorResult(
        "project-descriptors",
        complete,
        tuple(states),
        status,
    )


def fingerprint_project_environment(
    project: dict[str, object],
) -> dict[str, object] | None:
    """Compatibility helper returning one project's bounded fingerprint state."""
    try:
        return _fingerprint_project_environment(project)
    except OSError:
        return None


def _fingerprint_project_environment(
    project: dict[str, object],
) -> dict[str, object] | None:
    project_path = Path(str(project["path"]))
    descriptors: list[dict[str, object]] = []

    for relative_path in _DESCRIPTOR_PATHS:
        path = project_path / relative_path
        try:
            metadata = path.stat()
        except FileNotFoundError:
            continue
        if not stat.S_ISREG(metadata.st_mode):
            continue

        descriptor = _fingerprint(path, relative_path)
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
            value = _bounded_requirement(node)
            return {"node": value} if value else {}
        if relative_path == "pyproject.toml" and size <= _MAX_PARSE_BYTES:
            payload = tomllib.loads(path.read_text(encoding="utf-8"))
            project = payload.get("project") if isinstance(payload, dict) else None
            raw = project.get("requires-python") if isinstance(project, dict) else None
            value = _bounded_requirement(raw)
            return {"python": value} if value else {}
        if relative_path == "rust-toolchain.toml" and size <= _MAX_PARSE_BYTES:
            payload = tomllib.loads(path.read_text(encoding="utf-8"))
            toolchain = payload.get("toolchain") if isinstance(payload, dict) else None
            raw = toolchain.get("channel") if isinstance(toolchain, dict) else None
            value = _bounded_requirement(raw)
            return {"rust": value} if value else {}
        selectors = {
            ".nvmrc": "node",
            ".node-version": "node",
            ".python-version": "python",
            "rust-toolchain": "rust",
        }
        key = selectors.get(relative_path)
        if key and size <= _MAX_SELECTOR_BYTES:
            first_line = path.read_text(encoding="utf-8").splitlines()[0]
            value = _bounded_requirement(first_line)
            return {key: value} if value else {}
    except (
        UnicodeDecodeError,
        json.JSONDecodeError,
        tomllib.TOMLDecodeError,
        IndexError,
    ):
        return {}
    return {}


def _bounded_requirement(value: object) -> str | None:
    if not isinstance(value, str):
        return None
    lines = value.splitlines()
    first_line = lines[0].strip() if lines else ""
    if not first_line:
        return None
    printable = "".join(character for character in first_line if character.isprintable())
    bounded = printable[:_MAX_REQUIREMENT_CHARS].strip()
    return bounded or None
