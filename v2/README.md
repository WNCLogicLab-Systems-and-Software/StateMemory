# StateMemory Rust workspace

This directory contains the production Rust implementation of StateMemory.

Rust V2 completed stable Python V1 parity, repeated real-machine shadow comparison, guarded service promotion, optional-source hardening, and a separate guarded periodic `scan` → `reconcile` promotion. The live service now runs the promoted Rust binary for both resident observation and scheduled unified reconciliation. Python V1 is preserved only as regression/reference and historical recovery code.

## Current foundation

- Rust package: `statememory-v2`
- daemon binary: `statememoryd`
- version: `2.0.0-alpha.0`
- authority: observation-only
- default profile: `core`
- optional profile vocabulary: personal desktop, developer, gaming

## Implemented parity surface

The branch now contains Rust implementations for:

- V1 coverage/delivery enums and records;
- bounded snapshot/live-event/BEAR protocol validation;
- V1 secret-prone BEAR field rejection and event allowlists;
- SQLite schema v3 initialization and migration;
- deterministic event identity and revision tracking;
- observed-state and collector-coverage persistence;
- V1 bounded `current-v1.json` projection and atomic publication;
- same-user Unix IPC runtime-directory and `SO_PEERCRED` checks;
- typed/idempotent BEAR provenance ingestion and ACK framing;
- lifecycle/removal reconciliation;
- Linux inotify observation and debounce routing;
- resident/targeted observation foundations;
- bounded project discovery and Git state;
- PATH runtime inventory;
- nvm-managed Node inventory;
- uv-managed Python inventory;
- rustup toolchain inventory;
- project-local Python environment inventory;
- stable runtime installation identity and evidence reconciliation;
- bounded project descriptor fingerprints and requirement selectors;
- targeted refresh for projects, descriptors, project environments, nvm, uv, and rustup;
- reconstructed APT install/upgrade/remove/purge history with oldest-to-newest log discovery;
- idempotent reconstructed-event import with history cutoffs;
- V1-style full periodic scan orchestration, including coverage-aware removals and PATH deactivation semantics;
- V1-compatible JSON configuration/default paths;
- bounded `statememoryd scan`, `reconstruct-apt`, and resident `observe` commands;
- bounded StateMemory→BEAR live event Unix socket with per-client backpressure;
- observation-only resident service assembly with live and BEAR provenance sockets;
- explicit user-systemd unit generation/install that never enables or starts units automatically.

These are now the promoted live implementations. The Python V1 source remains preserved for regression comparison and historical recovery.

The scope/promotion contract is in `docs/v2/V1_PARITY_AND_PERSONAL_COMPUTER_SCOPE.md`. Stable Python V1 parity comes before broad personal-computer expansion. After parity, collectors remain upstream-first as described in `docs/v2/UPSTREAM_SOURCE_MAP.md`.

## Verified V1-parity checkpoint

Commit `f36fbcf` is the first locally verified Rust V2 parity baseline.

On September 20, 2026, the full local verification bundle completed on Kubuntu with:

- `SUMMARY PASS=19 FAIL=0 SKIP=0`;
- `cargo fmt --check`;
- `cargo check --locked`;
- `cargo test --locked`;
- `cargo build --locked`;
- `cargo clippy --locked --all-targets -- -D warnings`;
- daemon and CLI smoke tests;
- true non-mutating scan dry-run;
- one-shot scan and V1 snapshot validation;
- APT dry-run/import/idempotency;
- history summary;
- V1↔V2 shadow snapshot parity;
- systemd install dry-run;
- complete Python V1 regression suite.

This checkpoint was the initial local parity evidence. The later shadow campaign and promotion gates subsequently passed; see `docs/v2/SHADOW_PROMOTION_RUNBOOK.md` for the accepted live-migration evidence.

## Stable generated presentation parity

The Rust V2 branch now contains the remaining stable Python V1 generated-presentation implementations after locally verified checkpoint `bb7a84b` (`PASS=43 FAIL=0 SKIP=0`):

- Project Dashboard/category/detail views, including the no-`projects.json` base fallback;
- Kubuntu Workstation and per-runtime detail views;
- Daily `Today.md` plus dated daily notes;
- Setup History derived from durable event history;
- System Provenance with coverage-aware stale detail cleanup;
- the eight stable BEAR presentation pages (Dashboard, BEAR Runtime, Resource Authority, Performance Baselines, Timeline, Recent Changes, BEAR Events, Configuration Changes);
- one-shot scan BEAR regeneration and resident BEAR refresh after durable BEAR history advances;
- generated-root ownership/path safety gates; and
- a reusable Python V1 ↔ Rust V2 presentation comparator at `v2/tools/presentation_compare.py`.

This accumulated batch is **locally verified at `359d80b` with `PASS=49 FAIL=0 SKIP=0`**. The verification includes Python V1 ↔ Rust V2 byte-level presentation comparison, generated-root ownership safety, BEAR presentation, cleanup lifecycle behavior, and all earlier Rust V2 safety/history gates. It does not include the frozen Stage-0 Context ingest or semantic-Obsidian work, which remains outside stable V1 promotion scope.


