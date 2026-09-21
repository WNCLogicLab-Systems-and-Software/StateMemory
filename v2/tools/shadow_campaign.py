#!/usr/bin/env python3
"""Run repeated Python V1 ↔ Rust V2 shadow comparisons and retain evidence.

This tool never switches the active StateMemory service. Each comparison writes
into an isolated run directory beneath the requested workspace and records only
comparison metadata plus the existing shadow_compare JSON report.
"""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import subprocess
import sys
import time
from typing import Any


SCHEMA_VERSION = 1


def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds").replace("+00:00", "Z")


def safe_stamp(value: str) -> str:
    return value.replace(":", "").replace("-", "").replace("+", "").replace("Z", "Z")


def main() -> int:
    parser = argparse.ArgumentParser(prog="statememory-v2-shadow-campaign")
    parser.add_argument("--v2-binary", type=Path, required=True)
    parser.add_argument("--projects-root", type=Path, default=Path("~/Projects"))
    parser.add_argument("--config", type=Path)
    parser.add_argument("--python", default=sys.executable)
    parser.add_argument("--workspace", type=Path, required=True)
    parser.add_argument("--runs", type=int, default=1)
    parser.add_argument("--interval-seconds", type=float, default=0.0)
    parser.add_argument("--max-diffs", type=int, default=50)
    parser.add_argument("--resume", action="store_true")
    args = parser.parse_args()

    if args.runs < 1:
        parser.error("--runs must be at least 1")
    if args.interval_seconds < 0:
        parser.error("--interval-seconds cannot be negative")
    if args.max_diffs < 1:
        parser.error("--max-diffs must be at least 1")

    repo_root = Path(__file__).resolve().parents[2]
    compare_tool = repo_root / "v2" / "tools" / "shadow_compare.py"
    v2_binary = args.v2_binary.expanduser().resolve()
    projects_root = args.projects_root.expanduser().resolve()
    config = args.config.expanduser().resolve() if args.config else None
    workspace = args.workspace.expanduser().resolve()

    if not compare_tool.is_file():
        parser.error(f"shadow compare tool does not exist: {compare_tool}")
    if not v2_binary.is_file():
        parser.error(f"V2 binary does not exist: {v2_binary}")
    if not projects_root.is_dir():
        parser.error(f"projects root does not exist: {projects_root}")
    if config is not None and not config.is_file():
        parser.error(f"config does not exist: {config}")

    workspace.mkdir(parents=True, exist_ok=True)
    runs_root = workspace / "runs"
    ledger_path = workspace / "campaign.jsonl"
    summary_path = workspace / "summary.json"

    records = load_existing_records(ledger_path)
    if records and not args.resume:
        parser.error(
            "campaign workspace already contains evidence; use --resume or choose a new workspace"
        )
    if not records and args.resume:
        parser.error("--resume requires an existing campaign.jsonl")
    if not records and any(workspace.iterdir()):
        parser.error("new campaign workspace must be empty")
    validate_existing_records(records, parser)

    runs_root.mkdir(parents=True, exist_ok=True)
    starting_index = len(records) + 1
    final_index = len(records) + args.runs
    interrupted = False

    try:
        for index in range(starting_index, final_index + 1):
            observed_at = utc_now()
            run_name = f"{index:04d}-{safe_stamp(observed_at)}"
            run_workspace = runs_root / run_name
            command = [
                args.python,
                str(compare_tool),
                "--v2-binary",
                str(v2_binary),
                "--projects-root",
                str(projects_root),
                "--python",
                args.python,
                "--observed-at",
                observed_at,
                "--max-diffs",
                str(args.max_diffs),
                "--workspace",
                str(run_workspace),
            ]
            if config is not None:
                command.extend(["--config", str(config)])

            started_at = utc_now()
            process = subprocess.run(
                command,
                cwd=repo_root,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
            )
            finished_at = utc_now()

            report = parse_report(process.stdout)
            record = {
                "schema_version": SCHEMA_VERSION,
                "run": index,
                "observed_at": observed_at,
                "started_at": started_at,
                "finished_at": finished_at,
                "exit_code": process.returncode,
                "equal": bool(report.get("equal")) if report else False,
                "reason": report.get("reason") if report else "report-unavailable",
                "differences": len(report.get("differences", [])) if report else None,
                "workspace": str(run_workspace.relative_to(workspace)),
            }
            records.append(record)
            append_jsonl(ledger_path, record)

            run_report_path = run_workspace / "comparison-report.json"
            run_report_path.parent.mkdir(parents=True, exist_ok=True)
            if report is not None:
                write_json(run_report_path, report)
            else:
                write_json(
                    run_report_path,
                    {
                        "schema_version": SCHEMA_VERSION,
                        "equal": False,
                        "reason": "report-unavailable",
                        "stdout_tail": process.stdout[-4000:],
                        "stderr_tail": process.stderr[-4000:],
                        "exit_code": process.returncode,
                    },
                )

            print(
                json.dumps(
                    {
                        "run": index,
                        "equal": record["equal"],
                        "exit_code": process.returncode,
                        "differences": record["differences"],
                        "workspace": record["workspace"],
                    },
                    sort_keys=True,
                ),
                flush=True,
            )

            if index < final_index and args.interval_seconds:
                time.sleep(args.interval_seconds)
    except KeyboardInterrupt:
        interrupted = True
    finally:
        summary = campaign_summary(
            records,
            requested_runs=final_index,
            interrupted=interrupted,
        )
        write_json(summary_path, summary)
        print(json.dumps(summary, indent=2, sort_keys=True))

    if interrupted:
        return 130
    if summary["error_runs"]:
        return 2
    if summary["mismatch_runs"]:
        return 1
    return 0


