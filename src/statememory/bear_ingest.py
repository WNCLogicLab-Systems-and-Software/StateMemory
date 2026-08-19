"""Typed, append-only BEAR provenance ingestion for StateMemory."""

from __future__ import annotations

from datetime import datetime, timezone
import json
import os
from pathlib import Path
import socket
import threading
from typing import Any

from statememory.database import (
    ExternalEventPersistResult,
    get_event_by_source_event_id,
    record_external_event,
)
from statememory.ipc import (
    ensure_secure_socket_parent,
    peer_credentials,
    remove_stale_socket,
)
from statememory.protocol import (
    MAX_ACK_BYTES,
    MAX_BEAR_PROVENANCE_BYTES,
    ProtocolValidationError,
    ValidatedBearEvent,
    canonical_json_bytes,
    validate_bear_provenance,
)


class ProvenanceIdentityConflict(RuntimeError):
    pass


def persist_bear_event(
    database_path: Path,
    event: ValidatedBearEvent,
    *,
    recorded_at: str,
) -> ExternalEventPersistResult:
    """Persist one normalized BEAR event exactly once by upstream event ID."""
    normalized = validate_bear_provenance(event.to_wire())
    existing = get_event_by_source_event_id(
        database_path,
        source="bear",
        source_event_id=normalized.event_id,
    )
    if existing is not None:
        if not _same_bear_event(existing, normalized):
            raise ProvenanceIdentityConflict("source_event_id_conflict")
        return ExternalEventPersistResult(event_id=existing.id, inserted=False)

    return record_external_event(
        database_path,
        occurred_at=normalized.occurred_at,
        recorded_at=recorded_at,
        event_type=normalized.event_type,
        category=normalized.category,
        subject=normalized.subject,
        source="bear",
        observation_type="reported",
        confidence="direct",
        source_event_id=normalized.event_id,
        details=normalized.details,
    )


def make_ack(
    event_id: str,
    status: str,
    reason_code: str | None = None,
) -> dict[str, Any]:
    if status not in {"persisted", "duplicate", "rejected"}:
        raise ValueError("unsupported acknowledgment status")
    if not isinstance(event_id, str) or not event_id or len(event_id.encode("utf-8")) > 512:
        raise ValueError("invalid acknowledgment event_id")
    ack: dict[str, Any] = {
        "protocol": "bear-provenance-ack",
        "schema_version": 1,
        "event_id": event_id,
        "status": status,
    }
    if status == "rejected":
        code = reason_code or "rejected"
        if not isinstance(code, str) or not code or len(code.encode("utf-8")) > 128:
            raise ValueError("invalid acknowledgment reason_code")
        ack["reason_code"] = code
    if len(canonical_json_bytes(ack)) + 1 > MAX_ACK_BYTES:
        raise ValueError("ack_too_large")
    return ack


def handle_bear_provenance_line(
    database_path: Path,
    line: bytes,
    *,
    recorded_at: str | None = None,
    reject_to_ack: bool = False,
) -> dict[str, Any] | None:
    """Validate one complete NDJSON line, persist it, and build its ACK."""
    if len(line) > MAX_BEAR_PROVENANCE_BYTES + 1:
        return _reject_from_raw(None, "bear_provenance_too_large", reject_to_ack)
    payload = line[:-1] if line.endswith(b"\n") else line
    if b"\n" in payload or not payload:
        return _reject_from_raw(None, "invalid_ndjson_frame", reject_to_ack)
    try:
        decoded = json.loads(payload.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError):
        return _reject_from_raw(None, "malformed_json", reject_to_ack)
    if not isinstance(decoded, dict):
        return _reject_from_raw(None, "invalid_type", reject_to_ack)

    event_id = decoded.get("event_id") if isinstance(decoded.get("event_id"), str) else None
    try:
        event = validate_bear_provenance(decoded)
        result = persist_bear_event(
            database_path,
            event,
            recorded_at=recorded_at or _utc_now(),
        )
    except ProtocolValidationError as error:
        return _reject_from_raw(event_id, error.code, reject_to_ack)
    except ProvenanceIdentityConflict:
        return _reject_from_raw(event_id, "source_event_id_conflict", reject_to_ack)

    return make_ack(event.event_id, "persisted" if result.inserted else "duplicate")


