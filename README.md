# LogicLab StateMemory

LogicLab StateMemory is a local-first, observation-only provenance and organizational memory layer for the LogicLab Kubuntu workstation.

It records bounded evidence about workstation setup, software/runtime changes, project and Git activity, development environments, and system provenance useful for diagnosis and future setup reconstruction. Human-readable views are generated into the LogicLab Obsidian vault.

StateMemory does **not** automatically install, remove, update, clean, move, repair, activate, execute, or reconfigure workstation resources.

## Current implementation status

**Rust V2 is the accepted live StateMemory implementation.** The live user service runs the promoted `statememoryd` binary from:

```text
~/.local/libexec/logiclab-statememory/statememoryd
```

Promotion followed stable Python V1 parity verification, a 13/13 zero-difference real-workstation shadow campaign, guarded rollback preparation, and successful post-promotion live scans. The canonical pre-promotion Rust code checkpoint passed the full local verifier with `PASS=56 FAIL=0 SKIP=0`.

The Python implementation under `src/statememory/` is intentionally preserved as the V1 regression/reference and rollback-era implementation. It is **not** the active service authority. Historical Python command examples below remain useful for regression, recovery, and contract comparison; new runtime development should target `v2/`.

Current development checks:

```bash
cargo build --manifest-path v2/Cargo.toml --locked
bash v2/tools/verify_local.sh
```

Current live-service checks:

```bash
systemctl --user status logiclab-statememory-observer.service --no-pager -l
systemctl --user status logiclab-statememory-scan.timer --no-pager -l
```


## StateMemory ↔ BEAR v1 boundary

The v1 integration keeps authority deliberately separated:

```text
Kubuntu → StateMemory observation + durable provenance → BEAR read-only evidence
BEAR → curated provenance → StateMemory → durable history / generated Obsidian views
```

- **BEAR remains operational and policy authority.**
- **StateMemory remains durable provenance/history authority.**
- StateMemory cannot grant BEAR capabilities, resources, profiles, tools, or actions.
- BEAR cannot command StateMemory in v1.
- There is no BEAR `scan-now` capability in v1.
- IPC is local Unix-domain only; no TCP, HTTP, LAN, or cloud listener is introduced.
- No root daemon is introduced.

Persistent StateMemory data stays under:

```text
~/.local/state/logiclab/statememory/
├── statememory.db
└── export/
    └── current-v1.json
```

Same-user runtime IPC stays under:

```text
$XDG_RUNTIME_DIR/logiclab/statememory/
├── live.sock
└── bear-provenance.sock
```

`live.sock` publishes bounded StateMemory evidence to BEAR. `bear-provenance.sock` accepts only typed, allowlisted, append-only BEAR provenance and exposes no StateMemory command surface.

## APT history reconstruction

StateMemory reconstructs package install, upgrade, remove, and purge events from APT history logs without running package-management commands.

Dry run:

```bash
PYTHONPATH=src python3 -m statememory.cli reconstruct-apt --dry-run
```

Import:

```bash
PYTHONPATH=src python3 -m statememory.cli reconstruct-apt
```

Repeating the import is idempotent. Human-readable history summary:

```bash
PYTHONPATH=src python3 -m statememory.cli history --summary
```

Explicit overrides such as `--database`, `--apt-log`, `--apt-dir`, `--utc-offset`, `--history-start`, and `--config` remain available for testing and recovery.

## Scheduled full observation scan

A bounded full scan observes configured projects/Git state, PATH-visible development runtimes, managed runtime installations, project-local Python environments, and approved environment descriptors.

Preview without writing state:

```bash
PYTHONPATH=src python3 -m statememory.cli scan --dry-run
```

Run one scan:

```bash
PYTHONPATH=src python3 -m statememory.cli scan
```

The deeper scan remains the **15-minute reconciliation/backstop**. It stores only new or meaningfully changed state and regenerates approved files under `Generated/`.

## Resident live observer

Run the local resident observer manually:

```bash
PYTHONPATH=src python3 -m statememory.cli observe
```

The resident process:

- watches only bounded approved project/Git/runtime-manager paths;
- debounces supported changes before targeted re-observation;
- ignores StateMemory's own generated/export writes so it cannot create a feedback loop;
- persists meaningful changes before publishing live events;
- refreshes the atomic `current-v1.json` snapshot;
- serves the local `live.sock` StateMemory → BEAR stream;
- serves the separate local `bear-provenance.sock` BEAR → StateMemory ingestion stream;
- regenerates BEAR Obsidian presentation after durable BEAR provenance advances;
- closes watcher and sockets cleanly on SIGTERM or Ctrl+C.

The observer is user-level, local-only, observation-only, and remains useful when BEAR is stopped or not installed.

Optional bounded path overrides are available for testing/recovery:

```bash
PYTHONPATH=src python3 -m statememory.cli observe \
  --database /path/to/statememory.db \
  --projects-root /path/to/Projects \
  --generated-root /path/to/Generated
```

## Protocol and freshness model

The v1 contract uses:

- atomic UTF-8 JSON snapshot: maximum 8 MiB;
- StateMemory live NDJSON event: maximum 64 KiB;
- BEAR provenance NDJSON event: maximum 64 KiB;
- provenance ACK: maximum 4 KiB;
- `delivery_mode`: `live_watched` or `periodic`;
- `coverage_status`: `healthy`, `degraded`, or `unavailable`;
- durable monotonic StateMemory event revisions;
- at-least-once transport with idempotent exactly-once durable persistence for BEAR `event_id` values.

