#!/usr/bin/env python3
"""Prepare a reversible StateMemory scan -> reconcile live cutover bundle.

Preparation only. This tool validates the accepted reconciliation-promotion
report, verifies the candidate binary supports `reconcile`, stages the units
rendered by that binary, captures the current deployed binary and unit files,
backs up the live SQLite database, and writes human-executed activation and
rollback plans.

It never invokes a mutating systemctl verb and never edits the live unit
directory or deployed binary.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import sqlite3
import subprocess
import sys
from typing import Any


OBSERVER = "logiclab-statememory-observer.service"
SCAN = "logiclab-statememory-scan.service"
TIMER = "logiclab-statememory-scan.timer"
UNITS = (OBSERVER, SCAN, TIMER)


def main() -> int:
    parser = argparse.ArgumentParser(prog="statememory-reconcile-cutover-bundle")
    parser.add_argument("--candidate-binary", type=Path, required=True)
    parser.add_argument("--promotion-report", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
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
    parser.add_argument("--interval-minutes", type=int, default=15)
    args = parser.parse_args()

    if args.interval_minutes < 1:
        parser.error("--interval-minutes must be at least 1")

    repo_root = Path(__file__).resolve().parents[2]
    candidate = resolve(args.candidate_binary, repo_root)
    report_path = args.promotion_report.expanduser().resolve()
    output = args.output_dir.expanduser().resolve()
    database = args.database.expanduser().resolve()
    unit_dir = args.unit_dir.expanduser().resolve()
    deployment_binary = args.deployment_binary.expanduser().resolve()

    if not candidate.is_file() or not os.access(candidate, os.X_OK):
        parser.error(f"candidate binary is not executable: {candidate}")
    if not report_path.is_file():
        parser.error(f"promotion report does not exist: {report_path}")
    if not database.is_file():
        parser.error(f"live StateMemory database does not exist: {database}")
    if not unit_dir.is_dir():
        parser.error(f"user unit directory does not exist: {unit_dir}")
    if not deployment_binary.is_file():
        parser.error(f"deployed StateMemory binary does not exist: {deployment_binary}")
    if output.exists() and any(output.iterdir()):
        parser.error(f"output directory must be empty: {output}")
    output.mkdir(parents=True, exist_ok=True)

    report = json.loads(report_path.read_text(encoding="utf-8"))
    report_checks = validate_promotion_report(report, args.interval_minutes)
    if report.get("live_mutation_performed") is not False:
        fail(output, "promotion report does not explicitly prove live_mutation_performed=false")
        return 1

    command_probe = subprocess.run(
        [str(candidate), "help"],
        cwd=repo_root,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    candidate_supports_reconcile = (
        command_probe.returncode == 0
        and "statememoryd reconcile" in command_probe.stdout
    )
    if not candidate_supports_reconcile:
        fail(output, "candidate binary does not expose statememoryd reconcile")
        return 1

    live_units = {}
    for name in UNITS:
        path = unit_dir / name
        if not path.is_file():
            fail(output, f"required live unit missing: {path}")
            return 1
        live_units[name] = {
            "path": str(path),
            "sha256": sha256_file(path),
            "exec_start": exec_start(path),
        }

    current_scan_exec = live_units[SCAN]["exec_start"] or ""
    if " scan" not in current_scan_exec or " reconcile" in current_scan_exec:
        fail(
            output,
            "current periodic service is not the expected pre-cutover statememoryd scan unit",
        )
        return 1

    rollback_units = output / "rollback" / "systemd" / "user"
    proposed_units = output / "proposed" / "systemd" / "user"
    rollback_bin = output / "rollback" / "bin" / "statememoryd"
    proposed_bin = output / "proposed" / "bin" / "statememoryd"
    rollback_state = output / "rollback" / "state"

    rollback_units.mkdir(parents=True, exist_ok=True)
    proposed_units.mkdir(parents=True, exist_ok=True)
    rollback_bin.parent.mkdir(parents=True, exist_ok=True)
    proposed_bin.parent.mkdir(parents=True, exist_ok=True)
    rollback_state.mkdir(parents=True, exist_ok=True)

    for name in UNITS:
        shutil.copy2(unit_dir / name, rollback_units / name)

    shutil.copy2(deployment_binary, rollback_bin)
    rollback_bin.chmod(0o755)
    shutil.copy2(candidate, proposed_bin)
    proposed_bin.chmod(0o755)

    backup_database(database, rollback_state / "statememory.db")
    for snapshot_name in ("current-v1.json", "current-v2.json"):
        source = database.parent / "export" / snapshot_name
        if source.is_file():
            destination = rollback_state / "export" / snapshot_name
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, destination)

    render = subprocess.run(
        [
            str(candidate),
            "systemd-install",
            "--executable",
            str(deployment_binary),
            "--unit-dir",
            str(proposed_units),
            "--interval-minutes",
            str(args.interval_minutes),
        ],
        cwd=repo_root,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if render.returncode != 0:
        fail(output, f"candidate unit staging failed: {render.stderr.strip()}")
        return 1

    try:
        render_payload = json.loads(render.stdout)
    except json.JSONDecodeError:
        fail(output, "candidate systemd-install did not return valid JSON")
        return 1

    if render_payload.get("enabled") is not False or render_payload.get("started") is not False:
        fail(output, "candidate unit staging unexpectedly reported activation")
        return 1

    proposed_scan_exec = exec_start(proposed_units / SCAN) or ""
    if " reconcile" not in proposed_scan_exec or " scan" in proposed_scan_exec:
        fail(output, "staged periodic service does not target statememoryd reconcile")
        return 1

    proposed_hashes = {name: sha256_file(proposed_units / name) for name in UNITS}
    rollback_hashes = {name: sha256_file(rollback_units / name) for name in UNITS}
    candidate_sha = sha256_file(candidate)
    proposed_sha = sha256_file(proposed_bin)
    deployed_sha = sha256_file(deployment_binary)
    rollback_sha = sha256_file(rollback_bin)

    if candidate_sha != proposed_sha:
        fail(output, "staged candidate binary hash mismatch")
        return 1
    if deployed_sha != rollback_sha:
        fail(output, "rollback binary hash mismatch")
        return 1

    manifest: dict[str, Any] = {
        "schema_version": 1,
        "authority": "preparation-only",
        "activation_performed": False,
        "promotion_report": {
            "path": str(report_path),
            "sha256": sha256_file(report_path),
            "checks": report_checks,
        },
        "candidate_binary": {
            "source_path": str(candidate),
            "source_sha256": candidate_sha,
            "staged_path": str(proposed_bin),
            "staged_sha256": proposed_sha,
            "supports_reconcile": candidate_supports_reconcile,
        },
        "current_deployment": {
            "binary_path": str(deployment_binary),
            "binary_sha256": deployed_sha,
            "scan_exec_start": current_scan_exec,
            "units": live_units,
        },
        "proposed_deployment": {
            "scan_exec_start": proposed_scan_exec,
            "units": proposed_hashes,
        },
        "rollback": {
            "binary_sha256": rollback_sha,
            "units": rollback_hashes,
            "database_sha256": sha256_file(rollback_state / "statememory.db"),
            "database_restore_is_automatic": False,
        },
    }
    write_json(output / "manifest.json", manifest)

    write_text(
        output / "ACTIVATION_PLAN.sh",
        activation_plan(
            live_unit_dir=unit_dir,
            proposed_units=proposed_units,
            proposed_binary=proposed_bin,
            deployment_binary=deployment_binary,
            expected_live_binary_sha=deployed_sha,
            expected_live_unit_hashes=rollback_hashes,
            expected_proposed_binary_sha=proposed_sha,
            expected_proposed_unit_hashes=proposed_hashes,
        ),
        executable=True,
    )
    write_text(
        output / "ROLLBACK_PLAN.sh",
        rollback_plan(
            live_unit_dir=unit_dir,
            rollback_units=rollback_units,
            rollback_binary=rollback_bin,
            deployment_binary=deployment_binary,
            expected_rollback_binary_sha=rollback_sha,
            expected_rollback_unit_hashes=rollback_hashes,
        ),
        executable=True,
    )
    write_text(
        output / "README.txt",
        bundle_readme(),
    )

    print(
        json.dumps(
            {
                "prepared": True,
                "activation_performed": False,
                "output_dir": str(output),
                "manifest": str(output / "manifest.json"),
                "activation_plan": str(output / "ACTIVATION_PLAN.sh"),
                "rollback_plan": str(output / "ROLLBACK_PLAN.sh"),
                "current_scan_exec_start": current_scan_exec,
                "proposed_scan_exec_start": proposed_scan_exec,
                "candidate_sha256": candidate_sha,
                "rollback_binary_sha256": rollback_sha,
            },
            indent=2,
            sort_keys=True,
        )
    )
    return 0


def validate_promotion_report(report: dict[str, Any], interval_minutes: int) -> dict[str, Any]:
    checks = report.get("checks")
    adapter_statuses = report.get("adapter_statuses")
    comparison = report.get("comparison")
    timing = report.get("timing")

    if report.get("safe_to_consider_cutover") is not True:
        raise SystemExit("promotion report is not safe_to_consider_cutover")
    if not isinstance(checks, dict) or not checks or not all(checks.values()):
        raise SystemExit("promotion report contains a failed check")
    if not isinstance(adapter_statuses, dict) or not adapter_statuses:
        raise SystemExit("promotion report has no adapter statuses")
    if any(value != "healthy" for value in adapter_statuses.values()):
        raise SystemExit("promotion report contains a non-healthy adapter")
    if not isinstance(comparison, dict) or comparison.get("v1_snapshot_equal") is not True:
        raise SystemExit("promotion report does not prove V1 snapshot equality")
    generated = comparison.get("generated_tree")
    if not isinstance(generated, dict) or generated.get("equal") is not True:
        raise SystemExit("promotion report does not prove generated-tree equality")
    if not isinstance(timing, dict):
        raise SystemExit("promotion report has no timing evidence")
    reconcile_seconds = timing.get("reconcile_seconds")
    if not isinstance(reconcile_seconds, (int, float)) or reconcile_seconds <= 0:
        raise SystemExit("promotion report has invalid reconcile timing")
    interval_seconds = interval_minutes * 60
    if reconcile_seconds >= interval_seconds:
        raise SystemExit("reconcile runtime is not below the configured timer interval")

    return {
        "safe_to_consider_cutover": True,
        "all_checks_passed": True,
        "all_adapters_healthy": True,
        "v1_snapshot_equal": True,
        "generated_tree_equal": True,
        "reconcile_seconds": reconcile_seconds,
        "interval_seconds": interval_seconds,
    }


def activation_plan(
    *,
    live_unit_dir: Path,
    proposed_units: Path,
    proposed_binary: Path,
    deployment_binary: Path,
    expected_live_binary_sha: str,
    expected_live_unit_hashes: dict[str, str],
    expected_proposed_binary_sha: str,
    expected_proposed_unit_hashes: dict[str, str],
) -> str:
    live = shlex.quote(str(live_unit_dir))
    proposed = shlex.quote(str(proposed_units))
    proposed_bin = shlex.quote(str(proposed_binary))
    deployed_bin = shlex.quote(str(deployment_binary))
    deployed_parent = shlex.quote(str(deployment_binary.parent))

    live_unit_checks = "\n".join(
        f"verify_sha256 {shlex.quote(expected)} {shlex.quote(str(live_unit_dir / name))}"
        for name, expected in expected_live_unit_hashes.items()
    )
    proposed_unit_checks = "\n".join(
        f"verify_sha256 {shlex.quote(expected)} {shlex.quote(str(proposed_units / name))}"
        for name, expected in expected_proposed_unit_hashes.items()
    )

    return f"""#!/usr/bin/env bash
