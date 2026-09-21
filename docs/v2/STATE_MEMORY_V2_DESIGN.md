# StateMemory V2 — Rust Architecture and Migration Design

Status: **V1 parity at f36fbcf; Core at bb4ba8c; Developer at 95e52d9; historical at acba868; grouped at 4e387e6; failure at 43d634b; pre-failure at a9cc1f8; recovery at 2e02448; incidents at 74061c3; read-only queries at 15309cd; invalid-checkpoint non-mutation at 133246b; Developer authoritative-empty hardening at 5d0ada0; upstream-first source mapping active**
Branch: `v2/rust-foundation`
V1 behavioral authority: Python implementation on `development`

## 1. Purpose

StateMemory V2 evolves LogicLab StateMemory from a developer-workstation provenance recorder into BJARKI's local historical state and diagnostic memory for the whole computer.

V2 is a Rust rewrite, but it is **not** a semantic reset. V1's authority, privacy, provenance, freshness, coverage, storage, and BEAR-boundary rules remain the migration baseline unless an explicit V2 design amendment changes them.

StateMemory remains:

- local-first;
- observation-only;
- same-user;
- non-authoritative for computer mutation;
- provenance-oriented rather than surveillance-oriented;
- explicit about unavailable/degraded collector coverage;
- bounded in what it stores and publishes.

StateMemory does not gain execution authority. BEAR remains operational/policy authority.

## 2. Permanent boundary

```text
Kubuntu / KDE / applications / developer tools / games
                         |
                         v
                 StateMemory V2
           observe / normalize / persist
            correlate historical state
                         |
              +----------+----------+
              |                     |
              v                     v
        current snapshot       durable history
              |                     |
              +----------+----------+
                         |
                         v
                       BEAR
              read-only curated evidence
                         |
                         v
                       TARS
        explanations / troubleshooting / UI
```

StateMemory records what was observed.
BEAR decides what may be done.
TARS communicates with the user.
Allied Memory stores durable human/AI knowledge and decisions.

## 3. Migration rule: contracts before collectors

V2 must first achieve behavioral parity for existing V1 contracts before V2-only ingestion is promoted.

During migration, the Python implementation is the reference oracle.

Where practical, the same fixtures and scenarios must be executed against both implementations and compared for:

- normalized event semantics;
- SQLite durable state;
- monotonic revisions;
- current snapshot representation;
- coverage/freshness status;
- BEAR provenance validation;
- NDJSON framing and limits;
- idempotency;
- privacy/redaction behavior;
- inotify/debounce behavior;
- lifecycle and clean shutdown behavior.

The Rust implementation does not replace the active V1 service until parity gates pass.

## 4. Rust V2 architecture

Initial crate: `statememory-v2`
Primary daemon binary: `statememoryd`

Target modules:

```text
v2/src/
  lib.rs
  main.rs
  config/
  model/
  storage/
  coverage/
  privacy/
  snapshot/
  ipc/
  lifecycle/
  observer/
  collectors/
      core/
      desktop/
      developer/
      gaming/
  checkpoints/
  correlation/
  views/
```

## 4.1 Upstream-first observation rule

Before adding any StateMemory collector, identify whether the operating system, desktop environment, application, package manager, runtime manager, game launcher, model runtime, or standardized local API already exposes the fact.

Priority order:

1. stable local API or D-Bus interface;
2. documented local application database/configuration format;
3. desktop/package/runtime metadata designed for machine inspection;
4. bounded filesystem observation only when upstream state does not preserve the historical relationship StateMemory needs;
5. custom probing as a last resort.

StateMemory should normalize, correlate, retain bounded history, represent coverage, and expose human/model-friendly relationships. It should not duplicate an upstream search index, package database, game library, runtime inventory, or model server merely to own the data.

An upstream source remains authoritative for its current state. StateMemory becomes authoritative only for its own observations: when a fact was observed, which upstream source reported it, how coverage was qualified, and how safe normalized relationships changed over time.

See `docs/v2/UPSTREAM_SOURCE_MAP.md` for the evolving domain source map.

### 4.1 Core model

All collectors produce typed normalized observations rather than writing storage directly.

Conceptual pipeline:

```text
source
  -> collector
  -> Observation
  -> privacy validation
  -> normalization/deduplication
  -> persistence
  -> revision advance
  -> current state update
  -> snapshot publication
  -> bounded live event
```

Collectors must report both evidence and collector coverage.

Absence of evidence is not evidence of absence.

### Computer Map projection

