# StateMemory V2 — V1 Parity and Personal Computer Scope

Status: active scope contract; migration gate complete
Verified promotion baseline: `0af273a` — `PASS=56 FAIL=0 SKIP=0`
Current rule: **Rust V2 is live; broaden only through bounded upstream-first observation profiles while preserving the StateMemory/BEAR authority boundary.**

## 1. Product boundary

StateMemory is a small local, observation-only provenance and history service.

It owns five things:

1. receive or observe bounded facts;
2. normalize those facts into typed state;
3. remember current state and meaningful changes;
4. qualify evidence with source, time, confidence, and coverage;
5. answer bounded read-only historical queries and rebuild disposable views.

StateMemory does not own action authority, conversation, current activity selection, learned procedures, search engines, game launchers, model runtimes, security scanners, or remote-control protocols.

System ownership remains:

| System | Responsibility |
| --- | --- |
| StateMemory | durable observed facts, provenance, history, rebuildable projections |
| BEAR | permissions, approvals, deterministic actions and execution |
| BJARKI Context | current machine/activity/project/workspace context |
| Allied Memory | reusable learned procedures, decisions, failures and fixes |
| TARS/BJARKI UI | conversation and human-facing organization/visualization |
| Upstream applications/services | authoritative live operational state for their own domain |

## 2. Promotion gate A — stable Python V1 parity

Rust V2 must match the accepted `development` Python implementation before new personal-computer profiles become promotion requirements.

### Already represented in Rust V2

| Python V1 capability | Rust V2 status |
| --- | --- |
| SQLite current-state/event persistence | implemented |
| APT history reconstruction | implemented |
| project/Git observation | implemented |
| PATH runtime observation | implemented |
| nvm managed Node discovery | implemented |
| uv managed Python discovery | implemented |
| rustup toolchain discovery | implemented |
| project-local Python environments | implemented |
| bounded descriptor fingerprinting | implemented |
| collector coverage semantics | implemented and hardened |
| targeted/live observation primitives | implemented |
| resident service lifecycle | implemented |
| local Unix IPC | implemented |
| StateMemory live event protocol | implemented |
| BEAR provenance validation/ingest | implemented |
| V1 snapshot compatibility | implemented |
| private path / observation safety rules | implemented |
| user-level systemd unit generation | implemented |
| dry-run / non-mutation behavior | implemented |
| read-only history/query surfaces | implemented and hardened |

### Stable V1 parity status

Stable Python `development` parity is **closed at locally verified checkpoint `359d80b` with `PASS=49 FAIL=0 SKIP=0`**.

The verified Rust surface includes:

- generated human-readable StateMemory views;
- project dashboard/detail/category views, including the no-metadata fallback;
- runtime detail views;
- Daily/Today and dated daily views;
- Setup History;
- System Provenance;
- generated BEAR presentation views;
- human-owned project metadata loading for category/status;
- generated-view cleanup/lifecycle behavior;
- generated-file ownership/safety rules proving human-owned notes are untouched; and
- deterministic Python ↔ Rust presentation comparison.

The migration gate is closed. Real-machine shadow comparison completed 13/13 equal runs, drift was reviewed, rollback evidence was captured, and Rust V2 was explicitly promoted and accepted live on September 21, 2026.

## 3. Promotion gate B — frozen Stage-0 work

The unmerged `integration/stage0-statememory-v1` branch contains useful candidate work, but it is not part of stable Python `development` and must not be silently counted as V1 parity.

Review after stable V1 parity:

- BJARKI Context baseline/event provenance ingest;
- durable Context consumer checkpointing;
- semantic generated Obsidian metadata/views;
- typed BEAR `application.launch` provenance;
- typed BEAR `game.launch` provenance;
- exact privacy allowlists for those user-action events.

The goal is to deliberately adopt, supersede, or archive this work rather than reinvent it.

## 4. Computer Map status

Computer Map is allowed to remain as an **experimental, read-only derived projection**.

It is not:

- a durable source of truth;
- a second StateMemory database;
- an authority boundary;
- a required V1-parity feature;
- a required promotion gate;
- a permanent ontology that future collectors must conform to.

Its current domain labels are provisional presentation choices. The underlying StateMemory observation/state/event model remains generic.

If the projection proves useful to BJARKI/TARS or a future visual UI, it can evolve there without forcing StateMemory storage to mirror the UI.