set -euo pipefail

verify_sha256() {{
  local expected="$1"
  local path="$2"
  local actual
  actual="$(sha256sum "$path" | awk '{{print $1}}')"
  [[ "$actual" == "$expected" ]]
}}

# HUMAN-EXECUTED CUTOVER. Preparation never ran this file.
# Refuse to act if live rollback inputs or staged artifacts drifted.
verify_sha256 {shlex.quote(expected_live_binary_sha)} {deployed_bin}
{live_unit_checks}
verify_sha256 {shlex.quote(expected_proposed_binary_sha)} {proposed_bin}
{proposed_unit_checks}

systemctl --user stop {shlex.quote(TIMER)}
systemctl --user stop {shlex.quote(SCAN)}
systemctl --user stop {shlex.quote(OBSERVER)}

install -d -m 0755 {deployed_parent}
install -m 0755 {proposed_bin} {deployed_bin}

install -m 0644 {proposed}/{OBSERVER} {live}/{OBSERVER}
install -m 0644 {proposed}/{SCAN} {live}/{SCAN}
install -m 0644 {proposed}/{TIMER} {live}/{TIMER}

systemctl --user daemon-reload
systemctl --user start {shlex.quote(OBSERVER)}

echo "== Installed periodic command =="
systemctl --user cat {shlex.quote(SCAN)} | grep '^ExecStart='

