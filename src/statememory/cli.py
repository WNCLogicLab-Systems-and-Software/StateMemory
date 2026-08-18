"""Bounded command-line interface for LogicLab StateMemory."""

from __future__ import annotations

import argparse
import json
from datetime import datetime
from pathlib import Path

from statememory.apt_history import parse_apt_history
from statememory.apt_logs import read_apt_history_files
from statememory.database import initialize_database
from statememory.importer import import_event_candidates


def main(argv: list[str] | None = None) -> int:
    """Run the StateMemory CLI and return a process-style exit code."""
    parser = _build_parser()
    arguments = parser.parse_args(argv)

    if arguments.command == "reconstruct-apt":
        return _run_reconstruct_apt(arguments)

    parser.error(f"unsupported command: {arguments.command}")
    return 2


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="statememory")
    subparsers = parser.add_subparsers(dest="command", required=True)

    reconstruct = subparsers.add_parser(
        "reconstruct-apt",
        help="reconstruct package events from explicitly supplied APT history logs",
    )
    reconstruct.add_argument("--database", type=Path, required=True)
    reconstruct.add_argument(
        "--apt-log",
        action="append",
        type=Path,
        required=True,
        dest="apt_logs",
    )
    reconstruct.add_argument("--utc-offset", required=True)
    reconstruct.add_argument("--history-start")
    reconstruct.add_argument("--recorded-at")
    reconstruct.add_argument("--dry-run", action="store_true")

    return parser


def _run_reconstruct_apt(arguments: argparse.Namespace) -> int:
    log_text = read_apt_history_files(arguments.apt_logs)
    candidates = parse_apt_history(log_text, utc_offset=arguments.utc_offset)

    if arguments.dry_run:
        eligible = _count_eligible(candidates, arguments.history_start)
        print(
            json.dumps(
                {
                    "candidates": len(candidates),
                    "dry_run": True,
                    "eligible": eligible,
                    "filtered": len(candidates) - eligible,
                },
                sort_keys=True,
            )
        )
        return 0

    initialize_database(arguments.database)
    recorded_at = arguments.recorded_at or datetime.now().astimezone().isoformat(
        timespec="seconds"
    )
    result = import_event_candidates(
        arguments.database,
        candidates,
        recorded_at=recorded_at,
        history_start=arguments.history_start,
    )
    print(
        json.dumps(
            {
                "considered": result.considered,
                "dry_run": False,
                "duplicates": result.duplicates,
                "filtered": result.filtered,
                "imported": result.imported,
            },
            sort_keys=True,
        )
    )
    return 0


def _count_eligible(
    candidates: list[dict[str, object]],
    history_start: str | None,
) -> int:
    if history_start is None:
        return len(candidates)

    boundary = datetime.fromisoformat(history_start)
    return sum(
        datetime.fromisoformat(str(candidate["occurred_at"])) >= boundary
        for candidate in candidates
    )


if __name__ == "__main__":
    raise SystemExit(main())
