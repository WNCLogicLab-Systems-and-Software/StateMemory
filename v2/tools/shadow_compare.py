#!/usr/bin/env python3
"""Run Python StateMemory V1 and Rust StateMemory V2 side by side.

The comparison is intentionally read-only with respect to the observed project tree.
Each implementation receives a separate temporary database/generated root so the
active StateMemory installation is never touched.
"""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from typing import Any


def main() -> int:
    parser = argparse.ArgumentParser(prog="statememory-v2-shadow-compare")
    parser.add_argument("--v2-binary", type=Path, required=True)
    parser.add_argument("--projects-root", type=Path, default=Path("~/Projects"))
    parser.add_argument("--config", type=Path)
    parser.add_argument("--python", default=sys.executable)
    parser.add_argument("--observed-at")
    parser.add_argument("--max-diffs", type=int, default=50)
    parser.add_argument("--workspace", type=Path)
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parents[2]
    v2_binary = args.v2_binary.expanduser().resolve()
    projects_root = args.projects_root.expanduser().resolve()
    config = args.config.expanduser().resolve() if args.config else None
    observed_at = args.observed_at or datetime.now(timezone.utc).isoformat(
        timespec="seconds"
    ).replace("+00:00", "Z")

    if not v2_binary.is_file():
        parser.error(f"V2 binary does not exist: {v2_binary}")
    if not projects_root.is_dir():
        parser.error(f"projects root does not exist: {projects_root}")
    if args.max_diffs < 1:
        parser.error("--max-diffs must be at least 1")

    if args.workspace:
        workspace = args.workspace.expanduser().resolve()
        workspace.mkdir(parents=True, exist_ok=True)
        return run_comparison(
            repo_root=repo_root,
            workspace=workspace,
            python=args.python,
            v2_binary=v2_binary,
            projects_root=projects_root,
            config=config,
            observed_at=observed_at,
            max_diffs=args.max_diffs,
        )

    with tempfile.TemporaryDirectory(prefix="statememory-v2-shadow-") as temporary:
        return run_comparison(
            repo_root=repo_root,
            workspace=Path(temporary),
            python=args.python,
            v2_binary=v2_binary,
            projects_root=projects_root,
            config=config,
            observed_at=observed_at,
            max_diffs=args.max_diffs,
        )


def run_comparison(
    *,
    repo_root: Path,
    workspace: Path,
    python: str,
    v2_binary: Path,
    projects_root: Path,
    config: Path | None,
    observed_at: str,
    max_diffs: int,
) -> int:
    v1_root = workspace / "v1"
    v2_root = workspace / "v2"
    v1_database = v1_root / "state" / "statememory.db"
    v2_database = v2_root / "state" / "statememory.db"
    v1_generated = v1_root / "Generated"
    v2_generated = v2_root / "Generated"

    v1_command = [
        python,
        "-m",
        "statememory.cli",
        "scan",
        "--database",
        str(v1_database),
        "--projects-root",
        str(projects_root),
        "--generated-root",
        str(v1_generated),
        "--observed-at",
        observed_at,
    ]
    v2_command = [
        str(v2_binary),
        "scan",
        "--database",
        str(v2_database),
        "--projects-root",
        str(projects_root),
        "--generated-root",
        str(v2_generated),
        "--observed-at",
        observed_at,
    ]
    if config is not None:
        v1_command.extend(["--config", str(config)])
        v2_command.extend(["--config", str(config)])

    environment = os.environ.copy()
    existing_pythonpath = environment.get("PYTHONPATH", "")
    source_root = str(repo_root / "src")
    environment["PYTHONPATH"] = (
        source_root
        if not existing_pythonpath
        else source_root + os.pathsep + existing_pythonpath
    )

    v1 = run_command(v1_command, cwd=repo_root, env=environment)
    v2 = run_command(v2_command, cwd=repo_root, env=environment)

    report: dict[str, Any] = {
        "observed_at": observed_at,
        "projects_root": str(projects_root),
        "v1": process_summary(v1),
        "v2": process_summary(v2),
        "equal": False,
        "differences": [],
    }

    if v1.returncode != 0 or v2.returncode != 0:
        report["reason"] = "implementation-exit-failure"
        print(json.dumps(report, indent=2, sort_keys=True))
        return 2

    v1_snapshot_path = v1_database.parent / "export" / "current-v1.json"
    v2_snapshot_path = v2_database.parent / "export" / "current-v1.json"
    if not v1_snapshot_path.is_file() or not v2_snapshot_path.is_file():
        report["reason"] = "snapshot-missing"
        report["v1_snapshot_exists"] = v1_snapshot_path.is_file()
        report["v2_snapshot_exists"] = v2_snapshot_path.is_file()
        print(json.dumps(report, indent=2, sort_keys=True))
        return 2

    v1_snapshot = json.loads(v1_snapshot_path.read_text(encoding="utf-8"))
    v2_snapshot = json.loads(v2_snapshot_path.read_text(encoding="utf-8"))
    differences: list[dict[str, Any]] = []
    compare_values(
        v1_snapshot,
        v2_snapshot,
        path="$",
        differences=differences,
        limit=max_diffs,
    )

    report["equal"] = not differences
    report["differences"] = differences
    report["v1_revision"] = v1_snapshot.get("revision")
    report["v2_revision"] = v2_snapshot.get("revision")
    report["v1_snapshot_id"] = v1_snapshot.get("snapshot_id")
    report["v2_snapshot_id"] = v2_snapshot.get("snapshot_id")
    print(json.dumps(report, indent=2, sort_keys=True))
    return 0 if not differences else 1


def run_command(
    command: list[str],
    *,
    cwd: Path,
    env: dict[str, str],
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        command,
        cwd=cwd,
        env=env,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
        timeout=120,
    )


def process_summary(process: subprocess.CompletedProcess[str]) -> dict[str, Any]:
    return {
        "returncode": process.returncode,
        "stdout": process.stdout.strip()[-4000:],
        "stderr": process.stderr.strip()[-4000:],
    }


def compare_values(
    left: Any,
    right: Any,
    *,
    path: str,
    differences: list[dict[str, Any]],
    limit: int,
) -> None:
    if len(differences) >= limit:
        return

    if type(left) is not type(right):
        differences.append(
            {
                "path": path,
                "kind": "type",
                "v1": type(left).__name__,
                "v2": type(right).__name__,
            }
        )
        return

    if isinstance(left, dict):
        keys = sorted(set(left) | set(right))
        for key in keys:
            if len(differences) >= limit:
                return
            child = f"{path}.{key}"
            if key not in left:
                differences.append(
                    {"path": child, "kind": "missing-v1", "v2": right[key]}
                )
            elif key not in right:
                differences.append(
                    {"path": child, "kind": "missing-v2", "v1": left[key]}
                )
            else:
                compare_values(
                    left[key],
                    right[key],
                    path=child,
                    differences=differences,
                    limit=limit,
                )
        return

    if isinstance(left, list):
        if len(left) != len(right):
            differences.append(
                {
                    "path": path,
                    "kind": "length",
                    "v1": len(left),
                    "v2": len(right),
                }
            )
        for index, (left_item, right_item) in enumerate(zip(left, right)):
            if len(differences) >= limit:
                return
            compare_values(
                left_item,
                right_item,
                path=f"{path}[{index}]",
                differences=differences,
                limit=limit,
            )
        return

    if left != right:
        differences.append(
            {
                "path": path,
                "kind": "value",
                "v1": left,
                "v2": right,
            }
        )


if __name__ == "__main__":
    raise SystemExit(main())