The Computer Map is an **experimental** read-only projection over normalized StateMemory facts, not a second persistence layer. It is not a promotion gate, durable authority surface, or permanent ontology.

Its current provisional presentation vocabulary is:

```text
core
desktop
artifacts
development
gaming
ai
```

A domain may exist in the map before its adapter is implemented. In that case the domain must report unavailable coverage with an explicit reason rather than disappearing from the schema or pretending to be empty.

Computer Map v0.1 populates Core and Development from existing StateMemory state. Desktop, Artifact, Gaming, and AI adapters are the next upstream-first expansion points defined in `docs/v2/UPSTREAM_SOURCE_MAP.md`.

## 5. Profiles

V2 introduces profile-aware ingestion. Profiles control which bounded collectors are enabled; they do not weaken privacy rules.

Profiles may be combined. After stable Python V1 parity, the personal-computer profile set should be framed around Work, Development, Personal, Gaming, and Education. Profiles enable bounded collectors; they do not create separate persistence models.

### 5.1 Core

Enabled for every V2 installation.

Planned evidence:

- OS release and kernel;
- boot/session identity and meaningful changes;
- package/application install, update, remove history;
- important user-service health/failure state;
- hardware identity and meaningful hardware changes;
- storage devices, filesystems, mount state, and capacity trends;
- graphics adapter and driver/runtime state;
- network interfaces and bounded configuration state;
- display/audio/peripheral identity;
- power/battery/thermal health where locally available;
- current desktop environment/runtime identity.

### 5.2 Personal Desktop

For ordinary desktop use.

Planned evidence:

- monitor layout/scaling and major display-setting fingerprints;
- default application handlers;
- printer/scanner availability/configuration;
- webcam/microphone availability;
- Bluetooth pairing identity without secrets;
- configured Wi-Fi identity without credentials;
- removable-drive history;
- power/sleep configuration fingerprints;
- accessibility setting fingerprints;
- application reliability/crash counts where supported;
- backup/sync-client health state without ingesting user content.

### 5.3 Developer

Extends V1 developer provenance.

Planned evidence:

- Git repositories, branches, commits, worktrees and submodules;
- runtime/toolchain versions;
- virtual environments;
- dependency and lockfile fingerprints;
- SDK/compiler/debugger/build-tool versions;
- containers/images/compose topology;
- local development-service identity and bounded port ownership;
- IDE/editor extension identity;
- build and test checkpoints;
- schema migration identity;
- CI configuration fingerprints;
- known-good project environments.

No arbitrary source file contents, terminal transcripts, prompts, environment secrets, or unrestricted logs are stored by default.

### 5.4 Gaming

Planned evidence:

- Steam installation/runtime identity;
- installed-game identity and update/install/remove history;
- Proton/Wine/compatibility-tool versions and per-game selection;
- prefix identity and lifecycle;
- GPU driver, Vulkan/OpenGL runtime state;
- controller identity and mapping/profile fingerprints;
- resolution/refresh/HDR/VRR state relevant to known-good game launches;
- launcher result/failure classification where safely observable;
- shader-cache identity/state where useful;
- mod-manager/profile fingerprints, not mod contents;
- save-location existence and backup status, not save contents;
- bounded thermal/performance state around explicitly observed sessions;
- known-good per-game configuration checkpoints.

## 6. Known-good checkpoints

V2 makes a successful configuration state first-class.

A checkpoint records a bounded set of state references proven to work at a specific time.

Examples:

```text
project checkpoint:
  project_id
  git_commit
  toolchain fingerprints
  dependency fingerprints
  test/build result
  observed_at
  status = known_good
```

```text
game checkpoint:
  game_id
  compatibility_tool
  graphics runtime/driver fingerprint
  display mode fingerprint
  mod-profile fingerprint
  launch result
  observed_at
  status = known_good
```

Checkpoints must reference facts already allowed by privacy policy. They do not authorize collection of otherwise prohibited content.

## 7. Historical correlation

V2 may compute deterministic historical relationships, but must distinguish correlation from causation.

Primary diagnostic query:

> What changed since this last worked?

The correlation layer should be able to return:

- last known-good checkpoint;
- relevant state changes after that checkpoint;
- first observed failure/degradation;
- source and timestamp for every candidate change;
- collector coverage limitations.

It must not assert that a temporal predecessor caused a failure unless supported by a stronger deterministic rule or explicit evidence.

## 8. V1 compatibility requirements

The following V1 concepts remain migration-critical:

