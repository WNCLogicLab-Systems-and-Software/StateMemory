"""Bounded command-line interface for LogicLab StateMemory."""

from __future__ import annotations

import argparse
import json
from datetime import datetime
from pathlib import Path
import signal
import threading

from statememory.apt_history import parse_apt_history
from statememory.apt_logs import discover_apt_history_logs, read_apt_history_files
from statememory.bear_views import render_bear_views_safely
from statememory.config import (
    DEFAULT_CONFIG_PATH,
    DEFAULT_DATABASE_PATH,
    load_config,
    observer_config_from_mapping,
)
from statememory.database import initialize_database
from statememory.history import summarize_history
from statememory.importer import import_event_candidates
from statememory.project_metadata import (
    DEFAULT_PROJECT_METADATA_PATH,
    load_project_metadata,
)
from statememory.provenance import provenance_config_from_mapping
from statememory.resident_service import run_resident_service
from statememory.scanner import run_scan


def main(argv: list[str] | None = None) -> int:
    parser = _build_parser()
    arguments = parser.parse_args(argv)

    if arguments.command == "reconstruct-apt":
        return _run_reconstruct_apt(arguments)
    if arguments.command == "history":
        return _run_history(arguments)
    if arguments.command == "scan":
        return _run_scan(arguments)
    if arguments.command == "observe":
        return _run_observe(arguments)

    parser.error(f"unsupported command: {arguments.command}")
    return 2


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="statememory")
    subparsers = parser.add_subparsers(dest="command", required=True)

    reconstruct = subparsers.add_parser(
        "reconstruct-apt",
        help="reconstruct package events from APT history logs",
    )
    reconstruct.add_argument("--config", type=Path, default=DEFAULT_CONFIG_PATH)
    reconstruct.add_argument("--database", type=Path)
    reconstruct.add_argument("--apt-log", action="append", type=Path, dest="apt_logs")
    reconstruct.add_argument("--apt-dir", type=Path, default=Path("/var/log/apt"))
    reconstruct.add_argument("--utc-offset")
    reconstruct.add_argument("--history-start")
    reconstruct.add_argument("--recorded-at")
    reconstruct.add_argument("--dry-run", action="store_true")

    history = subparsers.add_parser("history", help="read StateMemory history")
    history.add_argument("--database", type=Path, default=DEFAULT_DATABASE_PATH)
    history.add_argument("--summary", action="store_true", required=True)

    scan = subparsers.add_parser(
        "scan",
        help="observe projects and development runtimes without changing them",
    )
    scan.add_argument("--config", type=Path, default=DEFAULT_CONFIG_PATH)
    scan.add_argument("--database", type=Path)
    scan.add_argument("--projects-root", type=Path)
    scan.add_argument("--generated-root", type=Path)
    scan.add_argument("--project-metadata", type=Path)
    scan.add_argument("--observed-at")
    scan.add_argument("--dry-run", action="store_true")

    observe = subparsers.add_parser(
        "observe",
        help="run the local-only resident StateMemory observer",
    )
    observe.add_argument("--config", type=Path, default=DEFAULT_CONFIG_PATH)
    observe.add_argument("--database", type=Path)
    observe.add_argument("--projects-root", type=Path)
    observe.add_argument("--generated-root", type=Path)

    return parser


def _run_reconstruct_apt(arguments: argparse.Namespace) -> int:
    config = load_config(arguments.config)
    database_path = arguments.database or DEFAULT_DATABASE_PATH
    history_start = arguments.history_start or config.get("history_start")
    utc_offset = arguments.utc_offset or _offset_from_history_start(history_start)
    apt_logs = arguments.apt_logs or discover_apt_history_logs(arguments.apt_dir)

    if not apt_logs:
        raise FileNotFoundError(f"no APT history logs found in {arguments.apt_dir}")

    log_text = read_apt_history_files(apt_logs)
    candidates = parse_apt_history(log_text, utc_offset=utc_offset)

    if arguments.dry_run:
        eligible = _count_eligible(candidates, history_start)
        print(
            json.dumps(
                {
                    "candidates": len(candidates),
                    "dry_run": True,
                    "eligible": eligible,
                    "filtered": len(candidates) - eligible,
                    "logs": len(apt_logs),
                },
                sort_keys=True,
            )
        )
        return 0

    initialize_database(database_path)
    recorded_at = arguments.recorded_at or datetime.now().astimezone().isoformat(
        timespec="seconds"
    )
    result = import_event_candidates(
        database_path,
        candidates,
        recorded_at=recorded_at,
        history_start=history_start,
    )
    print(
        json.dumps(
            {
                "considered": result.considered,
                "dry_run": False,
                "duplicates": result.duplicates,
                "filtered": result.filtered,
                "imported": result.imported,
                "logs": len(apt_logs),
            },
            sort_keys=True,
        )
    )
    return 0