## 5. Personal-computer expansion profiles

After stable V1 parity, expand StateMemory through optional **collector profiles**. Profiles choose bounded adapters; they do not create separate databases or incompatible schemas.

Profiles may be combined.

### Work

Observe bounded facts useful for ordinary work:

- installed work applications and their package/source identity;
- default application handlers;
- printer/scanner availability;
- webcam/microphone availability;
- VPN/client/service availability without credentials;
- office/cloud-sync client health without document contents;
- mounted/removable work storage identity;
- application reliability/failure metadata where locally available.

### Development

Continue and extend the existing strongest profile:

- projects and Git;
- language runtimes/toolchains;
- virtual environments;
- manifests/lockfile fingerprints;
- Docker/Podman container/runtime inventory through upstream APIs;
- Dev Container identity;
- IDE/editor identity and bounded extension inventory where safe;
- build/test known-good checkpoints.

### Personal

Observe everyday computer organization without becoming surveillance:

- installed applications;
- recent/download artifact provenance from upstream KDE/XDG metadata where available;
- bounded file move/rename history only for explicitly selected locations;
- Bluetooth/device relationships without secrets;
- audio/display/power configuration fingerprints;
- backup/sync health;
- removable storage;
- media/file metadata only where explicitly supported, never arbitrary contents.

### Gaming

Observe launcher and compatibility provenance, not game management:

- Steam installation/library/game identity;
- Proton/Wine compatibility tools and per-game selection;
- Lutris/Heroic metadata through their owned state;
- controller identity;
- GPU/runtime context;
- mod-manager/profile fingerprints;
- save/config location existence and backup status, not contents;
- known-good game launch/configuration checkpoints.

### Education

Observe the computer setup used for learning, not student content:

- education/learning applications;
- course/project workspace identity when explicitly configured;
- language/runtime/tool requirements for school projects;
- browser/PDF/note-taking application availability, not browsing history or note contents;
- classroom/meeting peripherals;
- school file/sync locations and health without ingesting document contents;
- known-good environment checkpoints for coding/lab/course projects.

## 6. Upstream-first rule

Before writing a collector:

1. identify the application/OS component that already owns the live state;
2. prefer a stable API, D-Bus interface, documented local database/configuration, or standardized metadata;
3. collect only bounded facts needed for provenance/history;
4. retain custom observation only for historical relationships the upstream system does not preserve;
5. require healthy coverage before absence/removal becomes authoritative;
6. never store credentials, arbitrary documents, conversations, prompts/responses, unrestricted logs, terminal transcripts, browser history, clipboard contents, or secrets.

Examples:

```text
Baloo/KDE metadata -> artifact facts -> StateMemory history
Steam             -> game facts     -> StateMemory history
Podman/Docker     -> container facts-> StateMemory history
Ollama/llama.cpp  -> model facts    -> StateMemory history
NetworkManager    -> network facts  -> StateMemory history
PipeWire          -> audio facts    -> StateMemory history
```

StateMemory records the observation and change history; the upstream system remains authoritative for current operation.

## 7. Implementation order

1. Keep `5d0ada0` as the last verified code baseline until newer code passes the full local verifier.
2. Close stable Python V1 parity, beginning with project metadata + generated/rebuildable views.
3. Extend local verification to compare the Python and Rust presentation contracts where deterministic.
4. Review the frozen Stage-0 branch and deliberately port only the pieces that still belong.
5. Run Python V1 and Rust V2 in shadow mode on the real workstation and resolve semantic mismatches.
6. Only after parity is accepted, add personal-computer adapters in small profile-driven batches:
   - Work;
   - Development;
   - Personal;
   - Gaming;
   - Education.
7. Keep every new adapter upstream-first, observation-only, privacy-bounded, and independently coverage-qualified.

## 8. Definition of staying on track

A proposed StateMemory feature belongs when it answers one of these:

```text
What exists?
Where is it / what owns it?
What changed?
When did it change?
What source reported it?
Was the observation complete enough to trust absence?
What was the known-good state?
```

If the feature instead answers:

```text
What should I do?
May I do it?
Execute this.
Talk to me.
Teach me a learned procedure.
Render the whole operating-system UX.
Control another device.
```

it belongs primarily in BEAR, TARS/BJARKI, Allied Memory, or another upstream subsystem—not in StateMemory.
