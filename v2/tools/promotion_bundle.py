#!/usr/bin/env python3
"""Build a non-activating StateMemory V2 promotion/rollback bundle.

The bundle is preparation only. It stages Rust systemd units outside the live
unit directory, captures the current unit files and a consistent SQLite backup,
and writes human-executed activation/rollback instructions. It never invokes
systemctl mutation verbs and never edits the live user-unit directory.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shlex
import shutil
import sqlite3
import subprocess
import sys
from typing import Any


UNIT_NAMES = (
    "logiclab-statememory-observer.service",
    "logiclab-statememory-scan.service",
    "logiclab-statememory-scan.timer",
)


def main() -> int:
    parser = argparse.ArgumentParser(prog="statememory-v2-promotion-bundle")
    parser.add_argument("--v2-binary", type=Path, required=True)
    parser.add_argument("--campaign-workspace", type=Path, required=True)
    parser.add_argument("--min-runs", type=int, required=True)
    parser.add_argument("--min-span-seconds", type=int, required=True)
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
    parser.add_argument("--systemctl")
    parser.add_argument("--interval-minutes", type=int, default=15)
    args = parser.parse_args()

    if args.min_runs < 1:
        parser.error("--min-runs must be at least 1")
    if args.min_span_seconds < 0:
        parser.error("--min-span-seconds cannot be negative")
    if args.interval_minutes < 1:
        parser.error("--interval-minutes must be at least 1")

    repo_root = Path(__file__).resolve().parents[2]
    preflight_tool = repo_root / "v2" / "tools" / "promotion_preflight.py"
    binary = args.v2_binary.expanduser().resolve()
    campaign = args.campaign_workspace.expanduser().resolve()
    database = args.database.expanduser().resolve()
    snapshot = database.parent / "export" / "current-v1.json"
    live_unit_dir = args.unit_dir.expanduser().resolve()
    deployment_binary = args.deployment_binary.expanduser().resolve()
    output = args.output_dir.expanduser().resolve()

    if output.exists() and any(output.iterdir()):
        parser.error(f"output directory must be empty: {output}")
    output.mkdir(parents=True, exist_ok=True)

    preflight_path = output / "preflight.json"
    preflight_command = [
        sys.executable,
        str(preflight_tool),
        "--v2-binary",
        str(binary),
        "--campaign-workspace",
        str(campaign),
        "--min-runs",
        str(args.min_runs),
        "--min-span-seconds",
        str(args.min_span_seconds),
        "--database",
        str(database),
        "--unit-dir",
        str(live_unit_dir),
        "--deployment-binary",
        str(deployment_binary),
        "--evidence-out",
        str(preflight_path),
    ]
    if args.systemctl:
        preflight_command.extend(["--systemctl", args.systemctl])

    preflight = subprocess.run(
        preflight_command,
        cwd=repo_root,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if preflight.returncode != 0:
        write_text(
            output / "FAILED.txt",
            "Promotion bundle was not prepared because read-only preflight failed.\n"
            + preflight.stdout
            + "\n"
            + preflight.stderr,
        )
        return 1

    preflight_payload = json.loads(preflight.stdout)
    if preflight_payload.get("preflight_passed") is not True:
        write_text(output / "FAILED.txt", "Promotion preflight did not pass.\n")
        return 1

    rollback_units = output / "rollback" / "systemd" / "user"
    proposed_units = output / "proposed" / "systemd" / "user"
    proposed_binary = output / "proposed" / "bin" / "statememoryd"
    rollback_binary = output / "rollback" / "bin" / "statememoryd"
    rollback_state = output / "rollback" / "state"
    rollback_units.mkdir(parents=True, exist_ok=True)
    proposed_units.mkdir(parents=True, exist_ok=True)
    proposed_binary.parent.mkdir(parents=True, exist_ok=True)
    rollback_state.mkdir(parents=True, exist_ok=True)

    for name in UNIT_NAMES:
        source = live_unit_dir / name
        if not source.is_file():
            raise FileNotFoundError(source)
        shutil.copy2(source, rollback_units / name)

    deployment_binary_preexisting = deployment_binary.is_file()
    if deployment_binary_preexisting:
        rollback_binary.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(deployment_binary, rollback_binary)

    shutil.copy2(binary, proposed_binary)
    proposed_binary.chmod(0o755)

    backup_database(database, rollback_state / "statememory.db")
    if snapshot.is_file():
        snapshot_destination = rollback_state / "export" / "current-v1.json"
        snapshot_destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(snapshot, snapshot_destination)

    render = subprocess.run(
        [
            str(binary),
            "systemd-install",
            "--executable",
            str(deployment_binary),
            "--unit-dir",
            str(proposed_units),
            "--interval-minutes",
            str(args.interval_minutes),
        ],
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if render.returncode != 0:
        raise RuntimeError(f"Rust unit staging failed: {render.stderr.strip()}")

    staged = json.loads(render.stdout)
    if staged.get("enabled") is not False or staged.get("started") is not False:
        raise RuntimeError("Rust unit staging unexpectedly reported activation")

    source_binary_sha256 = sha256_file(binary)
    staged_binary_sha256 = sha256_file(proposed_binary)
    if staged_binary_sha256 != source_binary_sha256:
        raise RuntimeError("staged Rust binary hash does not match verified source binary")

    rollback_unit_hashes = {
        name: sha256_file(rollback_units / name)
        for name in UNIT_NAMES
    }
    proposed_unit_hashes = {
        name: sha256_file(proposed_units / name)
        for name in UNIT_NAMES
    }
    rollback_binary_sha256 = (
        sha256_file(rollback_binary)
        if rollback_binary.is_file()
        else None
    )

    manifest = {
        "schema_version": 2,
        "authority": "preparation-only",
        "activation_performed": False,
        "criteria": {
            "min_runs": args.min_runs,
            "min_span_seconds": args.min_span_seconds,
        },
        "binary": {
            "source_sha256": source_binary_sha256,
            "staged_sha256": staged_binary_sha256,
            "deployment_path": str(deployment_binary),
            "preexisting": deployment_binary_preexisting,
            "rollback_sha256": rollback_binary_sha256,
        },
        "preflight_sha256": sha256_file(preflight_path),
        "rollback": {
            "database_sha256": sha256_file(rollback_state / "statememory.db"),
            "snapshot_sha256": (
                sha256_file(rollback_state / "export" / "current-v1.json")
                if (rollback_state / "export" / "current-v1.json").is_file()
                else None
            ),
            "units": rollback_unit_hashes,
        },
        "proposed_units": proposed_unit_hashes,
    }
    write_json(output / "manifest.json", manifest)
    write_text(
        output / "ACTIVATION_PLAN.sh",
        activation_plan(
            live_unit_dir=live_unit_dir,
            proposed_units=proposed_units,
            proposed_binary=proposed_binary,
            deployment_binary=deployment_binary,
            staged_binary_sha256=staged_binary_sha256,
            rollback_unit_hashes=rollback_unit_hashes,
            proposed_unit_hashes=proposed_unit_hashes,
        ),
        executable=True,
    )
    write_text(
        output / "ROLLBACK_PLAN.sh",
        rollback_plan(
            live_unit_dir=live_unit_dir,
            rollback_units=rollback_units,
            rollback_binary=rollback_binary,
            deployment_binary=deployment_binary,
            deployment_binary_preexisting=deployment_binary_preexisting,
            rollback_binary_sha256=rollback_binary_sha256,
            rollback_unit_hashes=rollback_unit_hashes,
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
            },
            indent=2,
            sort_keys=True,
        )
    )
    return 0


def backup_database(source_path: Path, destination_path: Path) -> None:
    destination_path.parent.mkdir(parents=True, exist_ok=True)
    source_uri = f"file:{source_path}?mode=ro"
    source = sqlite3.connect(source_uri, uri=True)
    destination = sqlite3.connect(destination_path)
    try:
        source.backup(destination)
    finally:
        destination.close()
        source.close()


def activation_plan(
    *,
    live_unit_dir: Path,
    proposed_units: Path,
    proposed_binary: Path,
    deployment_binary: Path,
    staged_binary_sha256: str,
    rollback_unit_hashes: dict[str, str],
    proposed_unit_hashes: dict[str, str],
) -> str:
    live = shlex.quote(str(live_unit_dir))
    proposed = shlex.quote(str(proposed_units))
    staged_binary = shlex.quote(str(proposed_binary))
    deployed_binary = shlex.quote(str(deployment_binary))
    deployed_parent = shlex.quote(str(deployment_binary.parent))
    observer = shlex.quote(UNIT_NAMES[0])
    scan = shlex.quote(UNIT_NAMES[1])
    timer = shlex.quote(UNIT_NAMES[2])
    live_hash_checks = "\n".join(
        f"verify_sha256 {shlex.quote(expected)} {shlex.quote(str(live_unit_dir / name))}"
        for name, expected in rollback_unit_hashes.items()
    )
    proposed_hash_checks = "\n".join(
        f"verify_sha256 {shlex.quote(expected)} {shlex.quote(str(proposed_units / name))}"
        for name, expected in proposed_unit_hashes.items()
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

# HUMAN-EXECUTED PLAN. This file was generated but never run by StateMemory.
# Refuse to switch if live rollback inputs or staged promotion artifacts drifted.
{live_hash_checks}
verify_sha256 {shlex.quote(staged_binary_sha256)} {staged_binary}
{proposed_hash_checks}

systemctl --user stop {timer}
systemctl --user stop {scan}
systemctl --user stop {observer}

install -d -m 0755 {deployed_parent}
install -m 0755 {staged_binary} {deployed_binary}

install -m 0644 {proposed}/{UNIT_NAMES[0]} {live}/{UNIT_NAMES[0]}
install -m 0644 {proposed}/{UNIT_NAMES[1]} {live}/{UNIT_NAMES[1]}
install -m 0644 {proposed}/{UNIT_NAMES[2]} {live}/{UNIT_NAMES[2]}

systemctl --user daemon-reload
systemctl --user start {observer}
systemctl --user start {timer}

systemctl --user status {observer} --no-pager -l
systemctl --user status {timer} --no-pager -l
systemctl --user start {scan}
"""


