"""SQLite persistence for LogicLab StateMemory."""

import hashlib
import json
import sqlite3
from pathlib import Path
from typing import Any


SCHEMA_VERSION = 2


def initialize_database(database_path: Path) -> None:
    """Create or migrate the StateMemory database without losing history."""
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

            CREATE TABLE IF NOT EXISTS observed_states (
                state_type TEXT NOT NULL,
                subject TEXT NOT NULL,
                observed_at TEXT NOT NULL,
                state_json TEXT NOT NULL,
                state_hash TEXT NOT NULL,
                PRIMARY KEY (state_type, subject)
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
        else:
            current_version = int(existing_version[0])
            if current_version > SCHEMA_VERSION:
                raise RuntimeError(
                    f"database schema {current_version} is newer than supported {SCHEMA_VERSION}"
                )
            if current_version < SCHEMA_VERSION:
                connection.execute(
                    "UPDATE schema_version SET version = ?",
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
                occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state,
                after_state, details, event_key
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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


def get_observed_state(
    database_path: Path,
    *,
    state_type: str,
    subject: str,
) -> dict[str, Any] | None:
    """Return the latest directly observed state for one subject."""
    connection = sqlite3.connect(Path(database_path))
    try:
        row = connection.execute(
            """
            SELECT state_json
            FROM observed_states
            WHERE state_type = ? AND subject = ?
            """,
            (state_type, subject),
        ).fetchone()
    finally:
        connection.close()
    return None if row is None else json.loads(row[0])


def list_observed_states(
    database_path: Path,
    *,
    state_type: str,
) -> list[tuple[str, dict[str, Any]]]:
    """Return current observed subjects and decoded state for one state type."""
    connection = sqlite3.connect(Path(database_path))
    try:
        rows = connection.execute(
            """
            SELECT subject, state_json
            FROM observed_states
            WHERE state_type = ?
            ORDER BY subject ASC
            """,
            (state_type,),
        ).fetchall()
    finally:
        connection.close()
    return [(str(subject), json.loads(state_json)) for subject, state_json in rows]


def put_observed_state(
    database_path: Path,
    *,
    state_type: str,
    subject: str,
    observed_at: str,
    state: dict[str, Any],
) -> None:
    """Replace the current observed state for a subject."""
    state_json = _encode_json(state)
    if state_json is None:
        raise ValueError("observed state cannot be null")
    state_hash = hashlib.sha256(state_json.encode("utf-8")).hexdigest()
    connection = sqlite3.connect(Path(database_path))
    try:
        connection.execute(
            """
            INSERT INTO observed_states (
                state_type, subject, observed_at, state_json, state_hash
            ) VALUES (?, ?, ?, ?, ?)
            ON CONFLICT(state_type, subject) DO UPDATE SET
                observed_at = excluded.observed_at,
                state_json = excluded.state_json,
                state_hash = excluded.state_hash
            """,
            (state_type, subject, observed_at, state_json, state_hash),
        )
        connection.commit()
    finally:
        connection.close()


def delete_observed_state(
    database_path: Path,
    *,
    state_type: str,
    subject: str,
) -> None:
    """Delete one current-state row without rewriting historical events."""
    connection = sqlite3.connect(Path(database_path))
    try:
        connection.execute(
            "DELETE FROM observed_states WHERE state_type = ? AND subject = ?",
            (state_type, subject),
        )
        connection.commit()
    finally:
        connection.close()


def prune_runtime_alias_states(
    database_path: Path,
    *,
    canonical_subjects: dict[tuple[str, str], str],
) -> int:
    """Delete only stale runtime current-state aliases for known real executables."""
    connection = sqlite3.connect(Path(database_path))
    try:
        rows = connection.execute(
            """
            SELECT subject, state_json
            FROM observed_states
            WHERE state_type = 'runtime'
            """
        ).fetchall()
        stale_subjects: list[str] = []
        for subject, state_json in rows:
            state = json.loads(state_json)
            key = (str(state.get("name", "")), str(state.get("real_path", "")))
            canonical_subject = canonical_subjects.get(key)
            if canonical_subject is not None and subject != canonical_subject:
                stale_subjects.append(str(subject))

        connection.executemany(
            "DELETE FROM observed_states WHERE state_type = 'runtime' AND subject = ?",
            [(subject,) for subject in stale_subjects],
        )
        connection.commit()
        return len(stale_subjects)
    finally:
        connection.close()


def _encode_json(value: dict[str, Any] | None) -> str | None:
    if value is None:
        return None
    return json.dumps(value, sort_keys=True, separators=(",", ":"))
