# LogicLab StateMemory

LogicLab StateMemory is a local-first organizational memory layer for this Kubuntu workstation.

Its purpose is to remember and organize:

- workstation setup history
- software and runtime changes
- development environment locations
- project and Git activity
- daily work context

StateMemory is observation-only.

It does not automatically install, remove, update, clean, move, or reconfigure workstation resources.

Human-readable views are rendered into the LogicLab Obsidian vault.

A future version may expose bounded read-only data to BEAR / WorkbenchOS.

## APT history reconstruction

The first historical collector reconstructs package install, upgrade, remove, and purge events from APT history logs that you explicitly provide. It supports both normal text logs and gzip-compressed rotated logs and does not run `apt`, `dpkg`, or any package-management command.

Dry-run example:

```bash
PYTHONPATH=src python3 -m statememory.cli reconstruct-apt \
  --database ~/.local/state/logiclab/statememory/statememory.db \
  --apt-log /var/log/apt/history.log \
  --utc-offset=-04:00 \
  --history-start 2026-08-17T00:00:00-04:00 \
  --dry-run
```

Import mode uses the same command without `--dry-run`. Repeating the import is idempotent: matching events are recognized by deterministic event keys rather than inserted again.

Rotated logs can be supplied by repeating `--apt-log`, for example:

```bash
--apt-log /var/log/apt/history.log.1.gz --apt-log /var/log/apt/history.log
```