- `~/.local/state/logiclab/statememory/` as the durable state root unless migration design changes it explicitly;
- SQLite as durable local history;
- atomic current snapshot publication;
- local Unix-domain IPC;
- no TCP/LAN/cloud listener by default;
- bounded NDJSON message sizes;
- monotonic event revisions;
- at-least-once transport with idempotent durable handling where applicable;
- coverage states that distinguish healthy, degraded and unavailable;
- explicit delivery/source provenance;
- append-only validated BEAR provenance ingestion;
- no BEAR command surface exposed through StateMemory;
- generated human-readable views are disposable presentation, never database authority.

V2 may version schemas/protocols, but must provide an explicit compatibility or migration path.

## 9. Privacy invariants

StateMemory V2 records structural evidence and change provenance, not a general activity stream.

Prohibited by default:

- browser history or page contents;
- email/message/chat contents;
- clipboard contents;
- keystrokes;
- screenshots or screen recording;
- arbitrary document/source contents;
- unrestricted shell history;
- unrestricted stdout/stderr;
- passwords;
- API tokens;
- cookies;
- private keys;
- authorization headers;
- Wi-Fi credentials;
- arbitrary environment variable values;
- save-game contents.

Where a file matters structurally, prefer metadata such as path class, size, type, version selector and cryptographic fingerprint over contents.

## 10. Resource model

V2 is intended to run continuously as a lightweight user-level daemon.

Requirements:

- bounded queues;
- bounded event/message sizes;
- per-collector timeout/cancellation;
- debounce/coalescing for noisy sources;
- no unbounded task spawning;
- explicit backpressure behavior;
- graceful SIGTERM/Ctrl+C shutdown;
- no root daemon;
- no automatic privilege escalation;
- expensive reconciliation collectors scheduled separately from cheap live observation.

Rust is selected because V2 is becoming a persistent multi-collector workstation daemon with filesystem, database, IPC and concurrent lifecycle responsibilities.

## 11. Migration phases

### Phase 0 — Rust foundation
- crate/workspace boots;
- typed config/model foundations;
- deterministic test harness;
- no production service replacement.

### Phase 1 — V1 contract parity
Port:
- storage/schema access;
- coverage model;
- privacy validation;
- snapshot writer;
- Unix IPC;
- BEAR provenance ingest;
- lifecycle;
- core observer/debounce path.

Exit gate: parity suite demonstrates compatible behavior for the agreed V1 contract surface.

### Phase 2 — Existing developer collectors
Port V1 developer/runtime/package collectors without broadening semantics.

Exit gate: V2 can reproduce V1's developer-workstation evidence on the same machine/fixtures.

### Phase 3 — Core PC profile
**Status: locally verified at `bb4ba8c` with `PASS=29 FAIL=0 SKIP=0`.**

Add hardware, graphics, storage, network, desktop, peripherals, service reliability and health collectors.

Phase 3 changes must preserve the verified V1 compatibility surface and create new explicit verification debt rather than weakening the parity baseline.

V2-only evidence is persisted through additive `v2_*` extension tables with an independent revision counter and `current-v2.json` projection. The V1 `schema_version`, `events`, `observed_states`, revision counter, and `current-v1.json` remain compatibility surfaces and are not repurposed for Phase 3 data.

Phase 3 publication is guarded twice: V2 storage rejects prohibited secret/unique-identifier fields before persistence, and the V2 snapshot protocol recursively validates privacy, type, timestamp, size, depth, and record-count bounds before atomic publication. Dynamic health values such as temperature, battery percentage, and pressure averages refresh current state without creating history events when they are the only change.

### Phase 4 — Developer V2 profile
**Status: first slice locally verified at `95e52d9` with `PASS=35 FAIL=0 SKIP=0`.**

Add containers, richer build/test/toolchain state and known-good project checkpoints.

Initial implementation rules:

- new Developer evidence lives only in the isolated V2 namespace;
- V1 project paths may be used locally to locate allowlisted structural descriptors but are not copied into Developer V2 evidence;
- Dockerfile/Compose/devcontainer/build descriptors are fingerprinted, not ingested;
- known-good checkpoints require explicit success evidence and store bounded hashes/references;
- runtime references inside checkpoints are opaque IDs plus safe labels, not executable paths;
- checkpoint comparison reports deterministic temporal/state differences and explicitly does not infer causation.

### Phase 5 — Gaming profile
Add Steam/Proton/Wine/GPU/controller/game state and known-good gaming checkpoints.