class BearProvenanceServer:
    def __init__(self, *, database_path: Path, socket_path: Path):
        self.database_path = Path(database_path)
        self.socket_path = Path(socket_path)
        self._listener: socket.socket | None = None
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None
        self._clients: set[socket.socket] = set()
        self._lock = threading.Lock()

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
            listener.settimeout(0.1)
        except Exception:
            listener.close()
            raise
        self._listener = listener
        self._stop.clear()
        self._thread = threading.Thread(
            target=self._run,
            name="statememory-bear-ingest",
            daemon=True,
        )
        self._thread.start()

    def close(self) -> None:
        self._stop.set()
        listener = self._listener
        self._listener = None
        if listener is not None:
            try:
                listener.close()
            except OSError:
                pass
        with self._lock:
            clients = list(self._clients)
        for client in clients:
            try:
                client.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            try:
                client.close()
            except OSError:
                pass
        thread = self._thread
        self._thread = None
        if thread is not None and thread is not threading.current_thread():
            thread.join(timeout=1.0)
        try:
            if self.socket_path.exists() and self.socket_path.is_socket():
                self.socket_path.unlink()
        except OSError:
            pass

    def _run(self) -> None:
        while not self._stop.is_set():
            listener = self._listener
            if listener is None:
                return
            try:
                client, _ = listener.accept()
            except socket.timeout:
                continue
            except OSError:
                return
            try:
                credentials = peer_credentials(client)
                if credentials.uid != os.geteuid():
                    client.close()
                    continue
            except Exception:
                client.close()
                continue
            with self._lock:
                self._clients.add(client)
            threading.Thread(
                target=self._handle_client,
                args=(client,),
                name="statememory-bear-client",
                daemon=True,
            ).start()

    def _handle_client(self, client: socket.socket) -> None:
        buffer = bytearray()
        client.settimeout(0.25)
        try:
            while not self._stop.is_set():
                try:
                    chunk = client.recv(4096)
                except socket.timeout:
                    continue
                except OSError:
                    return
                if not chunk:
                    return
                buffer.extend(chunk)
                if len(buffer) > MAX_BEAR_PROVENANCE_BYTES + 1 and b"\n" not in buffer:
                    return
                while b"\n" in buffer:
                    line, _, remainder = buffer.partition(b"\n")
                    buffer = bytearray(remainder)
                    ack = handle_bear_provenance_line(
                        self.database_path,
                        bytes(line) + b"\n",
                        reject_to_ack=True,
                    )
                    if ack is None:
                        continue
                    encoded = canonical_json_bytes(ack) + b"\n"
                    if len(encoded) > MAX_ACK_BYTES:
                        return
                    try:
                        client.sendall(encoded)
                    except OSError:
                        return
        finally:
            with self._lock:
                self._clients.discard(client)
            try:
                client.close()
            except OSError:
                pass


def _same_bear_event(existing, event: ValidatedBearEvent) -> bool:
    return (
        existing.occurred_at == event.occurred_at
        and existing.event_type == event.event_type
        and existing.category == event.category
        and existing.subject == event.subject
        and existing.source == "bear"
        and existing.details == event.details
    )


def _reject_from_raw(
    event_id: str | None,
    reason_code: str,
    reject_to_ack: bool,
) -> dict[str, Any] | None:
    if not reject_to_ack:
        if reason_code == "source_event_id_conflict":
            raise ProvenanceIdentityConflict(reason_code)
        raise ProtocolValidationError(reason_code)
    if event_id is None:
        return None
    return make_ack(event_id, "rejected", reason_code)


def _utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds").replace("+00:00", "Z")
