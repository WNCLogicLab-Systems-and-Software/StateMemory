#!/usr/bin/env python3
"""Run Python StateMemory V1 and Rust StateMemory V2 side by side.

The comparison is intentionally read-only with respect to the observed project tree.
Each implementation receives a separate temporary database/generated root so the
active StateMemory installation is never touched.
"""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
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
    effective_config = config
    if effective_config is None:
        effective_config = workspace / "shadow-config.json"
        effective_config.write_text(
            json.dumps(
                {
                    "profiles": ["core", "developer", "ai"],
                    "first_run_notice_acknowledged": True,
                    "consented_profiles": ["core", "developer", "ai"],
                    "project_metadata_path": str(workspace / "missing-projects.json"),
                },
                sort_keys=True,
            ),
            encoding="utf-8",
        )

    v1_command.extend(["--config", str(effective_config)])
    v2_command.extend(["--config", str(effective_config)])

    environment = os.environ.copy()
    existing_pythonpath = environment.get("PYTHONPATH", "")
    source_root = str(repo_root / "src")
    environment["PYTHONPATH"] = (
        source_root
        if not existing_pythonpath
        else source_root + os.pathsep + existing_pythonpath
    )

    v1, v2, timing = run_commands_concurrently(
        v1_command,
        v2_command,
        cwd=repo_root,
        env=environment,
    )

    report: dict[str, Any] = {
        "observed_at": observed_at,
        "projects_root": str(projects_root),
        "comparison_mode": "concurrent",
        "timing": timing,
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
    snapshot_differences: list[dict[str, Any]] = []
    compare_values(
        v1_snapshot,
        v2_snapshot,
        path="$",
        differences=snapshot_differences,
        limit=max_diffs,
    )

    remaining = max(0, max_diffs - len(snapshot_differences))
    presentation_differences = compare_generated_trees(
        v1_generated,
        v2_generated,
        limit=remaining,
    )
    differences = [
        {"surface": "snapshot", **difference}
        for difference in snapshot_differences
    ] + [
        {"surface": "presentation", **difference}
        for difference in presentation_differences
    ]

    report["snapshot_equal"] = not snapshot_differences
    report["presentation_equal"] = not presentation_differences
    report["equal"] = not differences
    report["differences"] = differences
    report["v1_revision"] = v1_snapshot.get("revision")
    report["v2_revision"] = v2_snapshot.get("revision")
    report["v1_snapshot_id"] = v1_snapshot.get("snapshot_id")
    report["v2_snapshot_id"] = v2_snapshot.get("snapshot_id")
    report["v1_generated_files"] = count_generated_markdown(v1_generated)
    report["v2_generated_files"] = count_generated_markdown(v2_generated)
    print(json.dumps(report, indent=2, sort_keys=True))
    return 0 if not differences else 1


def compare_generated_trees(
    left_root: Path,
    right_root: Path,
    *,
    limit: int,
) -> list[dict[str, Any]]:
    if limit <= 0:
        return []

    left_files = generated_markdown_files(left_root)
    right_files = generated_markdown_files(right_root)
    differences: list[dict[str, Any]] = []
    keys = sorted(set(left_files) | set(right_files))

    for relative in keys:
        if len(differences) >= limit:
            break
        left = left_files.get(relative)
        right = right_files.get(relative)
        path = f"Generated/{relative.as_posix()}"

        if left is None:
            if relative.as_posix() in ("Start Here.md", "Computer Map.canvas"):
                continue
            differences.append({"path": path, "kind": "missing-v1"})
            continue
        if right is None:
            differences.append({"path": path, "kind": "missing-v2"})
            continue

        left_bytes = left.read_bytes()
        right_bytes = right.read_bytes()
        normalized_right = normalize_v2_generated(right_bytes)
        if left_bytes == normalized_right:
            continue

        differences.append(
            {
                "path": path,
                "kind": "content",
                "v1_sha256": hashlib.sha256(left_bytes).hexdigest(),
                "v2_sha256": hashlib.sha256(right_bytes).hexdigest(),
                "first_different_line": first_different_line(left_bytes, normalized_right),
            }
        )

    return differences


def generated_markdown_files(root: Path) -> dict[Path, Path]:
    if not root.is_dir():
        return {}
    return {
        path.relative_to(root): path
        for path in sorted(root.rglob("*.md"))
        if path.is_file()
    }


def count_generated_markdown(root: Path) -> int:
    return len(generated_markdown_files(root))



def strip_statememory_semantic_frontmatter(data: bytes) -> bytes:
    marker = b'---\n'
    if not data.startswith(marker):
        return data
    closing = data.find(b'\n---\n', len(marker))
    if closing < 0:
        return data
    header = data[len(marker):closing].splitlines()
    if b'sm_schema: "statememory.obsidian.v1"' not in header:
        return data
    if b"sm_generated: true" not in header:
        return data
    return data[closing + 5 :]
 
 
def normalize_v2_generated(data: bytes) -> bytes:
    data = strip_statememory_semantic_frontmatter(data)
    text = data.decode("utf-8", errors="replace")
    if "> [[Generated/Projects/Dashboard|View all " in text:
        lines = text.splitlines()
        filtered = []
        for line in lines:
            if line.startswith("> [[Generated/Projects/Dashboard|View all ") and line.endswith("projects in Projects Dashboard →]]"):
                continue
            filtered.append(line)
        res = []
        for line in filtered:
            if line == "" and res and res[-1] == "":
                continue
            res.append(line)
        return "\n".join(res).encode("utf-8") + (b"\n" if data.endswith(b"\n") else b"")
    return data

def first_different_line(left: bytes, right: bytes) -> int | None:
    left_lines = left.decode("utf-8", errors="replace").splitlines()
    right_lines = right.decode("utf-8", errors="replace").splitlines()
    for index, (left_line, right_line) in enumerate(
        zip(left_lines, right_lines),
        start=1,
    ):
        if left_line != right_line:
            return index
    if len(left_lines) != len(right_lines):
        return min(len(left_lines), len(right_lines)) + 1
    return None


def run_commands_concurrently(
    v1_command: list[str],
    v2_command: list[str],
    *,
    cwd: Path,
    env: dict[str, str],
) -> tuple[
    subprocess.CompletedProcess[str],
    subprocess.CompletedProcess[str],
    dict[str, Any],
]:
    results: dict[str, subprocess.CompletedProcess[str]] = {}
    started = time.monotonic()
    wall_started = datetime.now(timezone.utc)

    def worker(name: str, command: list[str]) -> None:
        results[name] = run_command(command, cwd=cwd, env=env)

    v1_thread = threading.Thread(target=worker, args=("v1", v1_command), daemon=True)
    v2_thread = threading.Thread(target=worker, args=("v2", v2_command), daemon=True)
    v1_thread.start()
    v2_thread.start()
    v1_thread.join()
    v2_thread.join()

    finished = time.monotonic()
    wall_finished = datetime.now(timezone.utc)
    return (
        results["v1"],
        results["v2"],
        {
            "started_at": wall_started.isoformat(timespec="milliseconds").replace("+00:00", "Z"),
            "finished_at": wall_finished.isoformat(timespec="milliseconds").replace("+00:00", "Z"),
            "elapsed_seconds": round(finished - started, 3),
        },
    )


def run_command(
    command: list[str],
    *,
    cwd: Path,
    env: dict[str, str],
) -> subprocess.CompletedProcess[str]:
    try:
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
    except subprocess.TimeoutExpired as error:
        stdout = error.stdout if isinstance(error.stdout, str) else ""
        stderr = error.stderr if isinstance(error.stderr, str) else ""
        return subprocess.CompletedProcess(
            command,
            124,
            stdout,
            (stderr + "\nshadow command timed out").strip(),
        )
    except OSError as error:
        return subprocess.CompletedProcess(
            command,
            127,
            "",
            f"shadow command launch failed: {error}",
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