## Shadow promotion evidence

Stable Python V1 parity and the shadow/readiness/preflight/promotion-bundle tooling reached `PASS=56 FAIL=0 SKIP=0`. Repeated real-machine evidence was then accepted at 13/13 equal runs over 7,552 seconds, followed by successful guarded live promotion.

Tools under `v2/tools/` now support that gate without switching services:

- `shadow_compare.py` compares one isolated Python/Rust run across both `current-v1.json` and the generated Markdown presentation tree;
- `shadow_campaign.py` repeats isolated comparisons and records an append-only campaign ledger plus summary;
- `shadow_readiness.py` evaluates a campaign only against explicit caller-supplied minimum run/span criteria and requires zero mismatches/errors.

Operational usage and promotion/rollback preparation are documented in `docs/v2/SHADOW_PROMOTION_RUNBOOK.md`.

These tools are comparison-only. They do not stop Python V1, enable Rust V2, edit systemd state, or grant StateMemory mutation authority.

## Phase 3 Core PC preview

Phase 3 begins behind a deliberately non-persistent preview boundary so new V2 evidence cannot alter the verified V1 compatibility revision or `current-v1.json`.

Current preview collectors:

- OS release, kernel release, boot identity, and architecture;
- bounded machine model/firmware identity without serials or UUIDs;
- CPU model/logical processor count and total memory;
- block-device shape/capacity/vendor/model without drive serials;
- DRM graphics PCI identity/driver and display connector state without EDID;
- physical network interface/link/driver state without MAC, IP, SSID, or credentials;
- power/battery state and bounded health counters without serial identity;
- thermal-zone type and temperature;
- CPU/memory/I/O pressure averages as coalesced current health;
- KDE/desktop/session identity from an allowlisted environment subset only;
- audio and input-device identity aggregated independently of kernel card/event numbering;
- USB peripheral vendor/product/class identity with identical devices aggregated and serials excluded;
- mounted-filesystem class/type/read-only state without retaining arbitrary mount paths;
- failed user and system service unit/state identity without journal/log contents.

Inspect the current machine with:

```bash
statememoryd core-preview
```

The command reports `persisted: false`.

Persistent Phase 3 scans now use a separate additive SQLite namespace:

- `v2_schema_version`;
- `v2_events`;
- `v2_states`;
- `v2_collector_coverage`.

`statememoryd core-scan` persists only into that V2 namespace and publishes `current-v2.json`. It does not advance the V1 event revision or publish/modify `current-v1.json`.

The V2 snapshot protocol is separately validated before publication. V2 storage also rejects forbidden secret/identifier fields before they enter the V2 state/event journal. `statememoryd v2-history --summary` reads the isolated V2 event history without initializing or changing V2 state.

## Verified Phase 3 Core checkpoint

Commit `bb4ba8c` is the locally verified StateMemory V2 Core baseline.

On September 20, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=29 FAIL=0 SKIP=0
```

That run verified the original V1-parity surface plus:

- isolated V2 schema/state/event/coverage persistence;
- independent V2 revisioning;
- `core-preview` and `core-scan`;
- V1 revision and `current-v1.json` preservation under Core V2 scans;
- bounded/private `current-v2.json`;
- recursive privacy validation before V2 persistence and publication;
- read-only V2 history summary;
- invalid-timestamp non-mutation;
- Core collector tests for OS/kernel/boot, hardware, storage, graphics/display, networking, power, thermal, pressure, desktop/session, audio/input, USB, filesystems, and failed user/system services;
- full Rust format/check/test/build;
- Clippy with warnings denied;
- complete Python V1 regression and V1↔V2 shadow snapshot parity.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified the Core V2 batch; it is not service-promotion evidence.

## Phase 4 Developer V2

Phase 4 begins from the verified Core checkpoint `bb4ba8c`.

The first Developer V2 slice is additive and remains isolated from the V1 compatibility collector:

- V2 extension schema 2 adds durable `v2_checkpoints`;
- `developer-preview` reads existing V1-observed project identity without mutating V2 state;
- `developer-scan` fingerprints fixed Dockerfile/Compose/devcontainer/build-system descriptors into V2-only state;
- file contents are never published; only bounded relative-path class, size, and SHA-256 are retained;
- descriptors larger than 8 MiB degrade coverage rather than being read;
- Developer V2 state adds the `developer` profile to `current-v2.json`;
- `project-checkpoint` records a known-good project state only with an explicit success source;
- checkpoint evidence stores hashes/references, not project paths, source contents, command output, or logs;
- runtime checkpoint references use opaque IDs plus bounded name/manager labels rather than path-bearing runtime subjects;
- identical checkpoint recordings are idempotent;
- `project-checkpoint --diff-latest` deterministically compares current project/environment/runtime evidence to the latest known-good checkpoint;
- checkpoint diffs explicitly report `causation: not-inferred`.

This Phase 4 slice is **locally verified at `95e52d9` with `PASS=35 FAIL=0 SKIP=0`**.

## Verified Phase 4 Developer checkpoint

Commit `95e52d9` is the locally verified StateMemory V2 Developer baseline.

On September 20, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=35 FAIL=0 SKIP=0
```

