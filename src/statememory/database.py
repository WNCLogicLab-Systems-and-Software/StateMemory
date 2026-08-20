"""SQLite persistence for LogicLab StateMemory."""

from dataclasses import dataclass
import hashlib
import json
import os
import sqlite3
from pathlib import Path
from typing import Any

from statememory.coverage import CoverageRecord


SCHEMA_VERSION = 3


@dataclass(frozen=True)
class ObservedStateRecord:
    state_type: str
    subject: str
    observed_at: str
    state: dict[str, Any]


@dataclass(frozen=True)
class ExternalEventPersistResult:
    event_id: int
    inserted: bool


@dataclass(frozen=True)
class EventRecord:
    id: int
    occurred_at: str
    recorded_at: str
    event_type: str
    category: str
    subject: str
    source: str
    observation_type: str
    confidence: str
    before_state: dict[str, Any] | None
    after_state: dict[str, Any] | None
    details: dict[str, Any] | None
    source_event_id: str | None


def initialize_database(database_path: Path) -> None:
    """Create or migrate the StateMemory database without losing history."""
    database_path = Path(database_path)

    if database_path.parent.is_symlink():
        raise RuntimeError("StateMemory database directory must not be a symlink")

    database_path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)

    if database_path.parent.stat().st_uid != os.geteuid():
        raise RuntimeError("StateMemory database directory is not owned by the current user")

    database_path.parent.chmod(0o700)

    if database_path.is_symlink():
        raise RuntimeError("StateMemory database path must not be a symlink")

    if database_path.exists():
        if database_path.stat().st_uid != os.geteuid():
            raise RuntimeError("StateMemory database is not owned by the current user")
        database_path.chmod(0o600)
    else:
        descriptor = os.open(
            database_path,
            os.O_CREAT | os.O_EXCL | os.O_WRONLY,
            0o600,
        )
        os.close(descriptor)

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
                event_key TEXT NOT NULL UNIQUE,
                source_event_id TEXT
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

            CREATE TABLE IF NOT EXISTS collector_coverage (
                collector_id TEXT PRIMARY KEY,
                delivery_mode TEXT NOT NULL,
                coverage_status TEXT NOT NULL,
                last_success_at TEXT,
                reason_code TEXT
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
            if current_version < 3:
                event_columns = {
                    str(row[1]) for row in connection.execute("PRAGMA table_info(events)")
                }
                if "source_event_id" not in event_columns:
                    connection.execute(
                        "ALTER TABLE events ADD COLUMN source_event_id TEXT"
                    )
            if current_version < SCHEMA_VERSION:
                connection.execute(
                    "UPDATE schema_version SET version = ?",
                    (SCHEMA_VERSION,),
                )

        connection.execute(
            """
            CREATE UNIQUE INDEX IF NOT EXISTS events_source_event_id_unique
            ON events(source, source_event_id)
            WHERE source_event_id IS NOT NULL
            """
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


def record_external_event(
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
    source_event_id: str,
    before_state: dict[str, Any] | None = None,
    after_state: dict[str, Any] | None = None,
    details: dict[str, Any] | None = None,
) -> ExternalEventPersistResult:
    """Persist a cross-process event once by its validated upstream identity."""
    if not source_event_id:
        raise ValueError("source_event_id must not be empty")
    event_key = make_external_event_key(source=source, source_event_id=source_event_id)
    connection = sqlite3.connect(Path(database_path))
    try:
        row = connection.execute(
            """
            INSERT INTO events (
                occurred_at, recorded_at, event_type, category, subject,
                source, observation_type, confidence, before_state,
                after_state, details, event_key, source_event_id
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT DO NOTHING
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
                event_key,
                source_event_id,
            ),
        ).fetchone()
        inserted = row is not None
        if row is None:
            row = connection.execute(
                "SELECT id FROM events WHERE source = ? AND source_event_id = ?",
                (source, source_event_id),
            ).fetchone()
        connection.commit()
        if row is None:
            raise RuntimeError("StateMemory external event insert returned no event ID")
        return ExternalEventPersistResult(event_id=int(row[0]), inserted=inserted)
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


def make_external_event_key(*, source: str, source_event_id: str) -> str:
    payload = {"source": source, "source_event_id": source_event_id}
    encoded = json.dumps(payload, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return hashlib.sha256(encoded).hexdigest()


def current_revision(database_path: Path) -> int:
    """Return the maximum durable event ID, or zero for an empty event log."""
    connection = sqlite3.connect(Path(database_path))
    try:
        row = connection.execute("SELECT COALESCE(MAX(id), 0) FROM events").fetchone()
    finally:
        connection.close()
    return 0 if row is None else int(row[0])


def get_event_by_id(database_path: Path, event_id: int) -> EventRecord:
    """Return one durable event row decoded for bounded wire projection."""
    connection = sqlite3.connect(Path(database_path))
    try:
        row = connection.execute(
            """
            SELECT id, occurred_at, recorded_at, event_type, category, subject,
                   source, observation_type, confidence, before_state, after_state,
                   details, source_event_id
            FROM events
            WHERE id = ?
            """,
            (event_id,),
        ).fetchone()
    finally:
        connection.close()
    if row is None:
        raise KeyError(f"StateMemory event {event_id} does not exist")
    return _event_record_from_row(row)


def get_event_by_source_event_id(
    database_path: Path,
    *,
    source: str,
    source_event_id: str,
) -> EventRecord | None:
    """Return an imported event by its validated upstream identity."""
    connection = sqlite3.connect(Path(database_path))
    try:
        row = connection.execute(
            """
            SELECT id, occurred_at, recorded_at, event_type, category, subject,
                   source, observation_type, confidence, before_state, after_state,
                   details, source_event_id
            FROM events
            WHERE source = ? AND source_event_id = ?
            """,
            (source, source_event_id),
        ).fetchone()
    finally:
        connection.close()
    return None if row is None else _event_record_from_row(row)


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
    return [
        (record.subject, record.state)
        for record in list_observed_state_records(database_path, state_type=state_type)
    ]


def list_observed_state_records(
    database_path: Path,
    *,
    state_type: str | None = None,
) -> list[ObservedStateRecord]:
    """Return current observed state with its StateMemory metadata."""
    connection = sqlite3.connect(Path(database_path))
    try:
        if state_type is None:
            rows = connection.execute(
                """
                SELECT state_type, subject, observed_at, state_json
                FROM observed_states
                ORDER BY state_type ASC, subject ASC
                """
            ).fetchall()
        else:
            rows = connection.execute(
                """
                SELECT state_type, subject, observed_at, state_json
                FROM observed_states
                WHERE state_type = ?
                ORDER BY subject ASC
                """,
                (state_type,),
            ).fetchall()
    finally:
        connection.close()
    return [
        ObservedStateRecord(
            state_type=str(row_state_type),
            subject=str(subject),
            observed_at=str(observed_at),
            state=json.loads(state_json),
        )
        for row_state_type, subject, observed_at, state_json in rows
    ]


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


def put_collector_coverage(database_path: Path, record: CoverageRecord) -> None:
    """Upsert one validated collector coverage record."""
    connection = sqlite3.connect(Path(database_path))
    try:
        connection.execute(
            """
            INSERT INTO collector_coverage (
                collector_id, delivery_mode, coverage_status,
                last_success_at, reason_code
            ) VALUES (?, ?, ?, ?, ?)
            ON CONFLICT(collector_id) DO UPDATE SET
                delivery_mode = excluded.delivery_mode,
                coverage_status = excluded.coverage_status,
                last_success_at = excluded.last_success_at,
                reason_code = excluded.reason_code
            """,
            (
                record.collector_id,
                record.delivery_mode,
                record.coverage_status,
                record.last_success_at,
                record.reason_code,
            ),
        )
        connection.commit()
    finally:
        connection.close()


def list_collector_coverage(database_path: Path) -> list[CoverageRecord]:
    """Return validated collector coverage ordered by collector ID."""
    connection = sqlite3.connect(Path(database_path))
    try:
        rows = connection.execute(
            """
            SELECT collector_id, delivery_mode, coverage_status,
                   last_success_at, reason_code
            FROM collector_coverage
            ORDER BY collector_id ASC
            """
        ).fetchall()
    finally:
        connection.close()
    return [CoverageRecord(*row) for row in rows]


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


def _event_record_from_row(row: tuple[Any, ...]) -> EventRecord:
    return EventRecord(
        id=int(row[0]),
        occurred_at=str(row[1]),
        recorded_at=str(row[2]),
        event_type=str(row[3]),
        category=str(row[4]),
        subject=str(row[5]),
        source=str(row[6]),
        observation_type=str(row[7]),
        confidence=str(row[8]),
        before_state=_decode_json(row[9]),
        after_state=_decode_json(row[10]),
        details=_decode_json(row[11]),
        source_event_id=None if row[12] is None else str(row[12]),
    )


def _encode_json(value: dict[str, Any] | None) -> str | None:
    if value is None:
        return None
    return json.dumps(value, sort_keys=True, separators=(",", ":"))


def _decode_json(value: str | None) -> dict[str, Any] | None:
    if value is None:
        return None
    decoded = json.loads(value)
    if not isinstance(decoded, dict):
        raise RuntimeError("StateMemory event JSON field is not an object")
    return decoded
