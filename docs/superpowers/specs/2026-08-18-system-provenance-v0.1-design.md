# StateMemory System Provenance v0.1 Design

## Goal

Extend LogicLab StateMemory from PATH-oriented runtime observation into a durable, privacy-bounded **system provenance** layer for the workstation and its projects.

The system must answer, from local evidence:

- what development runtimes and project environments exist;
- where each instance lives;
- what manages it;
- which project owns it, when applicable;
- whether it is currently active on PATH or merely installed;
- when StateMemory first observed it, changed it, or observed it disappear;
- which bounded project environment descriptors changed alongside it;
- whether a scan had enough coverage to make a trustworthy removal determination.

The purpose is diagnosis, project tracking, dependency-change detection, and future setup reconstruction. It is not an autonomous package manager, repair engine, or shell-history recorder.

## Core invariant

**StateMemory observes provenance; it never creates provenance by changing the machine.**

Collectors may inspect bounded filesystem locations, known manifests, Git metadata, executable metadata, and safe version output. They must not install, update, remove, activate, select, repair, clean, move, or reconfigure runtimes, projects, packages, services, or repositories.

No collector may source shell startup files or execute an interactive/login shell to discover state.

## Time and evidence semantics

A live discovery timestamp means **first observed by StateMemory**, not necessarily the true installation time.

StateMemory may claim an earlier occurrence time only when a separate reconstruction source supports it, such as existing APT history reconstruction. Filesystem mtimes are not treated as authoritative installation timestamps.

This distinction must remain visible in the event model through the existing `observation_type`, `source`, and `confidence` fields.

## Relationship to existing StateMemory

System Provenance extends the existing live-observation pipeline rather than creating a parallel inventory database.

Existing event history remains authoritative and must be preserved. The existing `events` table continues to hold meaningful history. The existing `observed_states` table continues to hold current directly observed state. No destructive database reset is allowed.

Schema version 2 is sufficient for v0.1 unless implementation proves a schema change is necessary. New structured attributes live in existing JSON state payloads. If implementation discovers that a schema change is required, it must stop and introduce an explicit migration rather than silently changing table semantics.

The existing one-shot `statememory scan` command and user-level systemd timer remain the entry point. The systemd service must not be taught manager-specific PATH values; collectors must be capable of finding supported managed runtimes independently of an interactive shell.

The existing reconstructed APT package history remains the package-provenance source. System Provenance links to and summarizes that evidence rather than duplicating a second APT inventory subsystem.

## Provenance collector architecture

Runtime discovery becomes a set of independent, read-only collectors with a common result contract.

Each collector returns:

- `collector_id`: stable collector name;
- `complete`: whether the collector completed sufficiently to make absence/removal claims;
- `states`: zero or more normalized provenance states;
- a bounded error/status summary when incomplete.

Collectors are isolated. Failure of one collector must not prevent successful collectors from contributing observations or generated views.

A failed or incomplete collector may report degraded coverage, but **must not generate removal events for the namespace it owns**.

This collector boundary is intentionally extensible so later adapters such as Ollama model inventory, standalone Godot installations, container runtimes, or additional package managers can be added without changing the event model.

## v0.1 collectors

### 1. PATH runtime collector

Retain the existing bounded PATH scan and extend its known executable set to cover the workstation tooling expected during the next setup phase:

- Git
- Python 3
- Node
- npm
- rustc
- Cargo
- rustup
- uv
- GitHub CLI
- Ollama
- Godot

It records the executable instance actually visible to the scan process and provides the baseline for PATH-activation reconciliation.

PATH observation is no longer the sole source of installed runtime truth.

### 2. nvm collector

Inventory Node installations managed by nvm without sourcing `nvm.sh`.

Root resolution order:

1. explicit StateMemory configuration override, when supplied;
2. `NVM_DIR` when available to the scan process;
3. the standard nvm location derived from `XDG_CONFIG_HOME`, when set;
4. `~/.nvm`.

The collector inspects only bounded nvm installation locations and executable/version metadata. It must discover all installed Node versions, not merely the shell-selected version.

nvm itself is per-user and per-shell; StateMemory therefore treats manager inventory and PATH activation as separate facts.

### 3. uv-managed Python collector

Inventory Python installations managed by uv without requiring uv to be active on PATH.

Root resolution order:

