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

StateMemory reconstructs package install, upgrade, remove, and purge events from APT history logs without running package-management commands. It automatically discovers `/var/log/apt/history.log` and rotated `history.log.N` / `history.log.N.gz` files, reads the existing StateMemory configuration for `history_start`, and uses the standard StateMemory database path by default.

Dry run:

```bash
PYTHONPATH=src python3 -m statememory.cli reconstruct-apt --dry-run
```

First import:

```bash
PYTHONPATH=src python3 -m statememory.cli reconstruct-apt
```

Repeating the import is idempotent: matching events are recognized by deterministic event keys rather than inserted again.

Human-readable summary:

```bash
PYTHONPATH=src python3 -m statememory.cli history --summary
```

Explicit overrides such as `--database`, `--apt-log`, `--apt-dir`, `--utc-offset`, `--history-start`, and `--config` remain available for testing and recovery workflows.
