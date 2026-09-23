#!/usr/bin/env python3
"""Collect non-mutating real-workstation evidence for scan -> reconcile promotion.

The tool never runs StateMemory against the live database or generated tree. It
uses SQLite's online backup API to clone the live database into two isolated
workspaces, runs `scan` and `reconcile` from the same baseline, compares their
V1 compatibility surfaces, records V2 adapter health/timing, and captures the
currently installed scan unit as rollback evidence.

It does not stop/start/restart/enable/disable any service and does not modify
systemd state.
"""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import time
from typing import Any


SCAN_UNIT = "logiclab-statememory-scan.service"
SCAN_TIMER = "logiclab-statememory-scan.timer"
OBSERVER_UNIT = "logiclab-statememory-observer.service"


def main() -> int:
    parser = argparse.ArgumentParser(prog="statememory-reconcile-promotion-check")
    parser.add_argument(
        "--binary",
        type=Path,
        default=Path("v2/target/debug/statememoryd"),
        help="StateMemory Rust binary to exercise",
    )
    parser.add_argument(
        "--database",
        type=Path,
        default=Path("~/.local/state/logiclab/statememory/statememory.db"),
        help="live StateMemory database used only as SQLite backup source",
    )
    parser.add_argument(
        "--config",
        type=Path,
        default=Path("~/.config/logiclab/statememory/config.json"),
        help="existing StateMemory config; read only",
    )
    parser.add_argument(
        "--workspace",
        type=Path,
        help="evidence directory; default is v2/verification/reconcile-promotion-<UTC>",
    )
    parser.add_argument(
        "--observed-at",
        help="shared RFC3339 observation timestamp; defaults to current UTC",
    )
    parser.add_argument(
        "--systemctl",
        default="systemctl",
        help="systemctl executable used only for read-only user-unit inspection",
    )
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parents[2]
    binary = resolve_path(args.binary, repo_root)
    database = args.database.expanduser().resolve()
    config = args.config.expanduser().resolve()
    observed_at = args.observed_at or utc_now()
    workspace = (
        args.workspace.expanduser().resolve()
        if args.workspace
        else repo_root
        / "v2"
        / "verification"
        / f"reconcile-promotion-{compact_utc_now()}"
    )

    if not binary.is_file():
        parser.error(f"StateMemory binary does not exist: {binary}")
    if not database.is_file():
        parser.error(f"live StateMemory database does not exist: {database}")
    if args.config and not config.is_file():
        parser.error(f"StateMemory config does not exist: {config}")

    workspace.mkdir(parents=True, exist_ok=False)
    scan_root = workspace / "scan"
    reconcile_root = workspace / "reconcile"
    rollback_root = workspace / "rollback"
    scan_database = scan_root / "state" / "statememory.db"
    reconcile_database = reconcile_root / "state" / "statememory.db"
    scan_generated = scan_root / "Generated"
    reconcile_generated = reconcile_root / "Generated"

    live_before = live_database_fingerprint(database)
    backup_database(database, scan_database)
    backup_database(database, reconcile_database)

    common = [
        "--config",
        str(config),
        "--observed-at",
        observed_at,
    ]
    scan_command = [
        str(binary),
        "scan",
        "--database",
        str(scan_database),
        "--generated-root",
        str(scan_generated),
        *common,
    ]
    reconcile_command = [
        str(binary),
        "reconcile",
        "--database",
        str(reconcile_database),
        "--generated-root",
        str(reconcile_generated),
        *common,
    ]

    scan_result = run_json_command(scan_command, cwd=repo_root)
    reconcile_result = run_json_command(reconcile_command, cwd=repo_root)

    scan_v1 = scan_database.parent / "export" / "current-v1.json"
    reconcile_v1 = reconcile_database.parent / "export" / "current-v1.json"
    reconcile_v2 = reconcile_database.parent / "export" / "current-v2.json"

    v1_equal = (
        scan_v1.is_file()
        and reconcile_v1.is_file()
        and scan_v1.read_bytes() == reconcile_v1.read_bytes()
    )
    generated_comparison = compare_trees(scan_generated, reconcile_generated)

    systemd = collect_systemd_evidence(args.systemctl, rollback_root)
    live_after = live_database_fingerprint(database)

    adapters = {}
    if isinstance(reconcile_result.get("json"), dict):
        adapters = reconcile_result["json"].get("adapters") or {}

    expected_adapters = (
        "compatibility-v1",
        "core-v2",
        "developer-v2",
        "toolchain-v2",
        "context-v2",
        "local-ai-v2",
        "snapshot-v2",
    )
    adapter_statuses = {
        name: (adapters.get(name) or {}).get("status")
        for name in expected_adapters
    }
    all_adapters_healthy = all(
        adapter_statuses.get(name) == "healthy" for name in expected_adapters
    )

    context_metrics = (adapters.get("context-v2") or {}).get("metrics") or {}
    rollback_scan_unit = rollback_root / SCAN_UNIT
    scan_unit_text = (
        rollback_scan_unit.read_text(encoding="utf-8", errors="replace")
        if rollback_scan_unit.is_file()
        else ""
    )
    execstart_line = next(
        (line.strip() for line in scan_unit_text.splitlines() if line.strip().startswith("ExecStart=")),
        "",
    )
    rollback_is_scan = (
        bool(execstart_line)
        and " scan" in execstart_line
        and " reconcile" not in execstart_line
    )
    isolated_command_targets = (
        str(scan_database) in scan_result["command"]
        and str(reconcile_database) in reconcile_result["command"]
        and str(database) not in scan_result["command"]
        and str(database) not in reconcile_result["command"]
    )

    checks = {
        "scan_exit_zero": scan_result["returncode"] == 0,
        "reconcile_exit_zero": reconcile_result["returncode"] == 0,
        "v1_snapshot_equal": v1_equal,
        "generated_tree_equal": generated_comparison["equal"],
        "reconcile_overall_healthy": (
            isinstance(reconcile_result.get("json"), dict)
            and reconcile_result["json"].get("overall_status") == "healthy"
        ),
        "all_reconcile_adapters_healthy": all_adapters_healthy,
        "reconcile_v2_snapshot_exists": reconcile_v2.is_file(),
        "rollback_scan_unit_captured": rollback_scan_unit.is_file(),
        "rollback_unit_still_uses_scan": rollback_is_scan,
        "commands_target_only_isolated_databases": isolated_command_targets,
    }

    safe_to_consider_cutover = all(checks.values())

    report: dict[str, Any] = {
        "schema_version": 1,
        "authority": "evidence-only",
        "live_mutation_performed": False,
        "observed_at": observed_at,
        "binary": str(binary),
        "source_database": str(database),
        "config": str(config),
        "workspace": str(workspace),
        "scan": scan_result,
        "reconcile": reconcile_result,
        "comparison": {
            "v1_snapshot_equal": v1_equal,
            "generated_tree": generated_comparison,
            "scan_v1_sha256": sha256_file(scan_v1) if scan_v1.is_file() else None,
            "reconcile_v1_sha256": (
                sha256_file(reconcile_v1) if reconcile_v1.is_file() else None
            ),
            "reconcile_v2_sha256": (
                sha256_file(reconcile_v2) if reconcile_v2.is_file() else None
            ),
        },
        "adapter_statuses": adapter_statuses,
        "context_coverage_status": context_metrics.get("coverage_status"),
        "context_reason_code": context_metrics.get("reason_code"),
        "timing": {
            "scan_seconds": scan_result["elapsed_seconds"],
            "reconcile_seconds": reconcile_result["elapsed_seconds"],
            "reconcile_to_scan_ratio": ratio(
                reconcile_result["elapsed_seconds"], scan_result["elapsed_seconds"]
            ),
        },
        "systemd": systemd,
        "rollback_scan_execstart": execstart_line,
        "live_database_before": live_before,
        "live_database_after": live_after,
        "checks": checks,
        "safe_to_consider_cutover": safe_to_consider_cutover,
        "note": (
            "This check does not promote the timer. Runtime/cadence evidence must "
            "still be reviewed before an explicit reversible cutover."
        ),
    }

    report_path = workspace / "report.json"
    report_path.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")

    print(json.dumps(report, indent=2, sort_keys=True))
    print(f"\nEvidence: {report_path}", file=sys.stderr)
    return 0 if safe_to_consider_cutover else 1


