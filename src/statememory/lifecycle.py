"""Coverage-gated lifecycle removal history for observed StateMemory subjects."""

from __future__ import annotations

from collections.abc import Callable
from pathlib import Path
from typing import Any

from statememory.database import (
    delete_observed_state,
    list_observed_states,
    record_event,
)
from statememory.observer import ObservationResult


def record_removal(
    database_path: Path,
    *,
    state_type: str,
    subject: str,
    previous_state: dict[str, Any],
    observed_at: str,
    category: str,
    removed_event_type: str,
    source: str = "statememory-scan",
) -> ObservationResult:
    """Record one disappearance event and remove only its current-state row."""
    event_id = record_event(
        database_path,
        occurred_at=observed_at,
        recorded_at=observed_at,
        event_type=removed_event_type,
        category=category,
        subject=subject,
        source=source,
        observation_type="observed",
        confidence="direct",
        before_state=previous_state,
        after_state=None,
        details={"removed": True},
    )
    delete_observed_state(
        database_path,
        state_type=state_type,
        subject=subject,
    )
    return ObservationResult(changed=True, event_id=event_id)


def reconcile_removals(
    database_path: Path,
    *,
    state_type: str,
    current_subjects: set[str],
    complete: bool,
    observed_at: str,
    category: str,
    removed_event_type: str,
    source: str = "statememory-scan",
    state_filter: Callable[[str, dict[str, Any]], bool] | None = None,
) -> list[ObservationResult]:
    """Remove missing subjects only when their authoritative coverage is complete."""
    if not complete:
        return []

    results: list[ObservationResult] = []
    for subject, state in list_observed_states(database_path, state_type=state_type):
        if state_filter is not None and not state_filter(subject, state):
            continue
        if subject in current_subjects:
            continue
        results.append(
            record_removal(
                database_path,
                state_type=state_type,
                subject=subject,
                previous_state=state,
                observed_at=observed_at,
                category=category,
                removed_event_type=removed_event_type,
                source=source,
            )
        )
    return results
