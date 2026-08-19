"""Meaningful-change detection for directly observed workstation state."""

from dataclasses import dataclass
from pathlib import Path
from typing import Any

from statememory.database import get_observed_state, put_observed_state, record_event


@dataclass(frozen=True)
class ObservationResult:
    changed: bool
    event_id: int | None


def record_observation(
    database_path: Path,
    *,
    state_type: str,
    subject: str,
    state: dict[str, Any],
    observed_at: str,
    category: str,
    first_event_type: str,
    changed_event_type: str,
    source: str = "statememory-scan",
    ignored_fields: tuple[str, ...] = (),
) -> ObservationResult:
    """Record an event only when non-volatile observed state meaningfully changes."""
    previous = get_observed_state(
        database_path,
        state_type=state_type,
        subject=subject,
    )
    if previous == state:
        return ObservationResult(changed=False, event_id=None)

    if previous is not None and _comparable(previous, ignored_fields) == _comparable(
        state, ignored_fields
    ):
        put_observed_state(
            database_path,
            state_type=state_type,
            subject=subject,
            observed_at=observed_at,
            state=state,
        )
        return ObservationResult(changed=False, event_id=None)

    event_type = first_event_type if previous is None else changed_event_type
    changed_fields = _changed_fields(previous, state, ignored_fields=ignored_fields)
    event_id = record_event(
        database_path,
        occurred_at=observed_at,
        recorded_at=observed_at,
        event_type=event_type,
        category=category,
        subject=subject,
        source=source,
        observation_type="observed",
        confidence="direct",
        before_state=previous,
        after_state=state,
        details={"changed_fields": changed_fields},
    )
    put_observed_state(
        database_path,
        state_type=state_type,
        subject=subject,
        observed_at=observed_at,
        state=state,
    )
    return ObservationResult(changed=True, event_id=event_id)


def _comparable(state: dict[str, Any], ignored_fields: tuple[str, ...]) -> dict[str, Any]:
    ignored = set(ignored_fields)
    return {key: value for key, value in state.items() if key not in ignored}


def _changed_fields(
    before: dict[str, Any] | None,
    after: dict[str, Any],
    *,
    ignored_fields: tuple[str, ...] = (),
) -> list[str]:
    ignored = set(ignored_fields)
    if before is None:
        return sorted(key for key in after if key not in ignored)
    keys = set(before) | set(after)
    return sorted(
        key
        for key in keys
        if key not in ignored and before.get(key) != after.get(key)
    )
