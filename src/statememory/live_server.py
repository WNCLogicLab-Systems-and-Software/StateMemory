"""Bounded StateMemory → BEAR live-event Unix socket server."""

from __future__ import annotations

from collections import deque
from dataclasses import dataclass, field
import os
from pathlib import Path
import socket
import threading
import time
from typing import Any, Callable

from statememory.database import EventRecord, get_event_by_id
from statememory.ipc import (
    ensure_secure_socket_parent,
    peer_credentials,
    remove_stale_socket,
)
from statememory.protocol import canonical_json_bytes, validate_live_event


@dataclass
class _ClientState:
    sock: socket.socket
    queue: deque[bytes] = field(default_factory=deque)
    queued_bytes: int = 0


class LiveEventServer:
    def __init__(
        self,
        *,
        socket_path: Path,
        max_client_queue_bytes: int = 256 * 1024,
    ):
        if max_client_queue_bytes <= 0:
            raise ValueError("max_client_queue_bytes must be positive")
        self.socket_path = Path(socket_path)
        self.max_client_queue_bytes = max_client_queue_bytes
        self._listener: socket.socket | None = None
        self._clients: dict[int, _ClientState] = {}
        self._lock = threading.Lock()
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None

    @property
    def client_count(self) -> int:
        with self._lock:
            return len(self._clients)

    def start(self) -> None:
        if self._thread is not None and self._thread.is_alive():
            return
        ensure_secure_socket_parent(self.socket_path)
        remove_stale_socket(self.socket_path)
        listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        try:
            listener.bind(str(self.socket_path))
            os.chmod(self.socket_path, 0o600)
            listener.listen(8)
            listener.settimeout(0.05)
        except Exception:
            listener.close()
            raise
        self._listener = listener
        self._stop.clear()
        self._thread = threading.Thread(
            target=self._run,
            name="statememory-live-server",
            daemon=True,
        )
        self._thread.start()

    def publish(self, event: dict[str, Any]) -> None:
        validated = validate_live_event(event)
        payload = canonical_json_bytes(validated) + b"\n"
        drop: list[int] = []
        with self._lock:
            for fileno, client in self._clients.items():
                if client.queued_bytes + len(payload) > self.max_client_queue_bytes:
                    drop.append(fileno)
                    continue
                client.queue.append(payload)
                client.queued_bytes += len(payload)
            for fileno in drop:
                self._drop_client_locked(fileno)

    def close(self) -> None:
        self._stop.set()
        listener = self._listener
        self._listener = None
        if listener is not None:
            try:
                listener.close()
            except OSError:
                pass
        thread = self._thread
        self._thread = None
        if thread is not None and thread is not threading.current_thread():
            thread.join(timeout=1.0)
        with self._lock:
            for fileno in list(self._clients):
                self._drop_client_locked(fileno)
        try:
            if self.socket_path.exists() and self.socket_path.is_socket():
                self.socket_path.unlink()
        except OSError:
            pass

    def _run(self) -> None:
        while not self._stop.is_set():
            self._accept_one()
            self._drain_clients()
            time.sleep(0.005)

    def _accept_one(self) -> None:
        listener = self._listener
        if listener is None:
            return
        try:
            client, _ = listener.accept()
        except (socket.timeout, BlockingIOError):
            return
        except OSError:
            return
        try:
            credentials = peer_credentials(client)
            if credentials.uid != os.geteuid():
                client.close()
                return
            client.setblocking(False)
            fileno = client.fileno()
            with self._lock:
                self._clients[fileno] = _ClientState(client)
        except Exception:
            client.close()

    def _drain_clients(self) -> None:
        with self._lock:
            for fileno in list(self._clients):
                client = self._clients.get(fileno)
                if client is None or not client.queue:
                    continue
                payload = client.queue[0]
                try:
                    sent = client.sock.send(payload)
                except BlockingIOError:
                    continue
                except OSError:
                    self._drop_client_locked(fileno)
                    continue
                if sent <= 0:
                    self._drop_client_locked(fileno)
                    continue
                client.queued_bytes -= sent
                if sent == len(payload):
                    client.queue.popleft()
                else:
                    client.queue[0] = payload[sent:]

    def _drop_client_locked(self, fileno: int) -> None:
        client = self._clients.pop(fileno, None)
        if client is not None:
            try:
                client.sock.close()
            except OSError:
                pass


def publish_event_ids(
    database_path: Path,
    event_ids: list[int],
    publish: Callable[[dict[str, Any]], None],
) -> None:
    """Publish already-durable event IDs after their snapshot refresh completed."""
    for event_id in event_ids:
        publish(state_event_to_wire(get_event_by_id(database_path, event_id)))


