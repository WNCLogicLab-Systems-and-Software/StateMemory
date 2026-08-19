# BEAR ↔ StateMemory Provenance Integration — StateMemory Companion Design

## Status

Approved through architectural design review on 2026-08-19.

This is the StateMemory-side companion to the canonical cross-repository design:

`KurtusCobain/WorkbenchOS/docs/superpowers/specs/2026-08-19-statememory-bear-provenance-integration-design.md`

If the two documents disagree, the canonical cross-repository specification controls and this companion must be updated before implementation proceeds.

## Goal

Extend LogicLab StateMemory from scheduled workstation provenance into a local live/read-only provenance source for BEAR while also accepting a strictly curated append-only BEAR provenance stream for durable history and generated Obsidian visualization.

StateMemory remains observation-only. This integration authorizes no package, service, file, project, Git, runtime, BEAR profile, resource, capability, or machine mutation.

## Authority Boundary

```text
StateMemory ── snapshot/events ──► BEAR
BEAR        ── curated provenance ──► StateMemory

StateMemory ──X──► BEAR commands
BEAR        ──X──► StateMemory commands
```

BEAR remains operational/policy authority. StateMemory remains durable provenance/history authority. A future separately governed BEAR `scan-now` capability is explicitly out of scope for v1.

## StateMemory Responsibilities

StateMemory owns:

- durable system/project/runtime provenance;
- current observed-state records;
- atomic versioned current-state export;
- near-instant event delivery for supported live-watched sources;
- a separate local ingestion channel for curated BEAR provenance;
- source, lineage, confidence, coverage, and freshness metadata;
- idempotent persistence of accepted BEAR provenance;
- generated Obsidian views;
- a lightweight user-level resident observer;
- StateMemory-side protocol fixtures/tests and its own schema migrations.

## Storage and IPC Layout

Persistent:

```text
~/.local/state/logiclab/statememory/
├── statememory.db
└── export/
    └── current-v1.json
```

Ephemeral same-user IPC:

```text
$XDG_RUNTIME_DIR/logiclab/statememory/
├── live.sock
└── bear-provenance.sock
```

No TCP/HTTP/LAN/cloud transport is introduced.

## Resident Live Observer

StateMemory gains a lightweight long-running user-level observer with no root privileges, AI, or network listener.

It watches bounded approved sources and debounces changes into targeted re-observation rather than continuously running full scans.

Initial live-watched classes may include:

- configured project roots plus relevant Git metadata;
- approved project environment descriptors;
- approved project-local environment roots;
- configured runtime-manager roots such as nvm, rustup, and uv.

The observer must ignore StateMemory's own generated/export writes as watcher triggers. BEAR provenance arriving over `bear-provenance.sock` is handled directly by the ingestion path and is not a filesystem watcher source.

Sources without a safe bounded watcher remain periodic. The existing deeper 15-minute scan remains the reconciliation/backstop.

## Delivery and Freshness Semantics

Each collector/category reports:

- `delivery_mode`: `live_watched`, `periodic`, `degraded`, or `unavailable`;
- `coverage_status`;
- `last_success_at`;
- optional bounded degradation/failure reason code.

Freshness is based on collector coverage health rather than naively treating an old subject `observed_at` as stale. An unchanged subject can remain current while its watcher/collector is healthy.

For the initial 15-minute periodic scan, successful periodic coverage remains current for 20 minutes, giving five minutes of scheduling slack. `live_watched` coverage is current while the watcher/live channel and most recent baseline/reconciliation are healthy.

## Atomic Snapshot Export

StateMemory publishes UTF-8 JSON at `~/.local/state/logiclab/statememory/export/current-v1.json` with an initial encoded hard limit of 8 MiB.

Conceptual envelope:

```json
{
  "protocol": "logiclab-statememory",
  "schema_version": 1,
  "snapshot_id": "snap-...",
  "generated_at": "...",
  "coverage": {},
  "states": {
    "system": [],
    "software": [],
    "runtimes": [],
    "projects": [],
    "git": [],
    "environments": []
  }
}
```

