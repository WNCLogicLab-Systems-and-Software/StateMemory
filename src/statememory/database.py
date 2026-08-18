"""SQLite persistence for LogicLab StateMemory."""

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
                details TEXT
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
) -> int:
    """Persist one StateMemory event and return its database ID."""
    connection = sqlite3.connect(Path(database_path))

    try:
        cursor = connection.execute(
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
                details
            )
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
            ),
        )

        connection.commit()

        if cursor.lastrowid is None:
            raise RuntimeError("StateMemory event insert returned no event ID")

        return int(cursor.lastrowid)
    finally:
        connection.close()


def _encode_json(value: dict[str, Any] | None) -> str | None:
    """Encode structured event state deterministically."""
    if value is None:
        return None

    return json.dumps(
        value,
        sort_keys=True,
        separators=(",", ":"),
    )
