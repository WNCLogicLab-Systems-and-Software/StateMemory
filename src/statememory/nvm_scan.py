"""Read-only nvm installation inventory without sourcing nvm.sh."""

from __future__ import annotations

import os
from pathlib import Path

from statememory.provenance import CollectorResult, ProvenanceConfig
from statememory.version_probe import probe_version


def collect_nvm(config: ProvenanceConfig) -> CollectorResult:
    """Inventory Node versions stored beneath the resolved nvm root."""
    if not config.nvm_enabled:
        return CollectorResult("nvm", True, (), "disabled")

    root = _resolve_nvm_root(config)
    if not root.exists():
        return CollectorResult("nvm", True, (), "not-installed")
    if not _readable_directory(root):
        return CollectorResult("nvm", False, (), "not-readable")

    versions_root = root / "versions" / "node"
    if not versions_root.exists():
        return CollectorResult("nvm", True, (), "no-node-versions")
    if not _readable_directory(versions_root):
        return CollectorResult("nvm", False, (), "not-readable")

    states: list[dict[str, object]] = []
    try:
        installations = sorted(
            (path for path in versions_root.iterdir() if path.is_dir()),
            key=lambda path: path.name.casefold(),
        )
    except OSError:
        return CollectorResult("nvm", False, (), "not-readable")

    for install_root in installations:
        executable = install_root / "bin" / "node"
        if not executable.is_file():
            continue
        version, probe_status = probe_version(executable)
        states.append(
            {
                "kind": "node",
                "name": "node",
                "version": version,
                "manager": "nvm",
                "scope": "user",
                "source": "nvm",
                "install_root": str(install_root),
                "executable_path": str(executable),
                "real_path": str(executable.resolve()),
                "project": None,
                "active_on_path": False,
                "provenance_hint": "nvm",
                "probe_status": probe_status,
            }
        )

    return CollectorResult("nvm", True, tuple(states))


def _resolve_nvm_root(config: ProvenanceConfig) -> Path:
    if config.nvm_root is not None:
        return config.nvm_root
    nvm_dir = os.environ.get("NVM_DIR", "").strip()
    if nvm_dir:
        return Path(nvm_dir).expanduser()
    xdg_config = os.environ.get("XDG_CONFIG_HOME", "").strip()
    if xdg_config:
        return Path(xdg_config).expanduser() / "nvm"
    return Path.home() / ".nvm"


def _readable_directory(path: Path) -> bool:
    return path.is_dir() and os.access(path, os.R_OK | os.X_OK)
