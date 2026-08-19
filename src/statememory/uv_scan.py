"""Read-only inventory of uv-managed Python installations."""

from __future__ import annotations

import os
from pathlib import Path

from statememory.provenance import CollectorResult, ProvenanceConfig
from statememory.version_probe import probe_version


def collect_uv_pythons(config: ProvenanceConfig) -> CollectorResult:
    """Inventory Python installations under uv's managed Python directory."""
    if not config.uv_enabled:
        return CollectorResult("uv", True, (), "disabled")

    root = _resolve_uv_root(config)
    if not root.exists():
        return CollectorResult("uv", True, (), "not-installed")
    if not _readable_directory(root):
        return CollectorResult("uv", False, (), "not-readable")

    try:
        installations = sorted(
            (path for path in root.iterdir() if path.is_dir()),
            key=lambda path: path.name.casefold(),
        )
    except OSError:
        return CollectorResult("uv", False, (), "not-readable")

    states: list[dict[str, object]] = []
    for install_root in installations:
        executable = _python_executable(install_root)
        if executable is None:
            continue
        version, probe_status = probe_version(executable)
        states.append(
            {
                "kind": "python",
                "name": "python3",
                "version": version,
                "manager": "uv",
                "scope": "user",
                "source": "uv",
                "install_root": str(install_root),
                "executable_path": str(executable),
                "real_path": str(executable.resolve()),
                "project": None,
                "active_on_path": False,
                "provenance_hint": "uv",
                "probe_status": probe_status,
            }
        )

    return CollectorResult("uv", True, tuple(states))


def _resolve_uv_root(config: ProvenanceConfig) -> Path:
    if config.uv_root is not None:
        return config.uv_root
    explicit = os.environ.get("UV_PYTHON_INSTALL_DIR", "").strip()
    if explicit:
        return Path(explicit).expanduser()
    xdg_data = os.environ.get("XDG_DATA_HOME", "").strip()
    if xdg_data:
        return Path(xdg_data).expanduser() / "uv" / "python"
    return Path.home() / ".local" / "share" / "uv" / "python"


def _python_executable(install_root: Path) -> Path | None:
    bin_dir = install_root / "bin"
    candidates = [bin_dir / "python3", bin_dir / "python"]
    try:
        candidates.extend(sorted(bin_dir.glob("python3.*")))
    except OSError:
        return None
    for candidate in candidates:
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return candidate
    return None


def _readable_directory(path: Path) -> bool:
    return path.is_dir() and os.access(path, os.R_OK | os.X_OK)
