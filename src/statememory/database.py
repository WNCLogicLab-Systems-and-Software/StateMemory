"""SQLite persistence for LogicLab StateMemory."""

import hashlib
import json
import sqlite3
from pathlib import Path
from typing import Any


SCHEMA_VERSION = 1


def initialize_database(database_path: Path) -> None:
    """Create the StateMemory database and its initial schema."""
    database_path = Path(database_path)
    database_path.parent.mkdir(parents=True, exist_ok=True)

    connection = sqlite3.connect(database_path)

    try:
        connection.executescript(
            """
            CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS events (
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

            CREATE TABLE IF NOT EXISTS software_instances (
                id INTEGER PRIMARY KEY
            );

            CREATE TABLE IF NOT EXISTS projects (
                id INTEGER PRIMARY KEY
            );

            CREATE TABLE IF NOT EXISTS snapshots (
                id INTEGER PRIMARY KEY
            );
            """
        )

        existing_version = connection.execute(
            "SELECT version FROM schema_version LIMIT 1"
        ).fetchone()

        if existing_version is None:
            connection.execute(
                "INSERT INTO schema_version (version) VALUES (?)",
                (SCHEMA_VERSION,),
            )

        connection.commit()
    finally:
        connection.close()


def record_event(
    database_path: Path,
    *,
    occurred_at: str,
    recorded_at: str,
    event_type: str,
    category: str,
    subject: str,
    source: str,
    observation_type: str,
    confidence: str,
    before_state: dict[str, Any] | None = None,
    after_state: dict[str, Any] | None = None,
    details: dict[str, Any] | None = None,
    event_key: str | None = None,
) -> int:
    """Persist one StateMemory event and return its durable database ID."""
    resolved_event_key = event_key or make_event_key(
        occurred_at=occurred_at,
        event_type=event_type,
        subject=subject,
        source=source,
        before_state=before_state,
        after_state=after_state,
    )
    connection = sqlite3.connect(Path(database_path))

    try:
        row = connection.execute(
            """
            INSERT INTO events (
                occurred_at,
                recorded_at,
                event_type,
                category,
                subject,
                source,
                observation_type,
                confidence,
                before_state,
                after_state,
                details,
                event_key
            )
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(event_key) DO NOTHING
            RETURNING id
            """,
            (
                occurred_at,
                recorded_at,
                event_type,
                category,
                subject,
                source,
                observation_type,
                confidence,
                _encode_json(before_state),
                _encode_json(after_state),
                _encode_json(details),
                resolved_event_key,
            ),
        ).fetchone()

        if row is None:
            row = connection.execute(
                "SELECT id FROM events WHERE event_key = ?",
                (resolved_event_key,),
            ).fetchone()

        connection.commit()

        if row is None:
            raise RuntimeError("StateMemory event insert returned no event ID")

        return int(row[0])
    finally:
        connection.close()


def make_event_key(
    *,
    occurred_at: str,
    event_type: str,
    subject: str,
    source: str,
    before_state: dict[str, Any] | None = None,
    after_state: dict[str, Any] | None = None,
) -> str:
    """Build a deterministic identity for one meaningful StateMemory event."""
    payload = {
        "occurred_at": occurred_at,
        "event_type": event_type,
        "subject": subject,
        "source": source,
        "before_state": before_state,
        "after_state": after_state,
    }
    encoded = json.dumps(
        payload,
        ensure_ascii=False,
        sort_keys=True,
        separators=(",", ":"),
    ).encode("utf-8")
    return hashlib.sha256(encoded).hexdigest()


def _encode_json(value: dict[str, Any] | None) -> str | None:
    """Encode structured event state deterministically."""
    if value is None:
        return None

    return json.dumps(
        value,
        sort_keys=True,
        separators=(",", ":"),
    )


def event_id_for_key(database_path: Path, event_key: str) -> int | None:
    """Return the durable ID for an event key when it already exists."""
    connection = sqlite3.connect(Path(database_path))
    try:
        row = connection.execute(
            "SELECT id FROM events WHERE event_key = ?",
            (event_key,),
        ).fetchone()
    finally:
        connection.close()

    return None if row is None else int(row[0])