That run verified the previous V1/Core surfaces plus:

- V2 extension schema 1→2 migration without losing Core state;
- read-only `developer-preview` and non-mutating Developer dry-run;
- V2-only Dockerfile/Compose/devcontainer/build descriptor fingerprints;
- V1 revision and `current-v1.json` preservation under Developer scans;
- `profiles = ["core", "developer"]` publication;
- explicit known-good project checkpoints;
- idempotent checkpoint rows and V2 events;
- opaque runtime references in checkpoint evidence;
- deterministic `project-checkpoint --diff-latest`;
- detection of a post-checkpoint descriptor-state change;
- explicit `causation: not-inferred`;
- full Rust format/check/test/build/Clippy;
- original Core verification, Python V1 regression, and V1↔V2 shadow parity.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified the first Developer V2 slice; it is not service-promotion evidence.

## Historical diagnostics

Historical diagnostics begin from the verified Developer checkpoint `95e52d9`.

The first diagnostic slice adds the read-only command:

```bash
statememoryd project-diagnose --project NAME [--database PATH] [--limit N]
```

The report combines:

- the latest explicit known-good project checkpoint;
- the current hash-level project/environment/runtime diff;
- an ordered bounded timeline of relevant V1 and V2 events observed after that checkpoint;
- durable event IDs and source streams for traceability;
- current collector coverage limitations;
- explicit `causation: not-inferred`.

Privacy rules remain unchanged. Path-bearing V1 runtime subjects are converted to bounded runtime labels or opaque hashes before diagnostic output. The timeline does not expose source contents, command output, logs, credentials, or unrestricted paths.

This slice is **locally verified at `acba868` with `PASS=36 FAIL=0 SKIP=0`**.

## Verified historical diagnostics checkpoint

Commit `acba868` is the locally verified historical-diagnostics baseline.

On September 20, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

That run verified the previous V1/Core/Developer surfaces plus:

- read-only `project-diagnose`;
- latest known-good checkpoint anchoring;
- current hash-level diff plus ordered post-checkpoint V1/V2 event correlation;
- durable event IDs and source-stream provenance;
- mixed V1 descriptor and V2 Developer changes in one chronological report;
- path/content privacy on diagnostic output;
- explicit `causation: not-inferred`;
- full Rust format/check/test/build/Clippy;
- original V1 regression and V1↔V2 shadow parity.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified the first historical-correlation slice; it is not service-promotion evidence.

## Grouped diagnostics

Grouped diagnostics continue from the verified historical-diagnostics checkpoint `acba868`.

The diagnostic report now derives deterministic evidence groups from the current checkpoint diff and ordered candidate timeline:

- `project-state` — project/Git state changes;
- `build-dependency-inputs` — Developer descriptor/environment changes;
- `runtime-toolchain` — runtime/toolchain additions, removals, or state changes;
- `system-software-context` — V1 system software/package context;
- `system-context` — Core V2 system context.

Each group records its evidence basis, bounded signals, first/last observed timestamps, and durable event references. Event references preserve chronological timeline order.

Groups are **not rankings**. They contain no score, probability, likelihood, severity, or preferred suspect. Every group reports `interpretation: candidate-change-group` and `causation: not-inferred`.

This grouped slice is **locally verified at `4e387e6` with `PASS=36 FAIL=0 SKIP=0`**.

## Verified grouped diagnostics checkpoint

Commit `4e387e6` is the locally verified grouped-diagnostics baseline.

On September 20, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

That run verified the historical diagnostic surface plus deterministic grouped evidence:

- project/Git, build/dependency, runtime/toolchain, system-software, and Core-system context groups;
- durable V1/V2 event references;
- chronological event-reference preservation;
- deterministic/deduplicated evidence basis and signals;
- privacy-safe grouped output;
- explicit `interpretation: candidate-change-group`;
- explicit `causation: not-inferred`;
- no scoring, probability, likelihood, severity, ranking, or preferred-suspect output;
- full Rust format/check/test/build/Clippy and the existing V1/Core/Developer regression gates.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified grouped diagnostics only; it is not service-promotion evidence.

## First observed failure boundary

Failure-boundary diagnostics continue from the verified grouped-diagnostics checkpoint `4e387e6`.

StateMemory now supports the bounded observation command:

```bash
statememoryd project-outcome \
  --project NAME \
  --kind build|tests \
  --status failed|degraded \
  --source LABEL \
  [--database PATH] \
  [--observed-at RFC3339]
```

The outcome event intentionally stores only:

