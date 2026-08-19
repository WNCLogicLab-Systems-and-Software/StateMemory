"""Configuration loading and stable StateMemory path defaults."""

from __future__ import annotations

from dataclasses import dataclass
import json
import os
from pathlib import Path
from typing import Any, Mapping

from statememory.provenance import ProvenanceConfig, provenance_config_from_mapping


DEFAULT_CONFIG_PATH = Path("~/.config/logiclab/statememory/config.json").expanduser()
DEFAULT_DATABASE_PATH = Path(
    "~/.local/state/logiclab/statememory/statememory.db"
).expanduser()
DEFAULT_PROJECTS_ROOT = Path("~/Projects").expanduser()
DEFAULT_GENERATED_ROOT = Path("~/Knowledge/LogicLab/Generated").expanduser()


@dataclass(frozen=True)
class ObserverConfig:
    database_path: Path
    projects_root: Path
    generated_root: Path
    provenance: ProvenanceConfig

    @property
    def export_root(self) -> Path:
        return self.database_path.parent / "export"

    @property
    def nvm_root(self) -> Path:
        return resolved_nvm_root(self.provenance)

    @property
    def uv_root(self) -> Path:
        return resolved_uv_root(self.provenance)

    @property
    def rustup_root(self) -> Path:
        return resolved_rustup_root(self.provenance)


def load_config(path: Path | None = None) -> dict[str, Any]:
    """Load StateMemory JSON configuration when present."""
    resolved = Path(path).expanduser() if path is not None else DEFAULT_CONFIG_PATH
    if not resolved.exists():
        return {}
    return json.loads(resolved.read_text(encoding="utf-8"))


def load_provenance_config(path: Path | None = None) -> ProvenanceConfig:
    """Load the optional read-only provenance configuration with safe defaults."""
    return provenance_config_from_mapping(load_config(path))


def observer_config_from_mapping(
    config: Mapping[str, object],
    *,
    database_path: Path | None = None,
    projects_root: Path | None = None,
    generated_root: Path | None = None,
) -> ObserverConfig:
    """Resolve bounded resident-observer paths using the same collector rules."""
    provenance = provenance_config_from_mapping(config)
    return ObserverConfig(
        database_path=Path(database_path or DEFAULT_DATABASE_PATH).expanduser(),
        projects_root=Path(
            projects_root
            or _configured_path(config.get("projects_root"), DEFAULT_PROJECTS_ROOT)
        ).expanduser(),
        generated_root=Path(
            generated_root
            or _configured_path(config.get("generated_root"), DEFAULT_GENERATED_ROOT)
        ).expanduser(),
        provenance=provenance,
    )


def resolved_nvm_root(config: ProvenanceConfig) -> Path:
    if config.nvm_root is not None:
        return config.nvm_root
    explicit = os.environ.get("NVM_DIR", "").strip()
    if explicit:
        return Path(explicit).expanduser()
    xdg = os.environ.get("XDG_CONFIG_HOME", "").strip()
    if xdg:
        return Path(xdg).expanduser() / "nvm"
    return Path.home() / ".nvm"


def resolved_uv_root(config: ProvenanceConfig) -> Path:
    if config.uv_root is not None:
        return config.uv_root
    explicit = os.environ.get("UV_PYTHON_INSTALL_DIR", "").strip()
    if explicit:
        return Path(explicit).expanduser()
    xdg = os.environ.get("XDG_DATA_HOME", "").strip()
    if xdg:
        return Path(xdg).expanduser() / "uv" / "python"
    return Path.home() / ".local" / "share" / "uv" / "python"


def resolved_rustup_root(config: ProvenanceConfig) -> Path:
    if config.rustup_root is not None:
        return config.rustup_root
    explicit = os.environ.get("RUSTUP_HOME", "").strip()
    if explicit:
        return Path(explicit).expanduser()
    return Path.home() / ".rustup"


def _configured_path(value: object, fallback: Path) -> Path:
    if isinstance(value, str) and value.strip():
        return Path(value.strip()).expanduser()
    return fallback
