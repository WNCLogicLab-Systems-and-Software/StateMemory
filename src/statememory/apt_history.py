"""Parse APT history into normalized StateMemory event candidates."""

from __future__ import annotations

import re
from typing import Any


_PACKAGE_RE = re.compile(
    r"^(?P<name>[^:]+):(?P<arch>\S+)\s+\((?P<states>.*)\)$"
)
_ACTIONS = {
    "Install": "software_installed",
    "Upgrade": "software_upgraded",
    "Remove": "software_removed",
    "Purge": "software_purged",
}


def parse_apt_history(
    log_text: str,
    *,
    utc_offset: str,
) -> list[dict[str, Any]]:
    """Parse APT history text into reconstructed software events."""
    events: list[dict[str, Any]] = []

    for transaction in _parse_transactions(log_text):
        start_date = transaction.get("Start-Date")
        if start_date is None:
            continue

        occurred_at = _normalize_timestamp(start_date, utc_offset)
        commandline = transaction.get("Commandline", "")

        for action_name, event_type in _ACTIONS.items():
            action_value = transaction.get(action_name)
            if action_value is None:
                continue

            for entry in _split_package_entries(action_value):
                package = _parse_package_entry(entry)
                if package is None:
                    continue

                before_state, after_state = _states_for_action(
                    action_name,
                    package["architecture"],
                    package["states"],
                )

                events.append(
                    {
                        "occurred_at": occurred_at,
                        "event_type": event_type,
                        "category": "software",
                        "subject": package["name"],
                        "source": "apt-history",
                        "observation_type": "reconstructed",
                        "confidence": "high",
                        "before_state": before_state,
                        "after_state": after_state,
                        "details": {"commandline": commandline},
                    }
                )

    return events


def _parse_transactions(log_text: str) -> list[dict[str, str]]:
    transactions: list[dict[str, str]] = []

    for block in re.split(r"\n\s*\n", log_text.strip()):
        fields: dict[str, str] = {}
        for line in block.splitlines():
            if ": " not in line:
                continue
            key, value = line.split(": ", 1)
            fields[key] = value
        if fields:
            transactions.append(fields)

    return transactions


def _split_package_entries(value: str) -> list[str]:
    entries: list[str] = []
    start = 0
    depth = 0

    for index, character in enumerate(value):
        if character == "(":
            depth += 1
        elif character == ")":
            depth = max(0, depth - 1)
        elif character == "," and depth == 0:
            entries.append(value[start:index].strip())
            start = index + 1

    final_entry = value[start:].strip()
    if final_entry:
        entries.append(final_entry)

    return entries


def _parse_package_entry(entry: str) -> dict[str, Any] | None:
    match = _PACKAGE_RE.match(entry.strip())
    if match is None:
        return None

    states = [part.strip() for part in match.group("states").split(",")]
    return {
        "name": match.group("name"),
        "architecture": match.group("arch"),
        "states": states,
    }


def _states_for_action(
    action_name: str,
    architecture: str,
    states: list[str],
) -> tuple[dict[str, str] | None, dict[str, str] | None]:
    if not states:
        return None, None

    if action_name == "Install":
        return None, {"architecture": architecture, "version": states[0]}

    if action_name == "Upgrade" and len(states) >= 2:
        return (
            {"architecture": architecture, "version": states[0]},
            {"architecture": architecture, "version": states[1]},
        )

    if action_name in {"Remove", "Purge"}:
        return {"architecture": architecture, "version": states[0]}, None

    return None, None


def _normalize_timestamp(value: str, utc_offset: str) -> str:
    date_part, time_part = value.split()
    return f"{date_part}T{time_part}{utc_offset}"