1. explicit StateMemory configuration override;
2. `UV_PYTHON_INSTALL_DIR` when available;
3. `$XDG_DATA_HOME/uv/python` when `XDG_DATA_HOME` is set;
4. `~/.local/share/uv/python`.

The collector inspects bounded immediate installation children and their Python executable/version metadata. It must distinguish each uv-managed interpreter from the system Python and from project virtual environments.

### 4. rustup toolchain collector

Inventory installed rustup toolchains independently of the PATH proxies under Cargo's bin directory.

Root resolution order:

1. explicit StateMemory configuration override;
2. `RUSTUP_HOME` when available;
3. `~/.rustup`.

Installed toolchains are discovered beneath the rustup toolchain root. StateMemory records toolchain identity and safe `rustc`/`cargo` version metadata from the toolchain itself.

The `~/.cargo/bin` executables may be rustup proxies. Proxy visibility on PATH must not be confused with the existence or identity of an individual installed toolchain.

### 5. Project-local Python environment collector

For each project currently discovered directly beneath configured `projects_root`, inspect only conventional project-local virtual-environment roots:

- `.venv`
- `venv`

A directory counts as a Python environment only when bounded environment evidence exists, such as `pyvenv.cfg` and/or a Python executable in the conventional environment bin directory.

The collector records environment root, project name/path, Python executable path, resolved interpreter target when available, safe version output, scope=`project`, and manager/provenance hint when inferable.

An inactive project environment is still inventory state and must be retained.

The collector does not enumerate installed Python packages inside the environment in v0.1.

## Runtime identity

System provenance must distinguish an **installation instance** from an executable alias.

A stable normalized runtime state contains at least:

- `kind`: logical runtime/tool kind;
- `version`: safe observed version string;
- `manager`: `system`, `nvm`, `uv`, `rustup`, `venv`, or bounded fallback;
- `scope`: `system`, `user`, `project`, or `custom`;
- `source`: collector/provenance source;
- `install_root`: installation/environment/toolchain root when known;
- `executable_path`: executable used for observation;
- `real_path`: resolved executable target when available;
- `project`: owning project name when applicable.

PATH activation is derived scan context rather than installation identity. A current rendered/runtime view may show `active_on_path`, but that volatile flag **must not participate in the meaningful-change comparison used to create lifecycle events**. Switching shells, logging in again, or changing manager selection must not create fake installation-change history when the installed runtime itself is unchanged.

Identity rules must avoid two opposite errors:

1. `/bin/...` and `/usr/bin/...` aliases that resolve to the same system installation should not become duplicate runtime installations.
2. A project `.venv/bin/python` that ultimately resolves to a system or uv Python must **not** collapse into that base interpreter; the virtual environment is a distinct project-owned installation context.

Collector-specific installation roots therefore participate in identity. `real_path` alone is not a sufficient universal identity key.

Existing historical runtime events are not rewritten. Current-state alias migration/reconciliation may clean obsolete `observed_states` rows only when it can do so without inventing removal history.

## Project environment provenance

For each discovered project, StateMemory fingerprints only an allowlist of environment/dependency descriptors when present.

### Node

- `package.json`
- `package-lock.json`
- `.nvmrc`
- `.node-version`

### Python

- `pyproject.toml`
- `uv.lock`
- `requirements.txt`
- `.python-version`
- `.venv/pyvenv.cfg`
- `venv/pyvenv.cfg`

### Rust

- `Cargo.toml`
- `Cargo.lock`
- `rust-toolchain.toml`
- `rust-toolchain`

### Godot

- `project.godot`

For each descriptor StateMemory stores only:

- relative filename;
- file size;
- SHA-256 digest;
- bounded allowlisted runtime requirement fields when explicitly supported;
- project association.

The general rule is **fingerprint, do not archive contents**.

For v0.1, exact dependency graph/package-content storage is out of scope. A lockfile or manifest fingerprint change is sufficient to record that the project's environment definition changed. Git commit metadata provides the normal path to reconstruct committed file contents later.

When a small selector or manifest has a deliberately implemented safe parser, StateMemory may store an allowlisted requirement such as a Node/Python/Rust version selector. It must not persist arbitrary manifest fields, arbitrary URLs, credentials, tokens, scripts, or document/source text.

## Project-environment state and events

Project descriptor fingerprints are normalized into one current `project_environment` state per project.

Meaningful events:

- first bounded environment state: `project_environment_discovered`;
- fingerprint/runtime-requirement change: `project_environment_changed`;
- all bounded environment descriptors removed from an existing project: `project_environment_removed`.