- project identity;
- build/test kind;
- failed/degraded status;
- timestamp;
- a strict 1–64 byte source label using only letters, digits, dot, underscore, and hyphen.

It does **not** accept or persist command lines, stdout/stderr, logs, stack traces, reason text, arbitrary messages, or free-form failure descriptions.

`project-diagnose` now treats the earliest valid post-checkpoint outcome as `first_observed_failure_or_degradation`. The failure boundary is not inserted into candidate-change groups. Instead, the report exposes the candidate event references observed before that boundary.

This slice is **locally verified at `43d634b` with `PASS=36 FAIL=0 SKIP=0`**.

## Verified failure-boundary checkpoint

Commit `43d634b` is the locally verified failure-boundary diagnostics baseline.

On September 20, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

That run verified the previous diagnostic surfaces plus:

- bounded `project-outcome` observations;
- build/test + failed/degraded outcome vocabulary;
- strict safe source-label validation;
- idempotent V2 outcome events;
- earliest post-checkpoint failure/degradation selection;
- explicit separation between candidate changes and the failure boundary;
- candidate event references observed before the first failure;
- outcome payload privacy with no commands, stdout/stderr, logs, reasons, or arbitrary failure text;
- full Rust format/check/test/build/Clippy and the existing V1/Core/Developer/historical/grouped regression gates.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified the first failure-boundary slice; it is not service-promotion evidence.

## Pre-failure evidence windows

Pre-failure windowing continues from the verified failure-boundary checkpoint `43d634b`.

`project-diagnose` now accepts an optional bounded temporal view:

```bash
statememoryd project-diagnose \
  --project NAME \
  --pre-failure-window-minutes N
```

Rules:

- no window is applied unless the caller explicitly requests one;
- valid windows are 1–10,080 minutes (maximum 7 days);
- the full post-checkpoint candidate timeline remains unchanged;
- the pre-failure view is queried independently of the ordinary timeline limit, so a truncated full timeline cannot silently hide near-failure evidence;
- the interval is `[failure - N minutes, failure)`;
- outcome/failure events remain excluded from candidate evidence;
- the window contains durable V1/V2 event references only and does not create new stored telemetry;
- if more than 512 relevant candidates exist inside the requested interval, the window keeps the most recent bounded set and reports `truncated: true`;
- every window reports `interpretation: bounded-pre-failure-temporal-window` and `causation: not-inferred`.

This slice is **locally verified at `a9cc1f8` with `PASS=36 FAIL=0 SKIP=0`**.

## Verified pre-failure window checkpoint

Commit `a9cc1f8` is the locally verified pre-failure-window diagnostics baseline.

On September 20, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

That run verified the previous diagnostic surfaces plus:

- optional `--pre-failure-window-minutes N`;
- explicit 1–10,080 minute bounds;
- independent window queries unaffected by ordinary timeline truncation;
- inclusive-start/exclusive-failure interval semantics;
- most-recent 512-event bounds with explicit truncation;
- durable V1/V2 event references only;
- failure/outcome events excluded from window evidence;
- no new persistence surface;
- explicit `interpretation: bounded-pre-failure-temporal-window`;
- explicit `causation: not-inferred`;
- integration proof that a 1-minute window included the 20:24 V2 Developer event and excluded the older 20:23 V1 event before the 20:25 failure;
- full Rust format/check/test/build/Clippy and all earlier regression gates.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified pre-failure windowing only; it is not service-promotion evidence.

## Recovery correlation

Recovery correlation continues from the verified pre-failure-window checkpoint `a9cc1f8`.

Current diagnosis and historical incident replay are intentionally separate:

- `project-diagnose --project NAME` remains anchored to the latest known-good checkpoint;
- `project-diagnose --project NAME --checkpoint-id ID` explicitly replays a historical incident from that known-good checkpoint.

For an explicitly anchored incident, StateMemory may report:

- the first observed failure/degradation after the selected checkpoint;
- the first explicit known-good checkpoint strictly after that failure as `first_known_good_after_failure`;
- a bounded `recovery_evidence_interval` containing relevant V1/V2 event references strictly between the failure and recovery checkpoint.

Recovery uses only the existing explicit known-good checkpoint contract. StateMemory does not infer recovery from absence of failure, elapsed time, a process exit code, or model judgment.

The recovery checkpoint and failure boundary are excluded from candidate event evidence. The recovery interval is temporal context only and reports `causation: not-inferred`; it does not identify which change fixed the problem.

This slice is **locally verified at `2e02448` with `PASS=36 FAIL=0 SKIP=0`**.

## Verified recovery correlation checkpoint

Commit `2e02448` is the locally verified recovery-correlation diagnostics baseline.

On September 20, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

That run verified the previous diagnostic surfaces plus:

