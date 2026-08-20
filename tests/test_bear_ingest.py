import json
import socket
import sqlite3
import time
from pathlib import Path

import pytest

from statememory.bear_ingest import (
    BearProvenanceServer,
    ProvenanceIdentityConflict,
    handle_bear_provenance_line,
    make_ack,
)
from statememory.database import initialize_database

FIXTURE = Path(__file__).parents[1] / "docs/superpowers/fixtures/statememory-bear-v1/bear-provenance-valid.ndjson"


def fixture_line():
    return FIXTURE.read_bytes()


def event_count(database_path):
    connection = sqlite3.connect(database_path)
    try:
        return connection.execute("SELECT COUNT(*) FROM events WHERE source = 'bear'").fetchone()[0]
    finally:
        connection.close()


def test_handle_line_persists_then_returns_duplicate_ack(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)

    first = handle_bear_provenance_line(
        database_path, fixture_line(), recorded_at="2026-08-19T19:00:03Z"
    )
    second = handle_bear_provenance_line(
        database_path, fixture_line(), recorded_at="2026-08-19T19:00:04Z"
    )

    assert first["status"] == "persisted"
    assert second["status"] == "duplicate"
    assert first["event_id"] == second["event_id"] == "bear-fixture-1"
    assert event_count(database_path) == 1


def test_reused_event_id_with_different_content_is_rejected(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)
    handle_bear_provenance_line(
        database_path, fixture_line(), recorded_at="2026-08-19T19:00:03Z"
    )
    changed = json.loads(fixture_line())
    changed["details"]["profile"] = "balanced"

    with pytest.raises(ProvenanceIdentityConflict):
        handle_bear_provenance_line(
            database_path,
            (json.dumps(changed, separators=(",", ":")) + "\n").encode(),
            recorded_at="2026-08-19T19:00:04Z",
        )
    assert event_count(database_path) == 1


def test_rejected_message_never_persists(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)
    bad = json.loads(fixture_line())
    bad["details"]["prompt"] = "secret"

    ack = handle_bear_provenance_line(
        database_path,
        (json.dumps(bad, separators=(",", ":")) + "\n").encode(),
        recorded_at="2026-08-19T19:00:03Z",
        reject_to_ack=True,
    )

    assert ack["status"] == "rejected"
    assert ack["reason_code"] in {"forbidden_field", "unknown_detail_field"}
    assert event_count(database_path) == 0


def _connect(path):
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    deadline = time.monotonic() + 2
    while True:
        try:
            client.connect(str(path))
            return client
        except FileNotFoundError:
            if time.monotonic() >= deadline:
                raise
            time.sleep(0.01)


def test_socket_lost_ack_resend_persists_exactly_once(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)
    socket_path = tmp_path / "runtime" / "bear-provenance.sock"
    server = BearProvenanceServer(database_path=database_path, socket_path=socket_path)
    server.start()
    first = _connect(socket_path)
    try:
        first.sendall(fixture_line())
    finally:
        first.close()

    deadline = time.monotonic() + 2
    while event_count(database_path) == 0 and time.monotonic() < deadline:
        time.sleep(0.01)

    second = _connect(socket_path)
    second.settimeout(2)
    try:
        second.sendall(fixture_line())
        response = b""
        while not response.endswith(b"\n"):
            response += second.recv(4096)
    finally:
        second.close()
        server.close()

    ack = json.loads(response)
    assert ack["status"] == "duplicate"
    assert event_count(database_path) == 1


def test_malformed_client_does_not_stop_server(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)
    socket_path = tmp_path / "runtime" / "bear-provenance.sock"
    server = BearProvenanceServer(database_path=database_path, socket_path=socket_path)
    server.start()
    bad = _connect(socket_path)
    try:
        bad.sendall(b"{not-json}\n")
    finally:
        bad.close()

    good = _connect(socket_path)
    good.settimeout(2)
    try:
        good.sendall(fixture_line())
        response = b""
        while not response.endswith(b"\n"):
            response += good.recv(4096)
    finally:
        good.close()
        server.close()

    assert json.loads(response)["status"] == "persisted"
    assert event_count(database_path) == 1


def test_ack_is_bounded_and_reason_only_exists_for_rejection():
    persisted = make_ack("bear-1", "persisted")
    rejected = make_ack("bear-1", "rejected", "invalid_origin")
    assert "reason_code" not in persisted
    assert rejected["reason_code"] == "invalid_origin"