The event details should identify which descriptor names changed, appeared, or disappeared, but should not embed file contents.

A Git worktree becoming dirty is still project-state evidence; environment fingerprints independently capture whether an allowlisted environment descriptor itself changed.

## Runtime and project lifecycle history

StateMemory v0.1 adds explicit disappearance history for directly observed current-state subjects.

### Runtime lifecycle

- `runtime_discovered`
- `runtime_state_changed`
- `runtime_removed`

### Project lifecycle

- `project_discovered`
- `project_state_changed`
- `project_removed`

### Project environment lifecycle

- `project_environment_discovered`
- `project_environment_changed`
- `project_environment_removed`

Removal events store the previous known state as `before_state` and `after_state=null`, then remove the subject from `observed_states`.

A removal event is permitted only after the authoritative collector for that subject completed successfully during that scan.

For projects, the project-root scan must itself complete successfully before project absence can become `project_removed`.

For project environments, both the project scan and project-environment collector must have sufficient coverage before absence can become a removal event.

If an entire project disappears after a successful project scan, StateMemory may record the project, its project-environment state, and its project-owned runtime environments as removed. Each removal represents a distinct previously observed subject and must occur only once.

## Coverage and failure semantics

A scan has per-collector coverage, not one global pass/fail flag.

Examples:

- PATH scan succeeds, nvm root is absent because nvm is not installed: nvm collector is complete with zero states.
- nvm root exists but cannot be read: nvm collector is incomplete; no nvm removals are emitted.
- one uv-managed interpreter fails its version command but its installation directory is readable: record the installation with `version=null` plus bounded status evidence rather than pretending it is absent.
- `projects_root` is temporarily unavailable: do not mark every project removed.

Generated provenance views must show current collector coverage so a human can distinguish `not installed` from `not successfully observed`.

Collector errors must be bounded and sanitized. They must not include arbitrary command output that could contain secrets.

## Meaningful-change rules

An unchanged scan creates no event history noise.

The following may produce meaningful change events:

- runtime installation appears;
- runtime version/manager/install-root metadata changes;
- runtime installation disappears after authoritative successful coverage;
- project appears, changes Git state, or disappears;
- project descriptor fingerprint set changes;
- project-local environment appears, changes, or disappears.

The following do not, by themselves, produce events:

- generated Markdown timestamps;
- collector ordering;
- equivalent executable aliases;
- PATH activation/deactivation of an otherwise unchanged managed runtime;
- shell/session selection changes that do not alter installed provenance.

Volatile presentation fields such as `active_on_path` must be excluded from event-bearing equality/hashing even when displayed in current generated views.

## Privacy and security boundary

Allowed observation remains bounded to:

- known runtime installation roots;
- executable file/path metadata;
- safe version commands with fixed argument arrays and no shell;
- project directory names/paths;
- known environment descriptor existence, size, digest, and specifically allowlisted parsed fields;
- bounded Git metadata already approved by StateMemory.

Forbidden:

- shell history;
- sourcing `.bashrc`, `.profile`, `.zshrc`, or equivalent startup files;
- browser history;
- clipboard or keystrokes;
- messages;
- secrets, passwords, API keys, tokens, or credential-bearing URLs;
- arbitrary project source/document contents;
- full dependency lockfile contents;
- arbitrary recursive filesystem inventory.

All subprocess calls use argument arrays with `shell=False`, finite timeouts, captured output, and no terminal prompting.

## Configuration

System Provenance introduces an optional `provenance` configuration block. Absence of the block uses safe defaults.

Conceptual shape:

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

Manager roots may have optional explicit overrides for nonstandard installations. User paths are expanded locally. No config value authorizes mutation.

The existing production config remains valid without manual migration.

## Generated Obsidian views

Add one StateMemory-owned page:

`Generated/Systems/System Provenance.md`

It summarizes:

- collector coverage;
- links to existing reconstructed package Setup History;
- system PATH-visible runtimes;
- all discovered nvm Node installations;
- all discovered uv-managed Python installations;
- all discovered rustup toolchains;
- project-local Python environments;
- project environment fingerprint status;
- recent provenance lifecycle events;
- links to runtime and project detail pages.

Existing `Generated/Systems/Kubuntu Workstation.md` should link to System Provenance rather than becoming a giant inventory dump.