### Phase 6 — Historical diagnostics
**Status: Developer authoritative-empty hardening locally verified at canonical checkpoint `5d0ada0` with `PASS=39 FAIL=0 SKIP=0`; deeper Developer diagnostics are paused while Desktop/Artifact/Gaming/AI surfaces are rebalanced upstream-first.**

Add deterministic timeline correlation and the `what changed since this last worked?` query surface.

Initial implementation:

- `project-diagnose` anchors on the latest explicit known-good project checkpoint;
- current hash-level checkpoint diff and post-checkpoint event history are reported separately but together;
- relevant V1 and V2 events are merged chronologically and bounded;
- every candidate carries a durable event ID, source stream, timestamp, event type, subject, and source;
- path-bearing runtime subjects are sanitized before presentation;
- current coverage gaps are surfaced explicitly;
- temporal adjacency is labeled as candidate context only; causation remains `not-inferred`.

Grouped diagnostic evidence is derived deterministically from those same facts. Grouping exists only to make the evidence understandable to downstream consumers such as TARS/BJARKI; it does not rank suspects or infer probability. Groups retain durable event references, source provenance, bounded signals, and first/last observed timestamps.

Failure-boundary observations are separate from candidate changes. A bounded project outcome may record only build/test + failed/degraded + timestamp + a safe source label. The earliest valid outcome after the known-good checkpoint becomes the first observed failure/degradation boundary. Outcome events are endpoints for the diagnostic window, never candidate causes.

Pre-failure windows are optional derived views over existing evidence. They are independently queried within a caller-selected bounded interval before the first failure so ordinary timeline truncation cannot hide near-failure candidates. Window membership is temporal only and does not imply greater likelihood or causal weight.

Recovery correlation is an explicitly historical view. Current diagnosis remains anchored to the latest known-good checkpoint. A caller may instead select an older checkpoint ID to replay a completed incident; the first later explicit known-good checkpoint after the first failure becomes the observed recovery boundary. Evidence between failure and recovery is temporal context only and does not identify a fix.

Incident indexing is a derived read-only view over known-good checkpoints and bounded project outcome events. It does not create a parallel incident store. Each checkpoint interval can yield at most one incident, anchored by the first failure/degradation in that interval; the next known-good checkpoint marks observed recovery, while an unclosed latest interval remains open.

Query-only SQLite access is enforced at the connection boundary. Read helpers and diagnostic/history surfaces open existing databases with SQLite read-only flags and `query_only` enabled; they must never create a database or gain mutation capability as a side effect of inspection. Writable connections remain confined to explicit persistence paths.

Checkpoint persistence is also mutation-gated: argument validation and V1 project/evidence resolution must succeed before V2 extension initialization. Invalid or nonexistent project checkpoint requests must not create V2 schema state.

Developer removal authority is coverage-gated. The current V1 project-row set is not treated as authoritative unless the V1 `projects` collector reports healthy coverage. Missing/degraded/unavailable project coverage may contribute partial evidence but cannot prove absence or authorize removal of previously persisted Developer state. Healthy zero-project coverage is the explicit authoritative-empty case.

### Phase 7 — Stable Python V1 parity and promotion
**Parity status: locally verified at `359d80b` with `PASS=49 FAIL=0 SKIP=0`.** Stable Python `development` parity now includes rebuildable generated views, human-owned project metadata, generated-view lifecycle/ownership safety, BEAR presentation, and deterministic Python↔Rust presentation comparison.

The remaining promotion gate is operational rather than feature parity: run Python V1 and Rust V2 in repeated isolated shadow/comparison mode on the real workstation, review any drift, migrate durable state only if evidence requires it, and explicitly switch the user service to `statememoryd` only after the shadow evidence is accepted.

V1 remains active and recoverable until V2 promotion evidence is accepted.

## 12. Non-goals

V2 does not become:

- an AI memory database;
- a vector store for conversations;
- a keylogger/activity recorder;
- a general telemetry cloud;
- a shell agent;
- a package manager;
- a remediation daemon;
- BEAR;
- TARS;
- an autonomous optimization system.

## 13. Definition of V2 success

StateMemory V2 is successful when a user can ask BJARKI questions such as:

- What changed on my computer since yesterday?
- What changed since Bluetooth last worked?
- Why might this game have stopped launching?
- What was different the last time this project passed all tests?
- Did this application disappear, or could StateMemory simply not inspect it?
- Which driver/runtime/toolchain changes happened immediately before this failure?

and the answer can be built from bounded, timestamped, source-backed local evidence rather than model guesswork.
