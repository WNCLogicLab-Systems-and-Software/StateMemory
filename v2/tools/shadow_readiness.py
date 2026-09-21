#!/usr/bin/env python3
"""Evaluate one StateMemory shadow campaign against explicit acceptance criteria."""

from __future__ import annotations

import argparse
from datetime import datetime
import json
from pathlib import Path
import sys
from typing import Any


def main() -> int:
    parser = argparse.ArgumentParser(prog="statememory-v2-shadow-readiness")
    parser.add_argument("--campaign-workspace", type=Path, required=True)
    parser.add_argument("--min-runs", type=int, required=True)
    parser.add_argument("--min-span-seconds", type=int, required=True)
    args = parser.parse_args()

    if args.min_runs < 1:
        parser.error("--min-runs must be at least 1")
    if args.min_span_seconds < 0:
        parser.error("--min-span-seconds cannot be negative")

    workspace = args.campaign_workspace.expanduser().resolve()
    summary_path = workspace / "summary.json"
    ledger_path = workspace / "campaign.jsonl"
    if not summary_path.is_file():
        print(json.dumps({"ready": False, "reason": "summary-missing"}, sort_keys=True))
        return 2
    if not ledger_path.is_file():
        print(json.dumps({"ready": False, "reason": "ledger-missing"}, sort_keys=True))
        return 2

    try:
        summary = json.loads(summary_path.read_text(encoding="utf-8"))
        records = [
            json.loads(line)
            for line in ledger_path.read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]
    except (OSError, json.JSONDecodeError) as error:
        print(
            json.dumps(
                {"ready": False, "reason": "campaign-unreadable", "error": str(error)},
                sort_keys=True,
            )
        )
        return 2

    validation = validate_campaign(summary, records)
    if validation is not None:
        print(json.dumps({"ready": False, "reason": validation}, sort_keys=True))
        return 2

    completed_runs = int(summary["completed_runs"])
    equal_runs = int(summary["equal_runs"])
    mismatch_runs = int(summary["mismatch_runs"])
    error_runs = int(summary["error_runs"])
    span_seconds = int(summary["span_seconds"])
    interrupted = bool(summary["interrupted"])

    checks = {
        "minimum_runs": completed_runs >= args.min_runs,
        "minimum_span": span_seconds >= args.min_span_seconds,
        "all_completed_runs_equal": equal_runs == completed_runs and completed_runs > 0,
        "zero_mismatches": mismatch_runs == 0,
        "zero_errors": error_runs == 0,
        "not_interrupted": not interrupted,
    }
    ready = all(checks.values())

    result = {
        "schema_version": 1,
        "authority": "comparison-only",
        "ready": ready,
        "criteria": {
            "min_runs": args.min_runs,
            "min_span_seconds": args.min_span_seconds,
        },
        "observed": {
            "completed_runs": completed_runs,
            "equal_runs": equal_runs,
            "mismatch_runs": mismatch_runs,
            "error_runs": error_runs,
            "span_seconds": span_seconds,
            "first_observed_at": summary.get("first_observed_at"),
            "last_observed_at": summary.get("last_observed_at"),
            "interrupted": interrupted,
        },
        "checks": checks,
    }
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0 if ready else 1


def validate_campaign(summary: Any, records: Any) -> str | None:
    if not isinstance(summary, dict):
        return "summary-not-object"
    if not isinstance(records, list) or not all(isinstance(record, dict) for record in records):
        return "ledger-not-record-list"

    required = {
        "schema_version",
        "authority",
        "completed_runs",
        "equal_runs",
        "mismatch_runs",
        "error_runs",
        "interrupted",
        "span_seconds",
    }
    if not required.issubset(summary):
        return "summary-missing-fields"
    if summary.get("schema_version") != 1:
        return "summary-schema-unsupported"
    if summary.get("authority") != "comparison-only":
        return "summary-authority-invalid"

    try:
        completed = int(summary["completed_runs"])
        equal = int(summary["equal_runs"])
        mismatch = int(summary["mismatch_runs"])
        errors = int(summary["error_runs"])
        span = int(summary["span_seconds"])
    except (TypeError, ValueError):
        return "summary-count-invalid"

    if min(completed, equal, mismatch, errors, span) < 0:
        return "summary-count-negative"
    if completed != len(records):
        return "ledger-count-mismatch"
    if equal + mismatch + errors != completed:
        return "summary-result-count-mismatch"

    expected_runs = list(range(1, completed + 1))
    actual_runs = [record.get("run") for record in records]
    if actual_runs != expected_runs:
        return "ledger-run-sequence-invalid"

    for record in records:
        if record.get("schema_version") != 1:
            return "ledger-schema-unsupported"
        if not isinstance(record.get("observed_at"), str):
            return "ledger-observed-at-invalid"
        if record.get("exit_code") not in (0, 1, 2):
            return "ledger-exit-code-invalid"

    first = summary.get("first_observed_at")
    last = summary.get("last_observed_at")
    if completed == 0:
        if first is not None or last is not None or span != 0:
            return "empty-summary-time-invalid"
        return None

    if first != records[0].get("observed_at") or last != records[-1].get("observed_at"):
        return "summary-time-boundary-mismatch"
    calculated_span = timestamp_span_seconds(first, last)
    if calculated_span != span:
        return "summary-span-mismatch"
    return None


def timestamp_span_seconds(first: str | None, last: str | None) -> int:
    if not first or not last:
        return 0
    try:
        left = datetime.fromisoformat(first.replace("Z", "+00:00"))
        right = datetime.fromisoformat(last.replace("Z", "+00:00"))
    except ValueError:
        return -1
    return max(0, int((right - left).total_seconds()))


if __name__ == "__main__":
    raise SystemExit(main())