echo "== Observer =="
systemctl --user is-active {shlex.quote(OBSERVER)}

echo "== First live reconciliation =="
systemctl --user start {shlex.quote(SCAN)}
systemctl --user show {shlex.quote(SCAN)} -p Result -p ExecMainStatus --no-pager

echo "== Arm timer after successful first reconciliation =="
systemctl --user start {shlex.quote(TIMER)}
systemctl --user is-active {shlex.quote(TIMER)}
"""


def rollback_plan(
    *,
    live_unit_dir: Path,
    rollback_units: Path,
    rollback_binary: Path,
    deployment_binary: Path,
    expected_rollback_binary_sha: str,
    expected_rollback_unit_hashes: dict[str, str],
) -> str:
    live = shlex.quote(str(live_unit_dir))
    rollback = shlex.quote(str(rollback_units))
    rollback_bin = shlex.quote(str(rollback_binary))
    deployed_bin = shlex.quote(str(deployment_binary))

    rollback_checks = "\n".join(
        f"verify_sha256 {shlex.quote(expected)} {shlex.quote(str(rollback_units / name))}"
        for name, expected in expected_rollback_unit_hashes.items()
    )

    return f"""#!/usr/bin/env bash
set -euo pipefail

verify_sha256() {{
  local expected="$1"
  local path="$2"
  local actual
  actual="$(sha256sum "$path" | awk '{{print $1}}')"
  [[ "$actual" == "$expected" ]]
}}