def resolve_path(path: Path, repo_root: Path) -> Path:
    path = path.expanduser()
    if not path.is_absolute():
        path = repo_root / path
    return path.resolve()


def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds").replace("+00:00", "Z")


def compact_utc_now() -> str:
    return datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")


def backup_database(source: Path, destination: Path) -> None:
    destination.parent.mkdir(parents=True, exist_ok=True)
    source_connection = sqlite3.connect(f"file:{source}?mode=ro", uri=True)
    try:
        target_connection = sqlite3.connect(destination)
        try:
            source_connection.backup(target_connection)
        finally:
            target_connection.close()
    finally:
        source_connection.close()


def live_database_fingerprint(path: Path) -> dict[str, Any]:
    stat = path.stat()
    return {
        "path": str(path),
        "size": stat.st_size,
        "mtime_ns": stat.st_mtime_ns,
    }


def run_json_command(command: list[str], *, cwd: Path) -> dict[str, Any]:
    started = time.perf_counter()
    process = subprocess.run(
        command,
        cwd=cwd,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    elapsed = time.perf_counter() - started
    parsed = None
    parse_error = None
    if process.stdout.strip():
        try:
            parsed = json.loads(process.stdout)
        except json.JSONDecodeError as error:
            parse_error = str(error)
    return {
        "command": command,
        "returncode": process.returncode,
        "elapsed_seconds": round(elapsed, 6),
        "json": parsed,
        "json_parse_error": parse_error,
        "stderr": bounded_text(process.stderr),
    }


SEMANTIC_RECONCILE_ONLY_PATHS = {
    "Systems/AI OS Evidence.md",
}


def compare_trees(left: Path, right: Path) -> dict[str, Any]:
    left_files = tree_hashes(left)
    right_files = tree_hashes(right)
    all_names = sorted(set(left_files) | set(right_files))
    differences = []
    for name in all_names:
        a = left_files.get(name)
        b = right_files.get(name)
        if a != b:
            differences.append({"path": name, "scan_sha256": a, "reconcile_sha256": b})
            if len(differences) >= 50:
                break
    return {
        "equal": not differences and len(left_files) == len(right_files),
        "scan_files": len(left_files),
        "reconcile_files": len(right_files),
        "ignored_reconcile_only_semantic_paths": sorted(SEMANTIC_RECONCILE_ONLY_PATHS),
        "differences": differences,
    }


def tree_hashes(root: Path) -> dict[str, str]:
    if not root.is_dir():
        return {}
    result = {}
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        if relative in SEMANTIC_RECONCILE_ONLY_PATHS:
            continue
        payload = path.read_bytes()
        if path.suffix == ".md":
            payload = strip_statememory_semantic_frontmatter(payload)
        result[relative] = hashlib.sha256(payload).hexdigest()
    return result


def strip_statememory_semantic_frontmatter(data: bytes) -> bytes:
    marker = b"---\n"
    if not data.startswith(marker):
        return data
    closing = data.find(b"\n---\n", len(marker))
    if closing < 0:
        return data
    header = data[len(marker):closing].splitlines()
    if b'sm_schema: "statememory.obsidian.v1"' not in header:
        return data
    if b"sm_generated: true" not in header:
        return data
    return data[closing + 5:]


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def collect_systemd_evidence(systemctl: str, rollback_root: Path) -> dict[str, Any]:
    rollback_root.mkdir(parents=True, exist_ok=True)
    evidence: dict[str, Any] = {}
    for unit in (OBSERVER_UNIT, SCAN_UNIT, SCAN_TIMER):
        item: dict[str, Any] = {}
        for prop in ("LoadState", "ActiveState", "SubState", "UnitFileState", "FragmentPath"):
            item[prop] = systemctl_property(systemctl, unit, prop)
        cat = run_text([systemctl, "--user", "cat", unit])
        item["cat_returncode"] = cat["returncode"]
        item["cat"] = cat["stdout"]
        item["cat_stderr"] = cat["stderr"]

        fragment = item.get("FragmentPath")
        if isinstance(fragment, str) and fragment:
            fragment_path = Path(fragment)
            if fragment_path.is_file():
                destination = rollback_root / unit
                shutil.copy2(fragment_path, destination)
                item["rollback_copy"] = str(destination)
                item["rollback_sha256"] = sha256_file(destination)
        evidence[unit] = item
    return evidence


def systemctl_property(systemctl: str, unit: str, prop: str) -> str | None:
    result = run_text([systemctl, "--user", "show", unit, f"--property={prop}", "--value"])
    if result["returncode"] != 0:
        return None
    value = result["stdout"].strip()
    return value or None


def run_text(command: list[str]) -> dict[str, Any]:
    process = subprocess.run(
        command,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    return {
        "returncode": process.returncode,
        "stdout": bounded_text(process.stdout, limit=64_000),
        "stderr": bounded_text(process.stderr, limit=16_000),
    }


def bounded_text(value: str, *, limit: int = 16_000) -> str:
    if len(value) <= limit:
        return value
    return value[:limit] + f"\n...[truncated {len(value) - limit} characters]"


def ratio(numerator: float, denominator: float) -> float | None:
    if denominator <= 0:
        return None
    return round(numerator / denominator, 4)


if __name__ == "__main__":
    raise SystemExit(main())