def load_existing_records(path: Path) -> list[dict[str, Any]]:
    if not path.is_file():
        return []
    records: list[dict[str, Any]] = []
    for line_number, line in enumerate(
        path.read_text(encoding="utf-8").splitlines(),
        start=1,
    ):
        if not line.strip():
            continue
        try:
            value = json.loads(line)
        except json.JSONDecodeError as error:
            raise SystemExit(
                f"invalid campaign ledger JSON at line {line_number}: {error}"
            ) from error
        if not isinstance(value, dict):
            raise SystemExit(
                f"invalid campaign ledger record at line {line_number}"
            )
        records.append(value)
    return records


def validate_existing_records(
    records: list[dict[str, Any]],
    parser: argparse.ArgumentParser,
) -> None:
    expected = list(range(1, len(records) + 1))
    actual = [record.get("run") for record in records]
    if actual != expected:
        parser.error("existing campaign ledger has an invalid run sequence")
    for record in records:
        if record.get("schema_version") != SCHEMA_VERSION:
            parser.error("existing campaign ledger uses an unsupported schema")
        if record.get("exit_code") not in (0, 1, 2):
            parser.error("existing campaign ledger contains an invalid exit code")


def parse_report(stdout: str) -> dict[str, Any] | None:
    text = stdout.strip()
    if not text:
        return None
    try:
        value = json.loads(text)
    except json.JSONDecodeError:
        return None
    return value if isinstance(value, dict) else None


def append_jsonl(path: Path, value: dict[str, Any]) -> None:
    with path.open("a", encoding="utf-8") as handle:
        handle.write(json.dumps(value, sort_keys=True, separators=(",", ":")))
        handle.write("\n")


def write_json(path: Path, value: dict[str, Any]) -> None:
    temporary = path.with_suffix(path.suffix + ".tmp")
    temporary.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    temporary.replace(path)


def campaign_summary(
    records: list[dict[str, Any]],
    *,
    requested_runs: int,
    interrupted: bool,
) -> dict[str, Any]:
    equal_runs = sum(
        1
        for record in records
        if record.get("exit_code") == 0 and record.get("equal") is True
    )
    mismatch_runs = sum(1 for record in records if record.get("exit_code") == 1)
    error_runs = sum(
        1
        for record in records
        if record.get("exit_code") not in (0, 1)
    )

    first_observed_at = records[0]["observed_at"] if records else None
    last_observed_at = records[-1]["observed_at"] if records else None
    span_seconds = timestamp_span_seconds(first_observed_at, last_observed_at)

    return {
        "schema_version": SCHEMA_VERSION,
        "authority": "comparison-only",
        "requested_runs": requested_runs,
        "completed_runs": len(records),
        "equal_runs": equal_runs,
        "mismatch_runs": mismatch_runs,
        "error_runs": error_runs,
        "all_equal": bool(records)
        and equal_runs == len(records)
        and mismatch_runs == 0
        and error_runs == 0,
        "interrupted": interrupted,
        "first_observed_at": first_observed_at,
        "last_observed_at": last_observed_at,
        "span_seconds": span_seconds,
    }


def timestamp_span_seconds(first: str | None, last: str | None) -> int:
    if not first or not last:
        return 0
    try:
        left = datetime.fromisoformat(first.replace("Z", "+00:00"))
        right = datetime.fromisoformat(last.replace("Z", "+00:00"))
    except ValueError:
        return 0
    return max(0, int((right - left).total_seconds()))


if __name__ == "__main__":
    raise SystemExit(main())
