"""Install LogicLab StateMemory user-level systemd units without enabling them."""

from __future__ import annotations

import argparse
import json
from pathlib import Path

SERVICE_NAME = "logiclab-statememory-scan.service"
TIMER_NAME = "logiclab-statememory-scan.timer"
DEFAULT_UNIT_DIR = Path("~/.config/systemd/user").expanduser()


def render_user_units(*, repo_root: Path, interval_minutes: int = 15) -> dict[str, str]:
    """Render the approved user-level StateMemory service and timer."""
    root = Path(repo_root).expanduser().resolve()
    if interval_minutes < 1:
        raise ValueError("interval_minutes must be at least 1")

    service = f"""[Unit]\nDescription=LogicLab StateMemory workstation observation scan\n\n[Service]\nType=oneshot\nWorkingDirectory={root}\nEnvironment=PYTHONPATH={root / 'src'}\nExecStart=/usr/bin/python3 -m statememory.cli scan\n\n[Install]\nWantedBy=default.target\n"""
    timer = f"""[Unit]\nDescription=Run LogicLab StateMemory every {interval_minutes} minutes\n\n[Timer]\nOnActiveSec=1min\nOnUnitInactiveSec={interval_minutes}min\nUnit={SERVICE_NAME}\n\n[Install]\nWantedBy=timers.target\n"""
    return {SERVICE_NAME: service, TIMER_NAME: timer}


def install_user_units(
    *,
    repo_root: Path,
    unit_dir: Path = DEFAULT_UNIT_DIR,
    interval_minutes: int = 15,
    dry_run: bool = False,
) -> list[Path]:
    """Write only the two StateMemory user units, or preview their destinations."""
    destination = Path(unit_dir).expanduser()
    units = render_user_units(repo_root=repo_root, interval_minutes=interval_minutes)
    paths = [destination / name for name in units]

    if dry_run:
        return paths

    destination.mkdir(parents=True, exist_ok=True)
    for name, content in units.items():
        path = destination / name
        path.write_text(content, encoding="utf-8")
        path.chmod(0o644)
    return paths


def _default_repo_root() -> Path:
    return Path(__file__).resolve().parents[2]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="statememory-systemd-install")
    parser.add_argument("--repo-root", type=Path, default=_default_repo_root())
    parser.add_argument("--unit-dir", type=Path, default=DEFAULT_UNIT_DIR)
    parser.add_argument("--interval-minutes", type=int, default=15)
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args(argv)

    paths = install_user_units(
        repo_root=args.repo_root,
        unit_dir=args.unit_dir,
        interval_minutes=args.interval_minutes,
        dry_run=args.dry_run,
    )
    print(
        json.dumps(
            {
                "dry_run": args.dry_run,
                "files": [str(path) for path in paths],
                "interval_minutes": args.interval_minutes,
            },
            sort_keys=True,
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