Each state record includes at least `subject`, `observed_at`, `source`, `confidence`, `delivery_mode`, and typed/bounded `state`.

Publication is: build complete candidate → validate → same-directory temporary file → close → atomic rename. Invalid/oversized candidates leave the previous valid export intact.

## StateMemory → BEAR Live Events

`live.sock` uses UTF-8 NDJSON, one complete event per line, maximum 64 KiB encoded per event.

Conceptual envelope:

```json
{
  "protocol": "logiclab-statememory-event",
  "schema_version": 1,
  "event_id": "sm-...",
  "origin": "statememory",
  "occurred_at": "...",
  "observed_at": "...",
  "category": "git",
  "event_type": "branch.changed",
  "subject": "WorkbenchOS",
  "confidence": "direct",
  "before": {},
  "after": {}
}
```

Events accelerate BEAR's view but never replace snapshot reconciliation. Late/out-of-order events cannot roll a newer reconciled state backward.

## BEAR → StateMemory Provenance Ingestion

`bear-provenance.sock` is a separate UTF-8 NDJSON channel. It accepts typed provenance only and exposes no StateMemory commands.

Conceptual envelope:

```json
{
  "protocol": "bear-provenance",
  "schema_version": 1,
  "event_id": "bear-...",
  "origin": "bear",
  "occurred_at": "...",
  "category": "resource-authority",
  "event_type": "budget.approved",
  "subject": "BEAR",
  "details": {}
}
```

Initial curated classes may include structured forms of:

- BEAR start/stop/abnormal termination/recovery markers;
- safe build/version identity;
- service health transitions;
- operating-profile changes;
- resource-budget proposal/approval/rejection transitions;
- material resource-authority transitions;
- hardware-profile approvals;
- capability availability/approval transitions;
- local-model load/unload metadata without prompts/content;
- bounded important runtime failures;
- project identity approval metadata;
- project-memory lifecycle metadata without conversation capture;
- configuration/schema migration milestones;
- explicitly initiated performance baselines.

StateMemory rejects arbitrary debug logs, terminal stdout/stderr, prompts, responses, unrestricted tool payloads/environment data, arbitrary source/document content, credentials, tokens, keys, cookies, shell/browser/clipboard/message history, and other non-allowlisted payloads.

## Acknowledgment and Idempotency

After validation and, for success, durable persistence, StateMemory returns bounded NDJSON:

```json
{
  "protocol": "bear-provenance-ack",
  "schema_version": 1,
  "event_id": "bear-...",
  "status": "persisted"
}
```

Statuses are `persisted`, `duplicate`, or `rejected` with a bounded non-secret reason code. Retransmission after a lost acknowledgment must remain idempotent and create one durable event.

Existing deterministic unique event-key semantics may be reused/extended with upstream `source_event_id` lineage.

## Lineage and Loop Prevention

Imported provenance retains validated channel context, `origin`, upstream `event_id`, and original occurrence time.

A BEAR event later exposed back through StateMemory is not a new BEAR event. A StateMemory-originated event is not re-imported as BEAR provenance unless BEAR performs a distinct meaningful action with a new identity.

## Security and Privacy

### Threat model

v1 protects against other Unix users, accidental cross-channel clients, malformed input, stale sockets, and ordinary local-process mistakes using user-only runtime permissions, kernel peer credentials, strict schemas, and no command surface.

A malicious process already running with the **same Unix UID and full account access** cannot be perfectly distinguished using Unix socket permissions alone. v1 must not claim otherwise. Strong isolation from hostile same-user code requires a separate service identity and/or OS mandatory-access-control policy and is outside this version.

Defense in depth:

- user-only runtime directory/socket permissions;
- kernel peer UID/PID checks (`SO_PEERCRED` or platform equivalent) where available;
- channel-specific protocol/origin validation;
- optional expected peer PID/service-instance registration as an extra consistency check, never the sole trust anchor;
- explicit event/field allowlists and hard size bounds;
- no command surface;
- StateMemory evidence can never directly grant BEAR authority.

Secret protection is layered: omit secret-prone fields, filter/redact at producer, validate/filter again at receiver. Bounded structural paths may be stored as provenance but never authorize recursive arbitrary reads or file-content capture.

