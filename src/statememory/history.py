"""Read-only history queries for LogicLab StateMemory."""

import json
import sqlite3
from pathlib import Path
from typing import Any


def list_events(
    database_path: Path,
    *,
    limit: int = 100,
) -> list[dict[str, Any]]:
    """Return StateMemory events newest-first with decoded JSON state."""
    connection = sqlite3.connect(Path(database_path))
    connection.row_factory = sqlite3.Row

    try:
        rows = connection.execute(
            """
            SELECT
                id,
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
            FROM events
            ORDER BY occurred_at DESC, id DESC
            LIMIT ?
            """,
            (limit,),
        ).fetchall()
    finally:
        connection.close()

    return [
        {
            "id": row["id"],
            "occurred_at": row["occurred_at"],
            "recorded_at": row["recorded_at"],
            "event_type": row["event_type"],
            "category": row["category"],
            "subject": row["subject"],
            "source": row["source"],
            "observation_type": row["observation_type"],
            "confidence": row["confidence"],
            "before_state": _decode_json(row["before_state"]),
            "after_state": _decode_json(row["after_state"]),
            "details": _decode_json(row["details"]),
        }
        for row in rows
    ]


def _decode_json(value: str | None) -> dict[str, Any] | None:
    """Decode an optional structured StateMemory value."""
    if value is None:
        return None

    return json.loads(value)