def rollback_plan(
    *,
    live_unit_dir: Path,
    rollback_units: Path,
    rollback_binary: Path,
    deployment_binary: Path,
    deployment_binary_preexisting: bool,
    rollback_binary_sha256: str | None,
    rollback_unit_hashes: dict[str, str],
) -> str:
    live = shlex.quote(str(live_unit_dir))
    rollback = shlex.quote(str(rollback_units))
    deployed_binary = shlex.quote(str(deployment_binary))
    binary_rollback = (
        f"install -m 0755 {shlex.quote(str(rollback_binary))} {deployed_binary}"
        if deployment_binary_preexisting
        else f"rm -f {deployed_binary}"
    )
    observer = shlex.quote(UNIT_NAMES[0])
    scan = shlex.quote(UNIT_NAMES[1])
    timer = shlex.quote(UNIT_NAMES[2])
    rollback_hash_checks = "\n".join(
        f"verify_sha256 {shlex.quote(expected)} {shlex.quote(str(rollback_units / name))}"
        for name, expected in rollback_unit_hashes.items()
    )
    binary_hash_check = (
        f"verify_sha256 {shlex.quote(rollback_binary_sha256)} {shlex.quote(str(rollback_binary))}"
        if rollback_binary_sha256 is not None
        else ""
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

# HUMAN-EXECUTED ROLLBACK. This file was generated but never run by StateMemory.
# Verify rollback artifacts before stopping the active service.
{rollback_hash_checks}
{binary_hash_check}

systemctl --user stop {timer}
systemctl --user stop {scan}
systemctl --user stop {observer}

{binary_rollback}

install -m 0644 {rollback}/{UNIT_NAMES[0]} {live}/{UNIT_NAMES[0]}
install -m 0644 {rollback}/{UNIT_NAMES[1]} {live}/{UNIT_NAMES[1]}
install -m 0644 {rollback}/{UNIT_NAMES[2]} {live}/{UNIT_NAMES[2]}

systemctl --user daemon-reload
systemctl --user start {observer}
systemctl --user start {timer}

systemctl --user status {observer} --no-pager -l
systemctl --user status {timer} --no-pager -l
"""


def bundle_readme() -> str:
    return """StateMemory V2 promotion bundle

This directory is preparation evidence only.

- preflight.json records the read-only promotion preflight.
- proposed/bin/statememoryd contains the verified Rust V2 binary to deploy.
- proposed/systemd/user contains staged Rust V2 units that reference the stable deployment path.
- rollback/systemd/user contains the exact unit files present before promotion.
- rollback/bin/statememoryd is present only if a deployment binary already existed and must be restored.
- rollback/state/statememory.db is a consistent SQLite backup.
- rollback/state/export/current-v1.json is the current V1 snapshot when available.
- ACTIVATION_PLAN.sh and ROLLBACK_PLAN.sh are human-executed plans.
- Both plans stop the timer, scan service, and observer before unit replacement.
- Activation verifies captured live-unit hashes and all staged artifact hashes before switching.
- Rollback verifies rollback artifacts before restoring them.

Creating this bundle did not stop, start, enable, disable, reload, or replace any
live service or unit file.
"""


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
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
