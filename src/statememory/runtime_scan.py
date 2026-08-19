"""Bounded development-runtime inventory from executable paths."""

from __future__ import annotations

import os
import subprocess
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class RuntimeSpec:
    name: str
    executables: tuple[str, ...]
    version_args: tuple[str, ...] = ("--version",)


DEFAULT_RUNTIME_SPECS = (
    RuntimeSpec("git", ("git",)),
    RuntimeSpec("python3", ("python3",)),
    RuntimeSpec("node", ("node",)),
    RuntimeSpec("npm", ("npm",)),
    RuntimeSpec("rustc", ("rustc",)),
    RuntimeSpec("cargo", ("cargo",)),
    RuntimeSpec("rustup", ("rustup",)),
    RuntimeSpec("uv", ("uv",)),
    RuntimeSpec("github-cli", ("gh",)),
    RuntimeSpec("ollama", ("ollama",)),
    RuntimeSpec("godot", ("godot4", "godot")),
)


def scan_runtimes(
    *,
    specs: tuple[RuntimeSpec, ...] = DEFAULT_RUNTIME_SPECS,
    search_path: str | None = None,
) -> list[dict[str, object]]:
    """Observe safe version metadata for executable instances visible on PATH."""
    path_value = search_path if search_path is not None else os.environ.get("PATH", "")
    states: list[dict[str, object]] = []
    seen: set[tuple[str, str]] = set()

    for spec in specs:
        for executable in spec.executables:
            for path in _find_executables(executable, path_value):
                real_path = str(path.resolve())
                key = (spec.name, real_path)
                if key in seen:
                    continue
                seen.add(key)
                states.append(_runtime_state(spec, path, real_path=real_path))

    return sorted(
        states,
        key=lambda item: (str(item["name"]), str(item["executable_path"])),
    )


def _find_executables(name: str, search_path: str) -> list[Path]:
    found: list[Path] = []
    for raw_directory in search_path.split(os.pathsep):
        if not raw_directory:
            continue
        candidate = Path(raw_directory).expanduser() / name
        if candidate.is_file() and os.access(candidate, os.X_OK):
            found.append(candidate.absolute())
    return found


def _runtime_state(
    spec: RuntimeSpec,
    path: Path,
    *,
    real_path: str | None = None,
) -> dict[str, object]:
    completed = subprocess.run(
        [str(path), *spec.version_args],
        capture_output=True,
        text=True,
        timeout=4,
        check=False,
    )
    output = completed.stdout.strip() or completed.stderr.strip()
    version = output.splitlines()[0].strip() if output else None
    resolved = real_path or str(path.resolve())
    provenance_hint = _provenance_for_path(path)
    manager = _manager_for_path(path, provenance_hint)
    return {
        "kind": _kind_for_name(spec.name),
        "name": spec.name,
        "executable_path": str(path),
        "real_path": resolved,
        "version": version,
        "manager": manager,
        "scope": _scope_for_path(path),
        "source": "path",
        "install_root": _install_root(path, resolved, manager),
        "project": None,
        "active_on_path": True,
        "provenance_hint": provenance_hint,
    }


def _kind_for_name(name: str) -> str:
    return {
        "python3": "python",
        "rustc": "rust",
        "cargo": "rust",
    }.get(name, name)


def _scope_for_path(path: Path) -> str:
    text = str(path)
    home = str(Path.home())
    if text.startswith("/usr/") or text.startswith("/bin/") or text.startswith("/sbin/"):
        return "system"
    if text.startswith(home + "/"):
        return "user"
    return "custom"


def _provenance_for_path(path: Path) -> str:
    text = str(path)
    if "/.cargo/bin/" in text:
        return "rustup-or-cargo"
    if "/.nvm/" in text:
        return "nvm"
    if "/.local/share/uv/" in text:
        return "uv"
    if text.startswith("/snap/bin/"):
        return "snap"
    if text.startswith("/usr/") or text.startswith("/bin/") or text.startswith("/sbin/"):
        return "system-path"
    return "path"


def _manager_for_path(path: Path, provenance_hint: str) -> str:
    if provenance_hint == "system-path":
        return "system"
    if provenance_hint == "nvm":
        return "nvm"
    if provenance_hint == "uv":
        return "uv"
    if provenance_hint == "rustup-or-cargo":
        return "rustup"
    if provenance_hint == "snap":
        return "snap"
    return "path"


def _install_root(path: Path, real_path: str, manager: str) -> str:
    if manager == "system":
        resolved = Path(real_path)
        if str(resolved).startswith("/usr/"):
            return "/usr"
        return resolved.anchor or "/"
    if manager in {"nvm", "uv"}:
        return str(path.parent.parent)
    if manager == "rustup" and "/.cargo/bin/" in str(path):
        return str(path.parent.parent)
    return str(path.parent)
