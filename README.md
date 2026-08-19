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

## Live workstation observation

StateMemory observes project/Git state under the configured `projects_root` and development-runtime instances visible on PATH. It stores only new or changed state, so an unchanged scan produces no history event. Git status filenames and arbitrary project contents are not persisted.

Preview a scan without creating state or generated files:

```bash
PYTHONPATH=src python3 -m statememory.cli scan --dry-run
```

Run one observation pass:

```bash
PYTHONPATH=src python3 -m statememory.cli scan
```

A real scan updates StateMemory's current observed state and regenerates only approved files under `Generated/`, including the project dashboard/detail notes, workstation/runtime notes, setup history, and daily views.

StateMemory does not rewrite `Home.md`. To surface the live daily view in Obsidian, add this embed wherever you want it:

```markdown
![[Generated/Daily/Today]]
```

## Human-owned project organization

Project meaning is not inferred from source contents. Categories and workflow status live in a separate human-owned file:

```text
~/.config/logiclab/statememory/projects.json
```

An initial metadata file for the current workstation projects is included at `config/projects.initial.json`. Activate it once with:

```bash
mkdir -p ~/.config/logiclab/statememory
cp config/projects.initial.json ~/.config/logiclab/statememory/projects.json
```

The supported statuses are `active`, `paused`, `maintenance`, `cold`, and `archived`. Categories are free-form human labels such as `Core / Systems`, `Business`, `Tools`, `Science / Research`, and `Games / Interactive`.

When this file exists, StateMemory uses it only to organize generated Obsidian views. Changing a category or status does **not** create a `project_state_changed` event because organizational metadata is deliberately kept outside the observed machine state.

The generated project workspace adds category hubs under `Generated/Projects/Categories/`, groups the Dashboard by category, and shows category/status on each clickable project detail page. Obsolete generated category/detail notes are pruned only inside StateMemory-owned `Generated/Projects/Categories/` and `Generated/Projects/Details/`.

Use `--project-metadata PATH` for an alternate metadata file, or set `project_metadata_path` in the main StateMemory config.

## User-level automatic scans

The repository contains the approved user-level systemd service and timer under `systemd/user/`. The installer writes only those two files to `~/.config/systemd/user/`; it does not call `systemctl`, use `sudo`, or enable anything automatically.

Preview installation destinations without writing:

```bash
PYTHONPATH=src python3 -m statememory.systemd_install --dry-run
```

Install the two user unit files:

```bash
PYTHONPATH=src python3 -m statememory.systemd_install
```

After inspecting the installed files, activate login and 15-minute scans explicitly:

```bash
systemctl --user daemon-reload
systemctl --user enable logiclab-statememory-scan.service
systemctl --user enable --now logiclab-statememory-scan.timer
```

The oneshot service runs the same observation-only `statememory.cli scan` command used manually. The enabled service runs when the user session starts, while the timer starts one minute after activation and then runs again 15 minutes after each completed scan.