# HUMAN-EXECUTED ROLLBACK. Database backup is retained for emergency/manual
# recovery but is intentionally not restored automatically.
verify_sha256 {shlex.quote(expected_rollback_binary_sha)} {rollback_bin}
{rollback_checks}

systemctl --user stop {shlex.quote(TIMER)}
systemctl --user stop {shlex.quote(SCAN)}
systemctl --user stop {shlex.quote(OBSERVER)}

install -m 0755 {rollback_bin} {deployed_bin}
install -m 0644 {rollback}/{OBSERVER} {live}/{OBSERVER}
install -m 0644 {rollback}/{SCAN} {live}/{SCAN}
install -m 0644 {rollback}/{TIMER} {live}/{TIMER}

systemctl --user daemon-reload
systemctl --user start {shlex.quote(OBSERVER)}

echo "== Restored periodic command =="
systemctl --user cat {shlex.quote(SCAN)} | grep '^ExecStart='
systemctl --user is-active {shlex.quote(OBSERVER)}

echo "== First restored scan =="
systemctl --user start {shlex.quote(SCAN)}
systemctl --user show {shlex.quote(SCAN)} -p Result -p ExecMainStatus --no-pager

echo "== Re-arm restored timer =="
systemctl --user start {shlex.quote(TIMER)}
systemctl --user is-active {shlex.quote(TIMER)}
"""


def bundle_readme() -> str:
    return """StateMemory unified-reconcile cutover bundle

This directory is preparation evidence only.

- manifest.json records accepted promotion evidence and exact artifact hashes.
- proposed/bin/statememoryd is the candidate binary.
- proposed/systemd/user contains units rendered by that candidate. The existing
  scan service name is intentionally retained, but its ExecStart is reconcile.
- rollback/bin/statememoryd is the exact currently deployed binary.
- rollback/systemd/user contains the exact currently installed units.
- rollback/state/statememory.db is a consistent SQLite backup.
- rollback/state/export contains current snapshots when present.
- ACTIVATION_PLAN.sh performs the explicit human-executed cutover.
- ROLLBACK_PLAN.sh restores the exact binary and unit files captured before it.

The database backup is never automatically restored during rollback because a
normal scheduling rollback should not discard newer observation history.

Preparing this bundle does not mutate systemd, the deployed binary, or the live
StateMemory database.
"""


def resolve(path: Path, repo_root: Path) -> Path:
    path = path.expanduser()
    if not path.is_absolute():
        path = repo_root / path
    return path.resolve()


def exec_start(path: Path) -> str | None:
    text = path.read_text(encoding="utf-8", errors="replace")
    return next(
        (
            line.partition("=")[2].strip()
            for line in text.splitlines()
            if line.startswith("ExecStart=")
        ),
        None,
    )


def backup_database(source_path: Path, destination_path: Path) -> None:
    destination_path.parent.mkdir(parents=True, exist_ok=True)
    source = sqlite3.connect(f"file:{source_path}?mode=ro", uri=True)
    target = sqlite3.connect(destination_path)
    try:
        source.backup(target)
    finally:
        target.close()
        source.close()


def fail(output: Path, message: str) -> None:
    write_text(output / "FAILED.txt", message + "\n")
    print(message, file=sys.stderr)


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def write_json(path: Path, value: dict[str, Any]) -> None:
    write_text(path, json.dumps(value, indent=2, sort_keys=True) + "\n")


def write_text(path: Path, content: str, *, executable: bool = False) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_suffix(path.suffix + ".tmp")
    temporary.write_text(content, encoding="utf-8")
    temporary.replace(path)
    path.chmod(0o755 if executable else 0o600)


if __name__ == "__main__":
    raise SystemExit(main())
