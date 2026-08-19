# LogicLab StateMemory

LogicLab StateMemory is a local-first organizational memory layer for this Kubuntu workstation.

Its purpose is to remember and organize:

- workstation setup history
- software and runtime changes
- development environment locations
- project and Git activity
- daily work context
- system and project provenance needed for diagnosis and future setup reconstruction

StateMemory is observation-only.

It does not automatically install, remove, update, clean, move, repair, activate, or reconfigure workstation resources.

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

StateMemory observes project/Git state under the configured `projects_root`, PATH-visible development runtimes, managed runtime installations, project-local Python environments, and a bounded allowlist of project environment descriptors. It stores only new or meaningfully changed state, so an unchanged scan produces no history event. Git status filenames and arbitrary project contents are not persisted.

Preview a scan without creating state or generated files:

```bash
PYTHONPATH=src python3 -m statememory.cli scan --dry-run
```

Run one observation pass:

```bash
PYTHONPATH=src python3 -m statememory.cli scan
```

A real scan updates StateMemory's current observed state and regenerates only approved files under `Generated/`, including the project dashboard/detail notes, workstation/runtime notes, setup history, daily views, and `Generated/Systems/System Provenance.md`.

StateMemory does not rewrite `Home.md`. To surface the live daily view in Obsidian, add this embed wherever you want it:

```markdown
![[Generated/Daily/Today]]
```

## System Provenance v0.1

System Provenance expands StateMemory from a PATH-oriented runtime snapshot into a bounded provenance ledger. It is designed to answer what runtime/environment instances StateMemory can currently observe, where they live, what manages them, which project owns them when applicable, what environment descriptors changed, and whether an apparent disappearance was observed with enough coverage to trust it.

The v0.1 collectors cover:

- PATH-visible Git, Python 3, Node, npm, rustc, Cargo, rustup, uv, GitHub CLI, Ollama, and Godot executables when present
- all Node installations beneath the resolved nvm installation root without sourcing `nvm.sh`
- uv-managed Python installations without requiring uv to be active on PATH
- installed rustup toolchains independently of the `~/.cargo/bin` proxy executables
- conventional project-local Python environments named `.venv` or `venv`
- approved project environment/dependency descriptors by filename, size, SHA-256 digest, and explicitly allowlisted runtime requirements

A direct discovery timestamp means **first observed by StateMemory**. It is not presented as the true historical installation time unless a separate reconstruction source, such as APT history, supports that earlier time.

### Project descriptor privacy boundary

The descriptor allowlist includes Node, Python, Rust, and Godot environment files such as `package.json`, lockfiles, `.nvmrc`, `pyproject.toml`, `.python-version`, Cargo manifests/locks, Rust toolchain selectors, `pyvenv.cfg`, and `project.godot`.

The general rule is **fingerprint, do not archive contents**. StateMemory stores descriptor names, sizes, SHA-256 digests, project association, and only explicitly supported requirement fields such as Node/Python/Rust version selectors. It does not store arbitrary manifest fields, scripts, dependency lockfile contents, source/document contents, credentials, tokens, shell history, browser history, clipboard contents, messages, or keystrokes.

### Lifecycle and coverage semantics

StateMemory records meaningful runtime/project/environment discoveries, changes, and removals. Removal history is emitted only when the authoritative collector successfully completed that scan. If a manager root or `projects_root` cannot be observed, StateMemory reports degraded coverage and retains the prior current state rather than manufacturing removal events.

PATH activation is treated as volatile presentation context. Selecting a different shell/runtime or making an already-installed managed runtime visible/invisible on PATH updates current context but does not create fake installation-change history by itself.

### Provenance configuration

The existing StateMemory configuration remains valid without adding a provenance block. The CLI uses safe bounded defaults. Optional overrides live under `provenance` in `~/.config/logiclab/statememory/config.json`:

```json
{
  "provenance": {
    "runtime_managers": {
      "nvm": {"enabled": true},
      "uv": {"enabled": true},
      "rustup": {"enabled": true}
    },
    "project_environments": {
      "enabled": true,
      "names": [".venv", "venv"]
    },
    "project_descriptors": true
  }
}
```

Each manager may also receive an explicit `root` path for a nonstandard installation. When no override is supplied, StateMemory follows the manager's normal environment/XDG/home location rules. Configuration changes never authorize mutation.

### Obsidian provenance view

`Generated/Systems/System Provenance.md` shows current collector coverage, observed runtime installations, PATH activation, manager/scope/install roots, project-local environments, project descriptor fingerprints/requirements, recent provenance lifecycle events, and links back to Setup History, runtime details, and project details.

`Kubuntu Workstation.md` remains a compact PATH-visible workstation view. Managed/inactive installations stay in System Provenance instead of turning the workstation page into a giant inventory dump.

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
