import json
import socket
import time

import pytest

from statememory.database import get_event_by_id, initialize_database, record_event
from statememory.live_server import LiveEventServer, state_event_to_wire
from statememory.protocol import ProtocolValidationError, validate_live_event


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


def _git_event(revision=43):
    return {
        "protocol": "logiclab-statememory-event",
        "schema_version": 1,
        "event_id": f"sm-{revision}",
        "revision": revision,
        "origin": "statememory",
        "occurred_at": "2026-08-19T19:00:01Z",
        "observed_at": "2026-08-19T19:00:01Z",
        "category": "git",
        "event_type": "branch.changed",
        "subject": "example-project",
        "confidence": "direct",
        "before": {
            "is_repo": True,
            "branch": "main",
            "head": "a" * 40,
            "last_commit_at": "2026-08-19T18:59:00Z",
            "remote": "https://github.com/example/example-project",
            "dirty": False,
        },
        "after": {
            "is_repo": True,
            "branch": "feature/test",
            "head": "b" * 40,
            "last_commit_at": "2026-08-19T19:00:01Z",
            "remote": "https://github.com/example/example-project",
            "dirty": False,
        },
    }


def test_live_server_sends_one_complete_valid_ndjson_event(tmp_path):
    socket_path = tmp_path / "runtime" / "live.sock"
    server = LiveEventServer(socket_path=socket_path)
    server.start()
    client = _connect(socket_path)
    client.settimeout(2)
    try:
        deadline = time.monotonic() + 2
        while server.client_count == 0 and time.monotonic() < deadline:
            time.sleep(0.01)
        server.publish(_git_event())
        received = b""
        while not received.endswith(b"\n"):
            received += client.recv(4096)
    finally:
        client.close()
        server.close()

    decoded = json.loads(received)
    assert decoded["event_id"] == "sm-43"
    assert validate_live_event(decoded)["event_type"] == "branch.changed"


def test_live_server_rejects_oversized_event_before_send(tmp_path):
    server = LiveEventServer(socket_path=tmp_path / "runtime" / "live.sock")
    event = _git_event()
    event["after"]["branch"] = "x" * (64 * 1024)

    with pytest.raises(ProtocolValidationError) as error:
        server.publish(event)
    assert error.value.code == "live_event_too_large"
    server.close()


def test_slow_client_queue_is_bounded_and_does_not_block_publisher(tmp_path):
    socket_path = tmp_path / "runtime" / "live.sock"
    server = LiveEventServer(socket_path=socket_path, max_client_queue_bytes=128)
    server.start()
    client = _connect(socket_path)
    try:
        deadline = time.monotonic() + 2
        while server.client_count == 0 and time.monotonic() < deadline:
            time.sleep(0.01)
        started = time.monotonic()
        server.publish(_git_event())
        elapsed = time.monotonic() - started
        deadline = time.monotonic() + 2
        while server.client_count != 0 and time.monotonic() < deadline:
            time.sleep(0.01)
    finally:
        client.close()
        server.close()

    assert elapsed < 0.2
    assert server.client_count == 0


def test_project_git_database_event_projects_to_bounded_wire_event(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)
    before = {
        "name": "example-project",
        "path": "/home/tester/Projects/example-project",
        "types": ["rust"],
        "git": {
            "is_repo": True,
            "branch": "main",
            "head": "a" * 40,
            "last_commit_at": "2026-08-19T18:59:00Z",
            "remote": "https://github.com/example/example-project",
            "dirty": False,
        },
        "secret_internal": "never-wire",
    }
    after = {
        **before,
        "git": {**before["git"], "branch": "feature/test", "head": "b" * 40},
    }
    event_id = record_event(
        database_path,
        occurred_at="2026-08-19T19:00:01Z",
        recorded_at="2026-08-19T19:00:01Z",
        event_type="project_state_changed",
        category="project",
        subject="example-project",
        source="statememory-live",
        observation_type="observed",
        confidence="direct",
        before_state=before,
        after_state=after,
    )

    wire = state_event_to_wire(get_event_by_id(database_path, event_id))

    assert wire["event_id"] == f"sm-{event_id}"
    assert wire["revision"] == event_id
    assert wire["category"] == "git"
    assert wire["event_type"] == "branch.changed"
    assert wire["before"]["branch"] == "main"
    assert wire["after"]["branch"] == "feature/test"
    assert "secret_internal" not in json.dumps(wire)
    validate_live_event(wire)


def test_environment_event_can_signal_snapshot_reconciliation_without_raw_descriptor_blob(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)
    event_id = record_event(
        database_path,
        occurred_at="2026-08-19T19:00:01Z",
        recorded_at="2026-08-19T19:00:01Z",
        event_type="project_environment_changed",
        category="project",
        subject="example-project",
        source="statememory-live",
        observation_type="observed",
        confidence="direct",
        before_state={"project": "example-project", "descriptors": [{"contents": "no"}]},
        after_state={"project": "example-project", "descriptors": [{"contents": "still-no"}]},
    )

    wire = state_event_to_wire(get_event_by_id(database_path, event_id))

    assert wire["category"] == "environment"
    assert wire["event_type"] == "environment.changed"
    assert wire["before"] is None
    assert wire["after"] is None
    assert "contents" not in json.dumps(wire)
    validate_live_event(wire)