Freshness is based primarily on collector coverage health rather than the age of an unchanged fact. The scheduled 15-minute periodic collectors remain current for 20 minutes, providing five minutes of scheduling slack.

## System Provenance collectors

The bounded collectors include, when configured/available:

- PATH-visible Git, Python, Node/npm, Rust/Cargo/rustup, uv, GitHub CLI, Ollama, and Godot evidence;
- Node installations beneath the resolved nvm root without sourcing `nvm.sh`;
- uv-managed Python installations;
- rustup-managed toolchains;
- conventional project-local Python environments named `.venv` or `venv`;
- approved project environment/dependency descriptors by filename, size, SHA-256, project association, and explicitly allowlisted runtime requirements.

A direct discovery timestamp means **first observed by StateMemory**, not a claimed historical installation time.

### Descriptor/privacy boundary

The general rule is **fingerprint, do not archive contents**.

StateMemory may retain bounded structural facts such as descriptor names, sizes, SHA-256 digests, project/runtime paths, and explicit runtime-version selectors. It does not retain arbitrary source/document contents, dependency-lock contents, prompts, AI responses, full conversations, terminal transcripts, stdout/stderr streams, shell/browser/clipboard/message history, credentials, API keys, tokens, cookies, private keys, authorization headers, or unrestricted environment values.

BEAR provenance receives the same layered filtering: the producer emits only curated event classes and StateMemory validates an exact per-event field allowlist again before persistence.

## Lifecycle and coverage semantics

Removal history is emitted only when the authoritative collector completed with sufficient coverage. If a project or runtime-manager source cannot be observed, StateMemory retains prior evidence and marks coverage honestly rather than manufacturing removal events.

PATH activation is treated as volatile presentation context. Making an already-installed runtime visible or invisible on PATH does not create fake installation history.

## Provenance configuration

Configuration remains optional. Safe defaults are used when no `provenance` block is present.

Example `~/.config/logiclab/statememory/config.json`:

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

Each runtime manager may receive an explicit `root` for a nonstandard installation. Otherwise StateMemory follows the same environment/XDG/home root rules as the collector itself. Configuration never authorizes mutation.

## Generated Obsidian presentation

Generated pages are disposable views, never the database. Deleting a supported generated page does not delete history; regeneration rebuilds it from StateMemory's durable data.

StateMemory writes only inside the configured `Generated/` tree. Human-owned vault paths remain untouched.

Important generated views include:

```text
Generated/
├── Dashboard.md
├── Systems/
│   ├── Kubuntu Workstation.md
│   ├── System Provenance.md
│   ├── BEAR Runtime.md
│   ├── Resource Authority.md
│   └── Performance Baselines.md
├── Provenance/
│   ├── Timeline.md
│   ├── Recent Changes.md
│   ├── BEAR Events.md
│   └── Configuration Changes.md
└── Projects/
    └── generated project views
```

StateMemory does not rewrite `Home.md`. To surface the daily view manually:

```markdown
![[Generated/Daily/Today]]
```

## Human-owned project organization

Project meaning/category/status is kept separately from observed machine state in:

```text
~/.config/logiclab/statememory/projects.json
```

An initial metadata file is included at `config/projects.initial.json`:

```bash
mkdir -p ~/.config/logiclab/statememory
cp config/projects.initial.json ~/.config/logiclab/statememory/projects.json
```

Supported workflow statuses are `active`, `paused`, `maintenance`, `cold`, and `archived`. Categories are human-defined labels. Changing organization metadata does not create a machine-state change event.

## User-level systemd installation

The repository contains exactly three approved user-level units under `systemd/user/`:

```text
logiclab-statememory-observer.service
logiclab-statememory-scan.service
logiclab-statememory-scan.timer
```

The installer **only writes these user unit files**. It never invokes `sudo`, `systemctl`, enables units, or starts services automatically.

Preview destinations:

```bash
PYTHONPATH=src python3 -m statememory.systemd_install --dry-run
```

Install the user unit files:

```bash
PYTHONPATH=src python3 -m statememory.systemd_install
```

Inspect them before activation:

```bash
cat ~/.config/systemd/user/logiclab-statememory-observer.service
cat ~/.config/systemd/user/logiclab-statememory-scan.service
cat ~/.config/systemd/user/logiclab-statememory-scan.timer
```

Then explicitly activate them:

```bash
systemctl --user daemon-reload
systemctl --user enable --now logiclab-statememory-observer.service
systemctl --user enable logiclab-statememory-scan.service
systemctl --user enable --now logiclab-statememory-scan.timer
```

Verify the resident observer and periodic backstop:

```bash
systemctl --user status logiclab-statememory-observer.service --no-pager -l
systemctl --user status logiclab-statememory-scan.timer --no-pager -l
ls -l "$XDG_RUNTIME_DIR/logiclab/statememory/"
ls -l ~/.local/state/logiclab/statememory/export/current-v1.json
```

The observer service uses `Restart=on-failure` with a bounded restart rate. The scan service remains the same observation-only one-shot command, while the timer preserves the 15-minute reconciliation cadence.
