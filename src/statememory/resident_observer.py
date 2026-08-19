"""Bounded long-running StateMemory filesystem observer for Linux/Kubuntu."""

from __future__ import annotations

from datetime import datetime
from pathlib import Path
import time
from typing import Any, Callable

from statememory.config import ObserverConfig
from statememory.linux_inotify import DEFAULT_WATCH_MASK, LinuxInotify
from statememory.targeted_observation import run_targeted_observation


_DESCRIPTOR_PATHS = {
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
}


class DebouncedCollectorQueue:
    def __init__(self, delay_ms: int = 250):
        if delay_ms < 0:
            raise ValueError("delay_ms must be non-negative")
        self._delay = delay_ms / 1000
        self._deadlines: dict[str, float] = {}

    def note(self, key: str, *, now: float | None = None) -> None:
        current = time.monotonic() if now is None else now
        self._deadlines[key] = current + self._delay

    def ready(self, *, now: float | None = None) -> list[str]:
        current = time.monotonic() if now is None else now
        keys = sorted(
            key for key, deadline in self._deadlines.items() if deadline <= current
        )
        for key in keys:
            del self._deadlines[key]
        return keys


def classify_changed_path(path: Path, config: ObserverConfig) -> set[str]:
    """Map an inotify path only to explicitly approved collector keys."""
    changed = _resolved(path)
    if _within(changed, _resolved(config.generated_root)) or _within(
        changed, _resolved(config.export_root)
    ):
        return set()

    if config.provenance.nvm_enabled and _within(changed, _resolved(config.nvm_root)):
        return {"nvm"}
    if config.provenance.uv_enabled and _within(changed, _resolved(config.uv_root)):
        return {"uv"}
    if config.provenance.rustup_enabled and _within(
        changed, _resolved(config.rustup_root)
    ):
        return {"rustup"}

    projects = _resolved(config.projects_root)
    if changed == projects:
        return {"projects"}
    if not _within(changed, projects):
        return set()

    relative = changed.relative_to(projects)
    if len(relative.parts) == 1:
        return {"projects"}

    inner = Path(*relative.parts[1:]).as_posix()
    if inner == ".git" or inner.startswith(".git/"):
        return {"projects"}
    if (
        config.provenance.project_environments_enabled
        and inner in {".venv/pyvenv.cfg", "venv/pyvenv.cfg"}
    ):
        return {"project-python-environments"}
    if config.provenance.project_descriptors and inner in _DESCRIPTOR_PATHS:
        return {"project-descriptors"}
    return set()


def approved_watch_paths(config: ObserverConfig) -> list[Path]:
    """Return a bounded non-recursive watch set for current approved sources."""
    paths: list[Path] = []
    projects = config.projects_root
    if projects.is_dir():
        paths.append(projects)
        try:
            project_dirs = sorted(
                (path for path in projects.iterdir() if path.is_dir()),
                key=lambda path: path.name.casefold(),
            )
        except OSError:
            project_dirs = []
        for project in project_dirs:
            paths.append(project)
            relatives = [".git", ".git/refs/heads", ".git/refs/remotes"]
            if config.provenance.project_environments_enabled:
                relatives.extend(config.provenance.project_environment_names)
            for relative in relatives:
                candidate = project / relative
                if candidate.is_dir():
                    paths.append(candidate)

    manager_paths: list[Path] = []
    if config.provenance.nvm_enabled:
        manager_paths.extend(
            (config.nvm_root, config.nvm_root / "versions" / "node")
        )
    if config.provenance.uv_enabled:
        manager_paths.append(config.uv_root)
    if config.provenance.rustup_enabled:
        manager_paths.extend(
            (config.rustup_root, config.rustup_root / "toolchains")
        )
    paths.extend(path for path in manager_paths if path.is_dir())

    unique = {str(_resolved(path)): path for path in paths}
    return [unique[key] for key in sorted(unique)]


class ResidentObserver:
    def __init__(
        self,
        config: ObserverConfig,
        *,
        inotify_factory: Callable[[], LinuxInotify] = LinuxInotify,
        delay_ms: int = 250,
        event_publisher: Callable[[dict[str, Any]], None] | None = None,
    ):
        self.config = config
        self._factory = inotify_factory
        self._queue = DebouncedCollectorQueue(delay_ms)
        self._watcher: LinuxInotify | None = None
        self._event_publisher = event_publisher

    def run(self, stop_event) -> None:
        try:
            self._rebuild_watches()
            while not stop_event.is_set():
                events = self._watcher.read(100) if self._watcher is not None else []
                now = time.monotonic()
                for event in events:
                    for key in classify_changed_path(event.path, self.config):
                        self._queue.note(key, now=now)
                for key in self._queue.ready(now=now):
                    observed_at = datetime.now().astimezone().isoformat(
                        timespec="seconds"
                    )
                    self._process_collector(key, observed_at)
                    if key == "projects":
                        self._rebuild_watches()
        finally:
            if self._watcher is not None:
                self._watcher.close()
                self._watcher = None

    def _process_collector(self, key: str, observed_at: str) -> list[int]:
        event_ids = run_targeted_observation(
            self.config.database_path,
            key,
            self.config,
            observed_at,
        )
        if self._event_publisher is not None and event_ids:
            from statememory.live_server import publish_event_ids

            publish_event_ids(
                self.config.database_path,
                event_ids,
                self._event_publisher,
            )
        return event_ids

    def _rebuild_watches(self) -> None:
        if self._watcher is not None:
            self._watcher.close()
        self._watcher = self._factory()
        for path in approved_watch_paths(self.config):
            try:
                self._watcher.add_watch(path, DEFAULT_WATCH_MASK)
            except OSError:
                continue


def _resolved(path: Path) -> Path:
    return Path(path).expanduser().resolve(strict=False)


def _within(path: Path, root: Path) -> bool:
    try:
        path.relative_to(root)
        return True
    except ValueError:
        return False
