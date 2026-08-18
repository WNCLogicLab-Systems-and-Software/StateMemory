"""Read-only history queries for LogicLab StateMemory."""

from __future__ import annotations

import json
import sqlite3
from collections import Counter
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


def summarize_history(database_path: Path) -> dict[str, Any]:
    """Return aggregate history counts without exposing event payload contents."""
    connection = sqlite3.connect(Path(database_path))
    try:
        rows = connection.execute(
            """
            SELECT occurred_at, event_type, category, observation_type
            FROM events
            ORDER BY occurred_at ASC, id ASC
            """
        ).fetchall()
    finally:
        connection.close()

    return {
        "total": len(rows),
        "first_occurred_at": rows[0][0] if rows else None,
        "last_occurred_at": rows[-1][0] if rows else None,
        "observation_types": dict(Counter(row[3] for row in rows)),
        "categories": dict(Counter(row[2] for row in rows)),
        "event_types": dict(Counter(row[1] for row in rows)),
    }


def _decode_json(value: str | None) -> dict[str, Any] | None:
    """Decode an optional structured StateMemory value."""
    if value is None:
        return None
    return json.loads(value)