def state_event_to_wire(event: EventRecord) -> dict[str, Any]:
    """Project one durable internal event into a bounded schema-v1 live event."""
    category, event_type, before, after = _wire_change(event)
    wire = {
        "protocol": "logiclab-statememory-event",
        "schema_version": 1,
        "event_id": f"sm-{event.id}",
        "revision": event.id,
        "origin": "statememory",
        "occurred_at": event.occurred_at,
        "observed_at": event.recorded_at,
        "category": category,
        "event_type": event_type,
        "subject": event.subject,
        "confidence": event.confidence,
        "before": before,
        "after": after,
    }
    return validate_live_event(wire)


def _wire_change(event: EventRecord) -> tuple[str, str, dict[str, Any] | None, dict[str, Any] | None]:
    if event.event_type.startswith("project_environment_"):
        suffix = {
            "project_environment_discovered": "discovered",
            "project_environment_changed": "changed",
            "project_environment_removed": "removed",
        }.get(event.event_type)
        if suffix is None:
            raise ValueError(f"unsupported live event type: {event.event_type}")
        return "environment", f"environment.{suffix}", None, None

    if event.event_type.startswith("runtime_"):
        suffix = {
            "runtime_discovered": "discovered",
            "runtime_state_changed": "changed",
            "runtime_removed": "removed",
        }.get(event.event_type)
        if suffix is None:
            raise ValueError(f"unsupported live event type: {event.event_type}")
        return (
            "runtime",
            f"runtime.{suffix}",
            _runtime_state(event.before_state),
            _runtime_state(event.after_state),
        )

    if event.event_type.startswith("project_"):
        before_git = _git_state(event.before_state)
        after_git = _git_state(event.after_state)
        if event.event_type == "project_state_changed" and before_git != after_git:
            if _field_changed(before_git, after_git, "branch"):
                kind = "branch.changed"
            elif _field_changed(before_git, after_git, "head"):
                kind = "head.changed"
            elif _field_changed(before_git, after_git, "dirty"):
                kind = "worktree.changed"
            else:
                kind = "repository.changed"
            return "git", kind, before_git, after_git

        suffix = {
            "project_discovered": "discovered",
            "project_state_changed": "changed",
            "project_removed": "removed",
        }.get(event.event_type)
        if suffix is None:
            raise ValueError(f"unsupported live event type: {event.event_type}")
        return (
            "project",
            f"project.{suffix}",
            _project_state(event.before_state),
            _project_state(event.after_state),
        )

    raise ValueError(f"unsupported live event type: {event.event_type}")


def _field_changed(before: dict[str, Any] | None, after: dict[str, Any] | None, field: str) -> bool:
    return (before or {}).get(field) != (after or {}).get(field)


def _git_state(state: dict[str, Any] | None) -> dict[str, Any] | None:
    if state is None:
        return None
    git = state.get("git") if isinstance(state.get("git"), dict) else state
    if not isinstance(git, dict) or "is_repo" not in git:
        return None
    return {
        "is_repo": bool(git.get("is_repo", False)),
        "branch": _optional_string(git.get("branch")),
        "head": _optional_string(git.get("head")),
        "last_commit_at": _optional_string(git.get("last_commit_at")),
        "remote": _optional_string(git.get("remote")),
        "dirty": bool(git.get("dirty", False)),
    }


def _project_state(state: dict[str, Any] | None) -> dict[str, Any] | None:
    if state is None:
        return None
    name = state.get("name")
    path = state.get("path")
    types = state.get("types", [])
    if not isinstance(name, str) or not name or not isinstance(path, str) or not path:
        return None
    return {
        "name": name,
        "path": path,
        "types": sorted(item for item in types if isinstance(item, str)) if isinstance(types, list) else [],
    }


def _runtime_state(state: dict[str, Any] | None) -> dict[str, Any] | None:
    if state is None:
        return None
    name = state.get("name")
    if not isinstance(name, str) or not name:
        return None
    return {
        "name": name,
        "version": _optional_string(state.get("version")),
        "executable_path": _optional_string(state.get("executable_path")),
        "real_path": _optional_string(state.get("real_path")),
        "manager": _optional_string(state.get("manager")),
        "source": _optional_string(state.get("source")),
        "scope": _optional_string(state.get("scope")),
        "project": _optional_string(state.get("project")),
        "active_on_path": bool(state.get("active_on_path", False)),
    }


def _optional_string(value: object) -> str | None:
    return value if isinstance(value, str) and value else None