def _run_history(arguments: argparse.Namespace) -> int:
    database_path = Path(arguments.database).expanduser()
    summary = summarize_history(database_path)
    print("StateMemory history summary")
    print(f"Database: {database_path}")
    print(f"Total events: {summary['total']}")
    if summary["first_occurred_at"] is not None:
        print(
            "Time range: "
            f"{summary['first_occurred_at']} -> {summary['last_occurred_at']}"
        )
    _print_counts("Observation types", summary["observation_types"])
    _print_counts("Categories", summary["categories"])
    _print_counts("Event types", summary["event_types"])
    return 0


def _run_scan(arguments: argparse.Namespace) -> int:
    config = load_config(arguments.config)
    provenance_config = provenance_config_from_mapping(config)
    database_path = Path(arguments.database or DEFAULT_DATABASE_PATH).expanduser()
    projects_root = _configured_path(
        arguments.projects_root,
        config.get("projects_root"),
        "~/Projects",
    )
    generated_root = _configured_path(
        arguments.generated_root,
        config.get("generated_root"),
        "~/Knowledge/LogicLab/Generated",
    )
    project_metadata_path = _configured_path(
        arguments.project_metadata,
        config.get("project_metadata_path"),
        str(DEFAULT_PROJECT_METADATA_PATH),
    )
    project_metadata = (
        load_project_metadata(project_metadata_path)
        if project_metadata_path.exists()
        else None
    )
    observed_at = arguments.observed_at or datetime.now().astimezone().isoformat(
        timespec="seconds"
    )
    result = run_scan(
        database_path=database_path,
        projects_root=projects_root,
        generated_root=generated_root,
        observed_at=observed_at,
        dry_run=arguments.dry_run,
        project_metadata=project_metadata,
        provenance_config=provenance_config,
    )
    bear_generated_paths = ()
    if not arguments.dry_run:
        bear_generated_paths = render_bear_views_safely(
            generated_root,
            database_path,
            observed_at=observed_at,
        )
    print(
        json.dumps(
            {
                "changes": result.changes,
                "coverage": result.coverage,
                "dry_run": result.dry_run,
                "generated_files": result.generated_files + len(bear_generated_paths),
                "project_descriptors": result.project_descriptors,
                "project_environments": result.project_environments,
                "projects": result.projects,
                "runtimes": result.runtimes,
            },
            sort_keys=True,
        )
    )
    return 0


def _run_observe(arguments: argparse.Namespace) -> int:
    config = load_config(arguments.config)
    observer_config = observer_config_from_mapping(
        config,
        database_path=arguments.database,
        projects_root=arguments.projects_root,
        generated_root=arguments.generated_root,
    )
    stop_event = threading.Event()
    previous_sigterm = None

    def request_stop(_signum, _frame) -> None:
        stop_event.set()

    try:
        previous_sigterm = signal.getsignal(signal.SIGTERM)
        signal.signal(signal.SIGTERM, request_stop)
    except ValueError:
        # Tests or embedded callers may invoke the CLI outside the main thread.
        previous_sigterm = None

    try:
        run_resident_service(observer_config, stop_event=stop_event)
    except KeyboardInterrupt:
        stop_event.set()
    finally:
        if previous_sigterm is not None:
            try:
                signal.signal(signal.SIGTERM, previous_sigterm)
            except ValueError:
                pass
    return 0


def _configured_path(
    override: Path | None,
    configured: object,
    fallback: str,
) -> Path:
    if override is not None:
        return Path(override).expanduser()
    if isinstance(configured, str) and configured.strip():
        return Path(configured).expanduser()
    return Path(fallback).expanduser()


def _print_counts(title: str, values: dict[str, int]) -> None:
    print(f"{title}:")
    if not values:
        print("  none")
        return
    for name, count in sorted(values.items()):
        print(f"  {name}: {count}")


def _offset_from_history_start(history_start: object) -> str:
    if isinstance(history_start, str):
        parsed = datetime.fromisoformat(history_start)
        offset = parsed.utcoffset()
        if offset is not None:
            total_minutes = int(offset.total_seconds() // 60)
            sign = "+" if total_minutes >= 0 else "-"
            hours, minutes = divmod(abs(total_minutes), 60)
            return f"{sign}{hours:02d}:{minutes:02d}"

    local_offset = datetime.now().astimezone().utcoffset()
    if local_offset is None:
        return "+00:00"
    total_minutes = int(local_offset.total_seconds() // 60)
    sign = "+" if total_minutes >= 0 else "-"
    hours, minutes = divmod(abs(total_minutes), 60)
    return f"{sign}{hours:02d}:{minutes:02d}"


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