## Failure Behavior

StateMemory failure must not stop BEAR. BEAR failure must not stop StateMemory. Obsidian/rendering failure must stop neither.

StateMemory-side requirements:

- invalid snapshot candidate leaves prior valid export intact;
- malformed/oversized socket message is rejected without corrupting state/history;
- invalid BEAR provenance is rejected without persistence;
- duplicate BEAR provenance is harmless;
- BEAR may start/connect before or after StateMemory;
- stale socket files are recreated safely inside the runtime directory;
- renderer failure never rolls back a committed event;
- repeated observer crashes are rate-limited by the user-level service manager.

## Schema Compatibility

Protocol name and major `schema_version` are validated before payload interpretation.

- schema-1 reader accepts schema 1 and ignores unknown optional fields;
- incompatible required semantic changes require schema 2;
- schema-1 reader rejects schema 2;
- StateMemory never migrates WorkbenchOS persistent data.

## Obsidian Presentation

StateMemory remains the sole writer of generated provenance pages. Existing pages may be reused rather than duplicated.

Target information architecture:

```text
Generated/
├── Dashboard.md
├── Systems/
│   ├── Kubuntu Workstation.md
│   ├── BEAR Runtime.md
│   ├── Resource Authority.md
│   ├── Software & Runtimes.md
│   └── Performance Baselines.md
├── Provenance/
│   ├── Timeline.md
│   ├── Recent Changes.md
│   ├── Install History.md
│   ├── BEAR Events.md
│   └── Configuration Changes.md
└── Projects/
    └── existing generated project views
```

The dashboard surfaces bounded workstation, StateMemory, BEAR, resource-authority, recent-change, and active-project status. The BEAR page surfaces safe runtime/build/provider metadata, StateMemory freshness, resource authority, service health, performance baselines, and recent curated BEAR provenance. Timeline rendering may use Obsidian Markdown/Mermaid.

Durable events commit immediately; Markdown regeneration is debounced. Generated pages are disposable/rebuildable from durable StateMemory data. Human-owned vault directories remain untouched.

## Testing Requirements

StateMemory implementation follows RED → GREEN TDD and must cover:

- deterministic schema-v1 snapshots;
- atomic publication and size validation;
- watcher debounce and self-write ignore rules;
- honest delivery-mode/coverage/freshness metadata;
- NDJSON framing and size bounds;
- allowlist/secret enforcement;
- peer/origin checks where supported;
- idempotent BEAR provenance ingestion;
- lineage/echo-loop prevention;
- renderer failure independent of persistence;
- full regeneration of supported Obsidian views;
- BEAR-first and StateMemory-first temporary-socket startup;
- socket loss/recreation;
- schema incompatibility behavior;
- preservation of the existing StateMemory regression suite.

Shared checked-in protocol fixtures must match the canonical WorkbenchOS contract before real IPC is enabled.

## Real-Kubuntu Acceptance

After isolated suites pass, StateMemory participates in the canonical controlled smoke sequence:

- verify resident observer, sockets, and export;
- make a harmless project/Git change and verify near-instant BEAR delivery;
- verify durable history and Obsidian update;
- restart StateMemory while BEAR remains healthy/stale;
- verify reconnect + snapshot reconciliation;
- persist/ack one safe curated BEAR provenance event exactly once;
- verify its Obsidian presentation;
- measure post-integration idle overhead.

## v1 Completion Boundary

StateMemory's side is complete only when it remains independently usable; live-watched and periodic/degraded coverage are distinguished honestly; snapshots repair missed events; BEAR provenance is durable/idempotent without a control channel; lineage prevents loops; privacy boundaries remain intact; Obsidian views are useful and rebuildable; IPC/rendering failures do not corrupt StateMemory; no network listener/root service/autonomous mutation/BEAR `scan-now` exists; and existing plus new tests pass.

## Implementation Order Constraint

Protocol models and shared fixtures are established/tested first. The resident observer and real IPC paths are enabled only after those contracts are stable. A detailed implementation plan is written only after this companion and the canonical specification are reviewed and approved.