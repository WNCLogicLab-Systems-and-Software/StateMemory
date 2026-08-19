"""Read-only inventory of rustup-managed toolchains."""

from __future__ import annotations

import os
from pathlib import Path

from statememory.provenance import CollectorResult, ProvenanceConfig
from statememory.version_probe import probe_version


def collect_rustup_toolchains(config: ProvenanceConfig) -> CollectorResult:
    """Inventory installed rustup toolchains independently of Cargo PATH proxies."""
    if not config.rustup_enabled:
        return CollectorResult("rustup", True, (), "disabled")

    root = _resolve_rustup_root(config)
    if not root.exists():
        return CollectorResult("rustup", True, (), "not-installed")
    if not _readable_directory(root):
        return CollectorResult("rustup", False, (), "not-readable")

    toolchains_root = root / "toolchains"
    if not toolchains_root.exists():
        return CollectorResult("rustup", True, (), "no-toolchains")
    if not _readable_directory(toolchains_root):
        return CollectorResult("rustup", False, (), "not-readable")

    try:
        toolchains = sorted(
            (path for path in toolchains_root.iterdir() if path.is_dir()),
            key=lambda path: path.name.casefold(),
        )
    except OSError:
        return CollectorResult("rustup", False, (), "not-readable")

    states: list[dict[str, object]] = []
    for install_root in toolchains:
        rustc = install_root / "bin" / "rustc"
        if not rustc.is_file():
            continue
        cargo = install_root / "bin" / "cargo"
        rustc_version, rustc_status = probe_version(rustc)
        cargo_version, cargo_status = probe_version(cargo)
        states.append(
            {
                "kind": "rust",
                "name": "rust-toolchain",
                "version": rustc_version,
                "cargo_version": cargo_version,
                "toolchain": install_root.name,
                "manager": "rustup",
                "scope": "user",
                "source": "rustup",
                "install_root": str(install_root),
                "executable_path": str(rustc),
                "real_path": str(rustc.resolve()),
                "project": None,
                "active_on_path": False,
                "provenance_hint": "rustup-toolchain",
                "probe_status": rustc_status,
                "cargo_probe_status": cargo_status,
            }
        )

    return CollectorResult("rustup", True, tuple(states))


def _resolve_rustup_root(config: ProvenanceConfig) -> Path:
    if config.rustup_root is not None:
        return config.rustup_root
    explicit = os.environ.get("RUSTUP_HOME", "").strip()
    if explicit:
        return Path(explicit).expanduser()
    return Path.home() / ".rustup"


def _readable_directory(path: Path) -> bool:
    return path.is_dir() and os.access(path, os.R_OK | os.X_OK)