Existing `Generated/Systems/Setup History.md` remains the human-readable APT reconstruction view and should link back to System Provenance.

Existing runtime detail pages must be able to represent multiple installation instances of one logical runtime. Existing project detail pages gain a bounded Environment/Provenance section showing descriptor fingerprints/requirements and project-owned environments.

All generated writes remain beneath configured `generated_root`.

## Scan result and CLI behavior

`statememory scan --dry-run` executes bounded discovery and reports counts/coverage but creates no database, events, current-state changes, or generated files.

A real scan returns at least the existing project/runtime/change/generated-file counts and may add provenance/coverage counts in a backward-compatible JSON shape.

The systemd timer continues to call the same scan command. No manager-specific systemd environment setup is required for standard installations.

## Reconstruction and diagnosis value

System Provenance v0.1 is designed to make future diagnosis possible without pretending to be a complete machine image.

A human or future read-only BEAR client should be able to determine facts such as:

- which Node versions StateMemory observed and which manager owned them;
- which Python interpreter a project-local environment was based around;
- whether a Rust toolchain existed independently of the rustup proxy;
- when an environment descriptor or lockfile changed;
- which Git commit was current around that change;
- whether a runtime later disappeared;
- whether apparent absence was trustworthy or caused by incomplete collector coverage;
- which package-install evidence came from reconstructed APT history versus direct live observation.

It does not promise byte-for-byte workstation restoration. It establishes the provenance ledger needed for later reconstruction tooling.

## Explicit v0.1 non-goals

The following are intentionally deferred behind the collector interface rather than mixed into this implementation:

- global npm package inventory;
- uv tool inventory;
- `cargo install` package inventory;
- pip/pipx package inventory;
- Ollama model inventory;
- container/image inventory;
- service configuration inventory;
- arbitrary application inventory outside approved runtime roots;
- automatic dependency-update recommendations;
- network checks for latest versions;
- vulnerability scanning;
- automatic repair/recreation;
- automatic install/update/remove actions.

These can become later provenance collectors without altering the core lifecycle/coverage model.

## Testing requirements

Implementation follows TDD.

Tests must cover at least:

1. PATH runtime behavior remains compatible and includes `uv`/`rustup` when present.
2. nvm discovers multiple installed Node versions while none is on PATH.
3. uv discovers multiple managed Python interpreters while uv is not on PATH.
4. rustup distinguishes proxy executables from installed toolchains.
5. project `.venv` remains distinct from its resolved base interpreter.
6. duplicate PATH/manager evidence reconciles to one installation state.
7. project descriptor digests are deterministic and contents are not stored.
8. unchanged scans create no events.
9. PATH activation changes alone create no runtime lifecycle event.
10. successful disappearance creates exactly one removal event and removes current state.
11. incomplete collector coverage never creates false removal events.
12. unavailable `projects_root` never removes every project.
13. metadata/current-state migration does not rewrite historical events.
14. dry-run performs no writes.
15. generated System Provenance view shows collector coverage and multiple runtime instances.
16. project detail views link project-owned environments/provenance.
17. existing production schema version 2 data remains readable and migrates safely if any implementation migration becomes necessary.
18. direct discoveries are labeled as observed rather than claiming an unsupported historical install time.

## Acceptance criteria

System Provenance v0.1 is complete when:

- automatic systemd scans can discover supported managed runtimes without relying on an interactive shell PATH;
- current StateMemory history remains intact;
- installed nvm, uv, rustup, and project-local Python environments are independently represented;
- project environment descriptors are fingerprinted without storing arbitrary contents;
- meaningful runtime/project/environment removals are durably logged;
- collector failure cannot manufacture removal history;
- PATH/session volatility does not manufacture installation-change history;
- unchanged scans remain quiet;
- Obsidian exposes a useful System Provenance page linked to projects, runtimes, and Setup History;
- all tests pass on the real Kubuntu checkout before any Node/nvm installation begins.

## Primary implementation references

The implementation must verify manager defaults against primary documentation at implementation time rather than relying on shell-profile assumptions:

- nvm README: `NVM_DIR`, per-user/per-shell behavior, and standard installation layout.
- uv official CLI/storage documentation: `UV_PYTHON_INSTALL_DIR`, `XDG_DATA_HOME`, and the default managed Python directory.
- rustup book: `RUSTUP_HOME`, `CARGO_HOME`, toolchain storage, and proxy behavior.
