"""Import normalized event candidates into StateMemory."""

from __future__ import annotations

from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import Any, Iterable

from statememory.database import event_id_for_key, make_event_key, record_event


@dataclass(frozen=True)
class ImportResult:
    """Summary of one bounded StateMemory import pass."""

    considered: int
    imported: int
    duplicates: int
    filtered: int


def import_event_candidates(
    database_path: Path,
    events: Iterable[dict[str, Any]],
    *,
    recorded_at: str,
    history_start: str | None = None,
) -> ImportResult:
    """Persist eligible candidates while preserving idempotency."""
    considered = 0
    imported = 0
    duplicates = 0
    filtered = 0
    boundary = datetime.fromisoformat(history_start) if history_start else None

    for event in events:
        considered += 1
        occurred = datetime.fromisoformat(event["occurred_at"])
        if boundary is not None and occurred < boundary:
            filtered += 1
            continue

        event_key = make_event_key(
            occurred_at=event["occurred_at"],
            event_type=event["event_type"],
            subject=event["subject"],
            source=event["source"],
            before_state=event.get("before_state"),
            after_state=event.get("after_state"),
        )

        if event_id_for_key(database_path, event_key) is not None:
            duplicates += 1
            continue

        record_event(
            database_path,
            recorded_at=recorded_at,
            event_key=event_key,
            **event,
        )
        imported += 1

    return ImportResult(
        considered=considered,
        imported=imported,
        duplicates=duplicates,
        filtered=filtered,
    )
