"""Shared provenance collector contracts and configuration."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from typing import Mapping


@dataclass(frozen=True)
class CollectorResult:
    """One bounded collector's states plus coverage status."""

    collector_id: str
    complete: bool
    states: tuple[dict[str, object], ...]
    status: str | None = None


@dataclass(frozen=True)
class ProvenanceConfig:
    """Read-only System Provenance configuration with safe defaults."""

    nvm_enabled: bool = True
    nvm_root: Path | None = None
    uv_enabled: bool = True
    uv_root: Path | None = None
    rustup_enabled: bool = True
    rustup_root: Path | None = None
    project_environments_enabled: bool = True
    project_environment_names: tuple[str, ...] = (".venv", "venv")
    project_descriptors: bool = True


def provenance_config_from_mapping(config: Mapping[str, object]) -> ProvenanceConfig:
    """Parse the optional provenance block without authorizing machine mutation."""
    provenance = _mapping(config.get("provenance"), "provenance")
    managers = _mapping(provenance.get("runtime_managers"), "provenance.runtime_managers")

    nvm = _manager_config(managers, "nvm")
    uv = _manager_config(managers, "uv")
    rustup = _manager_config(managers, "rustup")

    environments = _mapping(
        provenance.get("project_environments"),
        "provenance.project_environments",
    )
    names_value = environments.get("names", [".venv", "venv"])
    names = _environment_names(names_value)

    return ProvenanceConfig(
        nvm_enabled=_boolean(nvm.get("enabled", True), "nvm.enabled"),
        nvm_root=_optional_root(nvm.get("root"), "nvm.root"),
        uv_enabled=_boolean(uv.get("enabled", True), "uv.enabled"),
        uv_root=_optional_root(uv.get("root"), "uv.root"),
        rustup_enabled=_boolean(rustup.get("enabled", True), "rustup.enabled"),
        rustup_root=_optional_root(rustup.get("root"), "rustup.root"),
        project_environments_enabled=_boolean(
            environments.get("enabled", True),
            "project_environments.enabled",
        ),
        project_environment_names=names,
        project_descriptors=_boolean(
            provenance.get("project_descriptors", True),
            "project_descriptors",
        ),
    )


def _manager_config(managers: Mapping[str, object], name: str) -> Mapping[str, object]:
    return _mapping(managers.get(name), f"provenance.runtime_managers.{name}")


def _mapping(value: object, field: str) -> Mapping[str, object]:
    if value is None:
        return {}
    if not isinstance(value, Mapping):
        raise ValueError(f"{field} must be an object")
    return value


def _boolean(value: object, field: str) -> bool:
    if not isinstance(value, bool):
        raise ValueError(f"{field} must be true or false")
    return value


def _optional_root(value: object, field: str) -> Path | None:
    if value is None:
        return None
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"{field} must be a non-empty path string")
    return Path(value.strip()).expanduser()


def _environment_names(value: object) -> tuple[str, ...]:
    if not isinstance(value, list) or not value:
        raise ValueError("project_environments.names must be a non-empty list")

    names: list[str] = []
    for raw_name in value:
        if not isinstance(raw_name, str) or not raw_name.strip():
            raise ValueError("project environment names must be non-empty strings")
        name = raw_name.strip()
        if name in {".", ".."} or "/" in name or "\\" in name:
            raise ValueError("project environment names must be direct child names")
        if name not in names:
            names.append(name)
    return tuple(names)