- explicit historical incident replay through `--checkpoint-id`;
- current/latest diagnosis preserving latest-checkpoint semantics;
- explicit checkpoint comparison without silently following the latest checkpoint;
- first later known-good checkpoint as the observed recovery boundary;
- bounded failure-to-recovery V1/V2 event-reference intervals;
- strict exclusion of failure/outcome and checkpoint-bookkeeping events from recovery candidates;
- explicit `interpretation: observed-known-good-recovery-boundary`;
- explicit `interpretation: bounded-failure-to-recovery-interval`;
- explicit `causation: not-inferred`;
- end-to-end proof that historical replay retains the completed incident while ordinary diagnosis advances to the recovery checkpoint;
- full Rust format/check/test/build/Clippy and all earlier regression gates.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified recovery correlation only; it is not service-promotion evidence.

## Project incident index

Project incident indexing continues from the verified recovery-correlation checkpoint `2e02448`.

The read-only command:

```bash
statememoryd project-incidents --project NAME [--database PATH] [--limit N]
```

derives a bounded incident history from existing durable evidence only. No incident table is created.

Incident rules:

- an incident must have an explicit known-good checkpoint before its first observed failure/degradation;
- failures before the first known-good checkpoint are not classified as incidents;
- each interval between consecutive known-good checkpoints may produce at most one incident;
- the first bounded failure/degradation in that interval is the incident failure boundary;
- additional bounded failures before recovery contribute only to `observed_outcome_count`;
- the next known-good checkpoint closes the incident as `recovered`;
- a failure after the latest known-good checkpoint creates an `open` incident;
- a checkpoint interval with no failure creates no incident;
- incident ordering is newest failure first;
- timestamps are compared as parsed RFC3339 absolute times, not strings;
- the command is strictly read-only and does not create a missing database;
- output is bounded to at most 128 incidents and reports truncation;
- every index and incident reports `causation: not-inferred`.

Detailed incident evidence remains available through the verified historical command `project-diagnose --checkpoint-id ID`.

This slice is **locally verified at `74061c3` with `PASS=36 FAIL=0 SKIP=0`**.

## Verified project incident index checkpoint

Commit `74061c3` is the locally verified project-incident-index baseline.

On September 21, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

That run verified the previous diagnostic surfaces plus:

- read-only `project-incidents --project NAME [--limit N]`;
- derived incident history with no incident persistence/table;
- recovered/open incident derivation from known-good checkpoints and bounded outcome events;
- newest-failure-first ordering;
- RFC3339 absolute-time pairing across UTC offsets;
- missing-database non-mutation and SQLite read-only mode;
- bounded 1–128 incident limits with explicit truncation;
- explicit `interpretation: derived-project-incident-index`;
- explicit `interpretation: derived-project-incident`;
- explicit `causation: not-inferred`;
- integration proof of one recovered incident followed by one open incident;
- full Rust format/check/test/build/Clippy and all earlier regression gates.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified project incident indexing only; it is not service-promotion evidence.

## Read-only query hardening

Read-only query hardening continues from the verified project-incident-index checkpoint `74061c3`.

StateMemory now centralizes query-only SQLite access through a shared opener that:

- opens an existing database with `SQLITE_OPEN_READ_ONLY`;
- enables SQLite `PRAGMA query_only=ON` as defense in depth;
- cannot create a missing database;
- rejects mutation attempts through the returned connection.

The shared boundary is used by:

- V1 event/state/coverage/revision read helpers;
- V2 state/coverage/revision read helpers;
- V1 `history` queries;
- V2 `v2-history` queries;
- project checkpoint lookup and historical recovery lookup;
- project diagnostic correlation;
- derived project incident history.

Mutation paths remain separate and retain ordinary writable SQLite handles only where persistence is intended.

The local verifier now exercises query-only CLI commands against a missing database path and requires the path to remain absent after every read attempt. Some queries may return an ordinary missing-database error; the safety requirement is that reading never manufactures StateMemory state.

This slice is **locally verified at `15309cd` with `PASS=37 FAIL=0 SKIP=0`**.

## Verified read-only query hardening checkpoint

Commit `15309cd` is the locally verified read-only-query hardening baseline.

