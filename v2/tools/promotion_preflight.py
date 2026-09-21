#!/usr/bin/env python3
"""Read-only StateMemory V2 promotion preflight.

The preflight inspects promotion prerequisites and rollback evidence. It never
installs units or invokes systemctl mutation verbs.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from typing import Any


UNIT_NAMES = (
    "logiclab-statememory-observer.service",
    "logiclab-statememory-scan.service",
    "logiclab-statememory-scan.timer",
)
FORBIDDEN_SYSTEMCTL_VERBS = {
    "enable",
    "disable",
    "start",
    "stop",
    "restart",
    "try-restart",
    "reload",
    "daemon-reload",
    "mask",
    "unmask",
}


def main() -> int:
    parser = argparse.ArgumentParser(prog="statememory-v2-promotion-preflight")
    parser.add_argument("--v2-binary", type=Path, required=True)
    parser.add_argument("--campaign-workspace", type=Path, required=True)
    parser.add_argument("--min-runs", type=int, required=True)
    parser.add_argument("--min-span-seconds", type=int, required=True)
    parser.add_argument(
        "--database",
        type=Path,
        default=Path("~/.local/state/logiclab/statememory/statememory.db"),
    )
    parser.add_argument(
        "--unit-dir",
        type=Path,
        default=Path("~/.config/systemd/user"),
    )
    parser.add_argument(
        "--deployment-binary",
        type=Path,
        default=Path("~/.local/libexec/logiclab-statememory/statememoryd"),
    )
    parser.add_argument("--systemctl")
    parser.add_argument("--evidence-out", type=Path)
    args = parser.parse_args()

    if args.min_runs < 1:
        parser.error("--min-runs must be at least 1")
    if args.min_span_seconds < 0:
        parser.error("--min-span-seconds cannot be negative")

    repo_root = Path(__file__).resolve().parents[2]
    readiness_tool = repo_root / "v2" / "tools" / "shadow_readiness.py"
    binary = args.v2_binary.expanduser().resolve()
    campaign = args.campaign_workspace.expanduser().resolve()
    database = args.database.expanduser().resolve()
    snapshot = database.parent / "export" / "current-v1.json"
    unit_dir = args.unit_dir.expanduser().resolve()
    deployment_binary = args.deployment_binary.expanduser().resolve()

    systemctl = args.systemctl or shutil.which("systemctl")

    readiness_process = subprocess.run(
        [
            sys.executable,
            str(readiness_tool),
            "--campaign-workspace",
            str(campaign),
            "--min-runs",
            str(args.min_runs),
            "--min-span-seconds",
            str(args.min_span_seconds),
        ],
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    readiness = parse_json_object(readiness_process.stdout)

    units = {
        name: inspect_unit(unit_dir / name)
        for name in UNIT_NAMES
    }
    service_state = {
        name: inspect_systemctl(systemctl, name)
        for name in UNIT_NAMES
    }

    systemd_preview = preview_rust_units(binary, deployment_binary, unit_dir)

    checks = {
        "shadow_ready": bool(readiness and readiness.get("ready") is True),
        "v2_binary_executable": binary.is_file() and os.access(binary, os.X_OK),
        "database_present": database.is_file() and os.access(database, os.R_OK),
        "current_snapshot_present": snapshot.is_file() and os.access(snapshot, os.R_OK),
        "rollback_unit_hashes_available": all(
            unit["exists"] and bool(unit.get("sha256"))
            for unit in units.values()
        ),
        "live_unit_dir_writable": unit_dir.is_dir()
        and os.access(unit_dir, os.W_OK | os.X_OK),
        "deployment_path_writable": parent_path_writable(deployment_binary),
        "systemctl_available": bool(systemctl),
        "systemctl_state_readable": all(
            state.get("available") is True
            and state.get("active", {}).get("ok") is True
            and state.get("enabled", {}).get("ok") is True
            for state in service_state.values()
        ),
        "rust_unit_preview_safe": bool(
            systemd_preview
            and systemd_preview.get("ok") is True
            and systemd_preview.get("enabled") is False
            and systemd_preview.get("started") is False
            and len(systemd_preview.get("files", [])) == 3
        ),
    }
    preflight_passed = all(checks.values())

    report: dict[str, Any] = {
        "schema_version": 1,
        "authority": "read-only-preflight",
        "preflight_passed": preflight_passed,
        "criteria": {
            "min_runs": args.min_runs,
            "min_span_seconds": args.min_span_seconds,
        },
        "checks": checks,
        "shadow_readiness": readiness,
        "durable_state": {
            "database_exists": database.is_file(),
            "snapshot_exists": snapshot.is_file(),
        },
        "current_units": units,
        "current_service_state": service_state,
        "deployment_binary": str(deployment_binary),
        "rust_unit_preview": systemd_preview,
        "mutation_performed": False,
    }

    serialized = json.dumps(report, indent=2, sort_keys=True) + "\n"
    print(serialized, end="")
    if args.evidence_out is not None:
        output = args.evidence_out.expanduser().resolve()
        output.parent.mkdir(parents=True, exist_ok=True)
        temporary = output.with_suffix(output.suffix + ".tmp")
        temporary.write_text(serialized, encoding="utf-8")
        temporary.replace(output)

    return 0 if preflight_passed else 1


def parse_json_object(text: str) -> dict[str, Any] | None:
    try:
        value = json.loads(text)
    except json.JSONDecodeError:
        return None
    return value if isinstance(value, dict) else None


def inspect_unit(path: Path) -> dict[str, Any]:
    if not path.is_file():
        return {
            "exists": False,
            "sha256": None,
            "implementation": "missing",
            "exec_start": None,
        }

    data = path.read_bytes()
    text = data.decode("utf-8", errors="replace")
    exec_start = next(
        (
            line.partition("=")[2].strip()
            for line in text.splitlines()
            if line.startswith("ExecStart=")
        ),
        None,
    )
    implementation = "unknown"
    if exec_start:
        if "statememory.cli" in exec_start and "python" in exec_start:
            implementation = "python-v1"
        elif "statememoryd" in exec_start:
            implementation = "rust-v2"

    return {
        "exists": True,
        "sha256": hashlib.sha256(data).hexdigest(),
        "implementation": implementation,
        "exec_start": exec_start,
    }


def inspect_systemctl(systemctl: str | None, unit: str) -> dict[str, Any]:
    if not systemctl:
        return {
            "available": False,
            "active": None,
            "enabled": None,
        }

    active = read_systemctl(systemctl, "is-active", unit)
    enabled = read_systemctl(systemctl, "is-enabled", unit)
    return {
        "available": True,
        "active": active,
        "enabled": enabled,
    }


def read_systemctl(systemctl: str, verb: str, unit: str) -> dict[str, Any]:
    if verb in FORBIDDEN_SYSTEMCTL_VERBS:
        raise ValueError(f"mutation verb is prohibited in preflight: {verb}")
    try:
        process = subprocess.run(
            [systemctl, "--user", verb, unit],
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
            timeout=5,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        return {
            "ok": False,
            "returncode": None,
            "value": None,
            "error": str(error),
        }

    stdout = process.stdout.strip()
    stderr = process.stderr.strip()
    value = stdout or stderr
    lowered_error = stderr.lower()
    unavailable = any(
        marker in lowered_error
        for marker in (
            "failed to connect to bus",
            "system has not been booted with systemd",
            "transport endpoint is not connected",
        )
    )
    return {
        "ok": not unavailable,
        "returncode": process.returncode,
        "value": value[:500],
    }


def parent_path_writable(path: Path) -> bool:
    candidate = path.parent
    while not candidate.exists() and candidate != candidate.parent:
        candidate = candidate.parent
    return candidate.is_dir() and os.access(candidate, os.W_OK | os.X_OK)


def preview_rust_units(
    binary: Path,
    deployment_binary: Path,
    unit_dir: Path,
) -> dict[str, Any] | None:
    if not binary.is_file() or not os.access(binary, os.X_OK):
        return None

    process = subprocess.run(
        [
            str(binary),
            "systemd-install",
            "--executable",
            str(deployment_binary),
            "--unit-dir",
            str(unit_dir),
            "--interval-minutes",
            "15",
            "--dry-run",
        ],
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if process.returncode != 0:
        return {
            "ok": False,
            "returncode": process.returncode,
            "stderr": process.stderr.strip()[-1000:],
        }

    payload = parse_json_object(process.stdout)
    if payload is None:
        return {
            "ok": False,
            "returncode": process.returncode,
            "stderr": "invalid-json",
        }
    return {
        "ok": True,
        "files": payload.get("files", []),
        "interval_minutes": payload.get("interval_minutes"),
        "deployment_binary": str(deployment_binary),
        "enabled": payload.get("enabled"),
        "started": payload.get("started"),
    }


if __name__ == "__main__":
    raise SystemExit(main())
