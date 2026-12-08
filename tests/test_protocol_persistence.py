import sqlite3
from pathlib import Path

import pytest

from statememory.coverage import CoverageRecord
from statememory.database import (
    current_revision,
    initialize_database,
    list_collector_coverage,
    list_observed_state_records,
    put_collector_coverage,
    put_observed_state,
    record_event,
    record_external_event,
)


def _make_v2_database(database_path: Path) -> None:
    connection = sqlite3.connect(database_path)
    try:
        connection.executescript(
            """
            CREATE TABLE schema_version (version INTEGER NOT NULL);
            INSERT INTO schema_version (version) VALUES (2);

            CREATE TABLE events (
                id INTEGER PRIMARY KEY,
                occurred_at TEXT NOT NULL,
                recorded_at TEXT NOT NULL,
                event_type TEXT NOT NULL,
                category TEXT NOT NULL,
                subject TEXT NOT NULL,
                source TEXT NOT NULL,
                observation_type TEXT NOT NULL,
                confidence TEXT NOT NULL,
                before_state TEXT,
                after_state TEXT,
                details TEXT,
                event_key TEXT NOT NULL UNIQUE
            );

            INSERT INTO events (
                id, occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state, after_state,
                details, event_key
            ) VALUES (
                7,
                '2026-08-19T18:00:00Z',
                '2026-08-19T18:00:00Z',
                'project_discovered',
                'project',
                'example-project',
                'statememory-scan',
                'observed',
                'direct',
                NULL,
                '{"name":"example-project"}',
                NULL,
                'legacy-event-key'
            );

            CREATE TABLE software_instances (id INTEGER PRIMARY KEY);
            CREATE TABLE projects (id INTEGER PRIMARY KEY);
            CREATE TABLE snapshots (id INTEGER PRIMARY KEY);
            CREATE TABLE observed_states (
                state_type TEXT NOT NULL,
                subject TEXT NOT NULL,
                observed_at TEXT NOT NULL,
                state_json TEXT NOT NULL,
                state_hash TEXT NOT NULL,
                PRIMARY KEY (state_type, subject)
            );
            """
        )
        connection.commit()
    finally:
        connection.close()


def test_v2_database_migrates_to_v3_without_losing_history(tmp_path):
    database_path = tmp_path / "statememory.db"
    _make_v2_database(database_path)

    initialize_database(database_path)

    connection = sqlite3.connect(database_path)
    try:
        version = connection.execute("SELECT version FROM schema_version").fetchone()
        columns = {
            row[1] for row in connection.execute("PRAGMA table_info(events)")
        }
        tables = {
            row[0]
            for row in connection.execute(
                "SELECT name FROM sqlite_master WHERE type = 'table'"
            )
        }
        event = connection.execute(
            "SELECT id, subject, event_key FROM events WHERE id = 7"
        ).fetchone()
    finally:
        connection.close()

    assert version == (3,)
    assert "source_event_id" in columns
    assert "collector_coverage" in tables
    assert event == (7, "example-project", "legacy-event-key")


def test_coverage_validation_and_round_trip(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)

    record = CoverageRecord(
        collector_id="git",
        delivery_mode="live_watched",
        coverage_status="healthy",
        last_success_at="2026-08-19T19:00:00Z",
    )
    put_collector_coverage(database_path, record)

    assert list_collector_coverage(database_path) == [record]

    with pytest.raises(ValueError):
        CoverageRecord("git", "degraded", "healthy", None)
    with pytest.raises(ValueError):
        CoverageRecord("git", "periodic", "current", None)


def test_current_revision_is_zero_when_empty_then_tracks_max_event_id(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)

    assert current_revision(database_path) == 0

    first = record_event(
        database_path,
        occurred_at="2026-08-19T19:00:00Z",
        recorded_at="2026-08-19T19:00:00Z",
        event_type="project_discovered",
        category="project",
        subject="example-project",
        source="statememory-scan",
        observation_type="observed",
        confidence="direct",
        after_state={"name": "example-project"},
    )
    second = record_event(
        database_path,
        occurred_at="2026-08-19T19:00:01Z",
        recorded_at="2026-08-19T19:00:01Z",
        event_type="project_state_changed",
        category="project",
        subject="example-project",
        source="statememory-scan",
        observation_type="observed",
        confidence="direct",
        before_state={"name": "example-project"},
        after_state={"name": "example-project", "dirty": True},
    )

    assert second > first
    assert current_revision(database_path) == second


def test_external_event_is_idempotent_by_source_event_id(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)

    kwargs = dict(
        occurred_at="2026-08-19T19:00:02Z",
        recorded_at="2026-08-19T19:00:03Z",
        event_type="profile.activated",
        category="operating-profile",
        subject="BEAR",
        source="bear",
        observation_type="reported",
        confidence="direct",
        source_event_id="bear-abc",
        details={
            "previous_profile": "balanced",
            "profile": "performance",
            "activation": "manual",
        },
    )

    first = record_external_event(database_path, **kwargs)
    second = record_external_event(database_path, **kwargs)

    assert first.inserted is True
    assert second.inserted is False
    assert second.event_id == first.event_id

    connection = sqlite3.connect(database_path)
    try:
        count = connection.execute(
            "SELECT COUNT(*) FROM events WHERE source = 'bear' AND source_event_id = 'bear-abc'"
        ).fetchone()[0]
    finally:
        connection.close()
    assert count == 1


def test_observed_state_records_include_metadata(tmp_path):
    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)
    put_observed_state(
        database_path,
        state_type="project",
        subject="example-project",
        observed_at="2026-08-19T19:00:00Z",
        state={"name": "example-project", "path": "/home/tester/Projects/example-project"},
    )

    records = list_observed_state_records(database_path)

    assert len(records) == 1
    assert records[0].state_type == "project"
    assert records[0].subject == "example-project"
    assert records[0].observed_at == "2026-08-19T19:00:00Z"
    assert records[0].state["name"] == "example-project"