On September 21, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=37 FAIL=0 SKIP=0
```

That run verified the previous StateMemory V2 surface plus:

- centralized existing-database query access through SQLite `SQLITE_OPEN_READ_ONLY`;
- connection-local `PRAGMA query_only=ON`;
- read-only V1 and V2 state/coverage/revision helpers;
- read-only history, checkpoint lookup, diagnostics, and incident-history queries;
- missing-database read non-creation;
- write rejection through the read-only connection;
- an end-to-end query-only CLI gate proving missing-path reads never manufacture a StateMemory database;
- full Rust format/check/test/build/Clippy and all previous V1/Core/Developer/diagnostic regressions.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified query hardening only; it is not service-promotion evidence.

## Invalid checkpoint non-mutation

Checkpoint creation now validates and resolves all V1-backed project evidence before any V2 extension initialization.

For `project-checkpoint`:

- subject/timestamp/success-source validation happens first;
- the requested project must already exist in V1 observed project state;
- project/environment/runtime evidence is read before V2 initialization;
- only after those checks succeed may StateMemory initialize V2 tables, read the V2 revision, and persist the checkpoint.

A missing project therefore cannot create `v2_schema_version`, `v2_events`, `v2_states`, `v2_collector_coverage`, or `v2_checkpoints` as a side effect of an invalid checkpoint request.

This slice is **locally verified at `133246b` with `PASS=38 FAIL=0 SKIP=0`**.

## Verified invalid checkpoint non-mutation checkpoint

Commit `133246b` is the locally verified invalid-checkpoint non-mutation baseline.

On September 21, 2026, the expanded local verification bundle completed on Kubuntu with:

```text
SUMMARY PASS=38 FAIL=0 SKIP=0
```

That run verified the previous StateMemory V2 surface plus:

- request validation before checkpoint mutation;
- V1 project existence/evidence resolution before any V2 initialization;
- missing-project checkpoint rejection without creating `v2_schema_version`;
- missing-project checkpoint rejection without creating `v2_events`;
- missing-project checkpoint rejection without creating `v2_states`;
- missing-project checkpoint rejection without creating `v2_collector_coverage`;
- missing-project checkpoint rejection without creating `v2_checkpoints`;
- valid checkpoint persistence and idempotency remaining unchanged;
- full Rust format/check/test/build/Clippy and all previous regression gates.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified mutation ordering only; it is not service-promotion evidence.

## Developer authoritative-empty hardening

Developer descriptor reconciliation now depends on the V1 `projects` collector coverage record rather than treating the current project-row set as automatically authoritative.

Rules:

- Developer collection is authoritative only when V1 `projects` coverage is `healthy`;
- missing, degraded, or unavailable project coverage forces Developer collection to remain non-authoritative;
- available Developer evidence may still be persisted while coverage is degraded;
- non-authoritative empty/partial results cannot remove previously persisted Developer descriptor state;
- a healthy V1 project scan with zero project rows is explicit authoritative emptiness and may remove stale Developer descriptor state;
- project-root coverage limitations take precedence over later descriptor-level status text so the reason for non-authority is not obscured.

This prevents a temporary or partial V1 project-discovery gap from being misread as proof that every previously known Developer project disappeared.

This slice is **locally verified at canonical formatted checkpoint `5d0ada0` with `PASS=39 FAIL=0 SKIP=0`**.

## Verified Developer authoritative-empty checkpoint

Commit `5d0ada0` is the canonical formatted checkpoint for Developer project-coverage authority hardening.

The local verifier ran on September 21, 2026 at `2026-09-21T00:42:10Z` after `cargo fmt` had applied the exact source formatting later committed as `5d0ada0`:

```text
SUMMARY PASS=39 FAIL=0 SKIP=0
Artifacts: v2/verification/20260921T004210Z
```

That run verified the previous StateMemory V2 surface plus:

- Developer completeness requires healthy V1 `projects` coverage;
- missing/degraded/unavailable project coverage is non-authoritative;
- partial evidence may still be published under degraded coverage;
- non-authoritative zero/partial project observations preserve prior Developer state;
- healthy zero-project coverage remains an explicit authoritative-empty removal case;
- Developer coverage reports the upstream project-coverage limitation rather than disguising it as descriptor absence;
- full Rust format/check/test/build/Clippy and all previous regression gates.

At this historical checkpoint, Python V1 was still the active service. This checkpoint verified coverage-aware Developer reconciliation only; it is not service-promotion evidence.

### Stable V1 parity work has started

Rust now includes a direct port of Python V1's human-owned `projects.json` category/status semantics in `v2/src/project_metadata.rs`.

This preserves:

- schema version 1 validation;
- statuses `active`, `paused`, `maintenance`, `cold`, and `archived`;
- missing metadata file = empty configuration;
- missing project = `Uncategorized` / `unclassified`;
- category whitespace normalization without guessed classifications.

This code is implemented but awaits the full local verifier and integration into the rebuildable generated-view surface. Rust also now includes V1-style stale generated project/runtime detail cleanup with coverage-controlled pruning.

## Computer Map v0.1

The first Computer Map slice is implemented as an **experimental read-only projection** over existing StateMemory facts. It is not a durable source of truth, promotion gate, or permanent domain ontology:

```bash
statememoryd computer-map [--database PATH]
```

The projection has six stable top-level domains:

- `core`;
- `desktop`;
- `artifacts`;
- `development`;
- `gaming`;
- `ai`.

In v0.1:

- Core is populated from existing V2 `core-*` state and coverage;
- Development is populated from V1 project/runtime/project-environment state plus V2 `developer-*` state;
- Desktop, Artifacts, Gaming, and AI explicitly report `coverage_status: unavailable` with `reason_code: adapter-not-implemented`;
- mixed healthy/unavailable domain sources report degraded rather than falsely unavailable;
- the command does not initialize or mutate V1/V2 storage;
- a missing database is not created;
- the internal database path is intentionally omitted from output;
- the map reuses existing state/history rather than creating a second inventory database.

Computer Map v0.1, project metadata loading, and generated-detail cleanup are locally verified at canonical checkpoint `3568478` with `PASS=40 FAIL=0 SKIP=0`.

## Generated project-view parity

After canonical checkpoint `3568478`, Rust now has a direct port of the stable Python V1 metadata-aware project presentation contract in `project_views.rs`:

- generated Project Dashboard;
- category pages with V1-compatible category filename sanitization;
- project detail pages with category/status metadata;
- project activity summaries from existing V1 history;
- bounded descriptor and project-owned runtime provenance;
- atomic writes;
- stale generated category/detail cleanup without touching non-Markdown files.

The metadata-aware project renderer and periodic scan integration are **locally verified at `eae0ab6` with `PASS=41 FAIL=0 SKIP=0`**. The scan accepts the V1-compatible project-metadata path, renders only after authoritative project collection, reports generated-file count, and preserves prior project views when project coverage is unavailable. Python V1 also has a simpler dashboard/detail fallback when `projects.json` is absent; that specific fallback remains open parity debt.

## Offline-verification mode

Automatic GitHub-hosted Actions are intentionally paused while hosted runner capacity is constrained.

All accumulated verification debt is tracked in:

`docs/v2/TESTING_DEBT.md`

Run the complete local bundle with:

```bash
bash v2/tools/verify_local.sh
```

The bundle continues across failures and writes timestamped reports under `v2/verification/`, which is ignored by Git. The historical Python→Rust promotion gate is complete; Rust is now the accepted production authority for StateMemory observation.

## Local verification

The dependency lockfile is committed. On a Rust-enabled Linux development machine:

```bash
cd v2
cargo fmt --check
cargo check --locked
cargo test --locked
cargo run --locked --quiet
```

Expected daemon identity includes `authority=observation-only` and `profiles=core`.

## Migration order

1. core models and contract fixtures — **LOCALLY VERIFIED**
2. V1 storage, coverage and privacy parity — **LOCALLY VERIFIED**
3. snapshot, Unix IPC and BEAR-ingest parity — **LOCALLY VERIFIED**
4. lifecycle, observer and debounce parity — **LOCALLY VERIFIED**
5. existing developer/runtime/package collectors — **LOCALLY VERIFIED**
   - projects/Git — implemented
   - nvm/uv/rustup/project venvs/PATH runtimes — verified
   - project descriptor fingerprints — verified
   - APT/package history — verified
   - full scan/reconciliation parity — verified
   - executable CLI/service wiring — verified
   - live-event/resident service wiring — verified by Rust test suite
   - user-systemd deployment units — verified by Rust test suite + dry-run
6. Core PC profile — **LOCALLY VERIFIED**
7. Personal Desktop and Developer V2 profiles — **DEVELOPER V2 FOUNDATION LOCALLY VERIFIED**
8. Gaming profile — pending
9. known-good checkpoints — **FOUNDATION LOCALLY VERIFIED**; historical correlation — **FIRST SLICE LOCALLY VERIFIED**
10. shadow comparison and explicit service promotion — **ACCEPTED**

Rust promotion is complete. Future service-affecting changes still require behavioral evidence, explicit rollout, and preserved rollback material; a successful build alone is never sufficient.

### Generated runtime view parity

The standalone Rust Workstation/runtime-detail renderer is locally verified at `4534ad4` with 201 Rust tests and `PASS=41 FAIL=0 SKIP=0`. Periodic scan integration is implemented after that checkpoint: runtime views are generated on each successful scan, their paths are included in the aggregate `generated_files` count, and stale runtime detail pruning remains deferred to the later System Provenance coverage gate just as in Python V1. The integration awaits a current-head local verifier run.


## Unified reconciliation

The accepted production line uses `reconcile` as the normal periodic composition command. It composes the V1 compatibility scan, Core V2 evidence, Developer V2 evidence, Toolchain V2 evidence, optional BJARKI Context V2 evidence, and final V2 snapshot publication.

Preview only:

```bash
cargo run --manifest-path v2/Cargo.toml -- reconcile --dry-run
```

Persist one manual reconciliation cycle:

```bash
cargo run --manifest-path v2/Cargo.toml -- reconcile
```

The command preserves `current-v1.json`, defers per-adapter V2 snapshot publication, and writes one final `current-v2.json` after V2 collection. Adapter results are independently reason-coded so a hard failure in one integration does not manufacture removals in another.

**This command is the accepted live timer target.** The stable unit name remains `logiclab-statememory-scan.service` for compatibility, while its `ExecStart` now invokes `statememoryd reconcile`.

## Session/toolchain observation v1 — merged

Issue #4 / PR #11 / merge `78cf5f6` added manager-native toolchain context to the reconciliation path. It deliberately models different facts instead of collapsing them into one vague "installed version":

```text
installed tool
configured/requested tool
project-selected tool
active-on-observed-PATH tool
```

The first source is mise. StateMemory invokes mise's read-only JSON interface (`mise ls --json`, plus `--local` for project-scoped queries) with `MISE_SAFE=1`. It does not source shell startup files, apply project environment variables, or copy the interactive shell PATH into systemd.

StateMemory also **reuses** already-observed V1 evidence instead of rescanning the same managers:

- nvm / uv / rustup installed runtime facts;
- project Python environments;
- project descriptor requirements such as `.nvmrc`, `.python-version`, `rust-toolchain`, and bounded package/runtime constraints;
- the existing V1 PATH observation for what was actually active on the observed PATH.

Persisted V2 state is privacy-reduced. Mise install paths, config paths, executable paths, raw environment material, and path/URL-like version requests are not copied into `current-v2.json`. Project and toolchain identities use bounded semantic fields plus hashed subjects where needed.

Debug/verification commands:

```bash
cargo run --manifest-path v2/Cargo.toml -- toolchain-preview
cargo run --manifest-path v2/Cargo.toml -- toolchain-scan --dry-run
cargo run --manifest-path v2/Cargo.toml -- reconcile
```

For deterministic tests only, `toolchain-*` and `reconcile` accept `--mise-executable PATH`. Normal operation auto-discovers mise from the observed process PATH and standard launcher locations such as `~/.local/bin/mise`.

Toolchain removal authority is coverage-gated per evidence source/state type. If required V1 project/PATH/manager coverage or a mise query degrades, StateMemory may retain partial evidence but does not treat absence as authoritative proof that prior toolchain state disappeared. Intentionally disabled optional sources do not degrade the whole adapter, but they also do not authorize removals. The shared nvm/uv/rustup manager-installed state class is prunable only when all three manager sources are authoritative.

Accepted verification:

- full repository verifier: `PASS=57 FAIL=0 SKIP=0`;
- artifact: `v2/verification/20260922T042215Z`;
- isolated real-workstation reconcile: all adapters healthy;
- V1 revision 121; V2 revision 92;
- 33 toolchain evidence rows, including 2 real mise manager rows, 6 PATH-active rows, 4 manager-installed rows, 9 project environments, and 12 project requests;
- real mise discovery succeeded with the interactive PATH intentionally reduced to system directories;
- at the time of Issue #4 acceptance, live systemd still remained on `statememoryd scan`.

That was a historical sequencing boundary. Issue #13 later completed the separate rollback-capable promotion, and the live timer now invokes `statememoryd reconcile`.

## BJARKI Context history adapter v1

Issue #7 added a read-only Context adapter to the unified `reconcile` path. The adapter was later included in the accepted live periodic reconciliation promotion.

Authority stays split:

```text
BJARKI Context   -> current Activity/machine/project/workspace truth
StateMemory      -> durable bounded historical observation
BEAR             -> operational/action authority
```

StateMemory reads BJARKI's public `current-v1.json` snapshot from the standard Context state directory. It validates the frozen v1 top-level contract and privacy boundary, then reduces producer-owned nested data to one small semantic projection:

- recognized machine ID / recognition / enrollment status;
- Activity ID;
- portable profile ID;
- active project ID / source / confidence;
- detected project ID / confidence / ambiguity;
- Context health.

It deliberately does **not** persist Context IDs/timestamps, display names, project roots, selected-at timestamps, detector scores/signals, process CWD evidence, hardware-profile metadata, workspace tool lists, or arbitrary producer metadata.

The first valid snapshot establishes a durable baseline without inventing a historical transition. Re-reading the same semantic projection—including after a Context restart with a new producer `context_id`—creates no fake history. A real semantic projection change creates one bounded V2 `context_projection_changed` transition.

Missing Context produces `unavailable` coverage; malformed/private/oversized/semantically invalid Context produces `degraded` coverage. In either case prior Context state is retained and absence is not treated as proof that the previous context disappeared.

Current BJARKI main's `live.sock` publishes subsequent events but does not provide an authoritative baseline on connection. Therefore this adapter does **not** port the donor Python stream daemon. Durable correctness always comes from re-reading `current-v1.json`. A future live-socket integration may use socket activity only as a wake-up signal to reconcile the snapshot sooner.

Debug/verification commands:

```bash
cargo run --manifest-path v2/Cargo.toml -- context-preview
cargo run --manifest-path v2/Cargo.toml -- context-scan --dry-run
cargo run --manifest-path v2/Cargo.toml -- reconcile
```

For deterministic tests, `context-*` and `reconcile` accept `--context-snapshot PATH`. Normal operation resolves BJARKI's standard `$XDG_STATE_HOME/bjarki/context/current-v1.json` or `~/.local/state/bjarki/context/current-v1.json`.

Issue #7 does not connect to `control.sock`, does not make project selections, does not mutate BJARKI Context, and does not change the live StateMemory systemd timer.

