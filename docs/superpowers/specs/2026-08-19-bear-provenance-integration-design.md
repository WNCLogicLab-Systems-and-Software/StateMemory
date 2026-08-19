# BEAR ↔ StateMemory Provenance Integration — StateMemory Companion Design

## Status

Approved through architectural design review on 2026-08-19.

This is the StateMemory-side companion to the canonical cross-repository design in:

`KurtusCobain/WorkbenchOS/docs/superpowers/specs/2026-08-19-statememory-bear-provenance-integration-design.md`

If these documents ever disagree, the canonical WorkbenchOS cross-repository contract controls and this companion must be updated before implementation proceeds.

## Goal

Extend LogicLab StateMemory from scheduled workstation provenance into a local live/read-only provenance source for BEAR while also accepting a strictly curated, append-only BEAR provenance stream for durable history and generated Obsidian visualization.

StateMemory remains observation-only. The integration does not authorize StateMemory to change BEAR, packages, services, files, projects, Git state, runtimes, profiles, resource authority, or machine configuration.

## StateMemory Responsibilities

StateMemory owns:

- durable system/project/runtime provenance;
- current observed-state records;
- an atomic versioned current-state export;
- a near-instant local event stream for supported live-watched sources;
- a separate local ingestion channel for curated BEAR provenance;
- source/lineage/confidence/coverage/freshness metadata;
- idempotent persistence of accepted BEAR provenance;
- generated Obsidian views;
- a lightweight user-level resident observer;
- its own persistence/schema migrations.

StateMemory does not own BEAR operational authority.

## v1 Authority Boundary

Data flow:

```text
StateMemory ── snapshot/events ──► BEAR
BEAR        ── curated provenance ──► StateMemory
```

Control flow:

```text
StateMemory ──X──► BEAR commands
BEAR        ──X──► StateMemory commands
```

A future separately governed BEAR capability may request a StateMemory observation pass. `scan-now` is explicitly out of scope for v1.

## Persistent and Runtime Layout

Persistent data:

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

No TCP, HTTP, LAN, cloud, or remote transport is introduced.

## Resident Live Observer

StateMemory gains a lightweight long-running user-level observer. It uses no root privileges, no AI, and no network listener.

It does not run continuous full scans. It watches bounded approved sources and debounces changes into targeted re-observation.

Initial supported live-watched classes may include:

- configured project roots and relevant Git metadata;
- approved project environment descriptors;
- approved project-local environment roots;
- configured runtime-manager roots such as nvm/rustup/uv;
- StateMemory-owned current-state/export changes;
- curated BEAR provenance arriving through the ingestion socket.

Sources without a safe bounded live watcher remain periodic and must be labeled as such in coverage metadata.

The existing deeper 15-minute observation scan remains the reconciliation/backstop.

## Delivery and Coverage Semantics

Each exported category/collector reports one observation mode:

- `live_watched`;
- `periodic`;
- `degraded`;
- `unavailable`.

StateMemory must never imply near-instant freshness for a category that only receives periodic scans.

## Atomic Snapshot Export

StateMemory publishes UTF-8 JSON at:

`~/.local/state/logiclab/statememory/export/current-v1.json`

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

Every state record includes at least:

- `subject`;
- `observed_at`;
- `source`;
- `confidence`;
- `delivery_mode`;
- typed/bounded `state`.

Publication is temp-file + validation + same-directory atomic rename. A malformed or oversized candidate never replaces the last valid snapshot.

Maximum encoded v1 snapshot size: 8 MiB.

## StateMemory → BEAR Live Events

`live.sock` uses UTF-8 NDJSON, one complete JSON event per line, maximum 64 KiB per event.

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

Events accelerate consumers but do not replace snapshot truth. An older/out-of-order event must not roll a newer current state backward.

## BEAR → StateMemory Provenance Ingestion

`bear-provenance.sock` is a separate NDJSON channel. It accepts typed provenance only, never StateMemory commands.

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

Initial allowlisted provenance classes may include:

- BEAR start/stop/abnormal termination/recovery markers;
- BEAR build/version identity where safe;
- service health transitions;
- operating-profile changes;
- resource-budget proposal/approval/rejection transitions;
- material resource-authority transitions;
- hardware-profile approvals;
- capability availability/approval transitions;
- local-model load/unload metadata without prompts/content;
- bounded important runtime failures;
- project identity approval metadata;
- project-memory lifecycle metadata without automatic conversation capture;
- configuration/schema migration milestones;
- explicitly initiated performance baselines.

StateMemory rejects arbitrary debug logs, terminal stdout/stderr, prompts, responses, unrestricted tool payloads, unrestricted environment data, arbitrary document/source content, credentials, tokens, keys, cookies, and shell/browser/clipboard/message history.

## Acknowledgment and Idempotency

After validating and durably persisting a BEAR event, StateMemory replies with bounded NDJSON:

```json
{
  "protocol": "bear-provenance-ack",
  "schema_version": 1,
  "event_id": "bear-...",
  "status": "persisted"
}
```

Supported statuses:

- `persisted`;
- `duplicate`;
- `rejected` with a bounded non-secret reason code.

Retransmission after a lost acknowledgment must remain idempotent and produce one durable event.

Existing deterministic unique event-key behavior may be reused/extended with upstream `source_event_id` lineage.

## Lineage and Feedback-Loop Prevention

Imported provenance retains:

- authenticated/validated channel context;
- `origin`;
- upstream `event_id` as `source_event_id` or equivalent;
- original occurrence timestamp.

A BEAR event later exposed through StateMemory must not be re-imported as a new BEAR event merely because BEAR observed it through StateMemory.

A StateMemory-originated event must not return as new BEAR provenance unless BEAR performs a distinct meaningful action with a new identity.

## Security and Privacy

The live observer and sockets run as the logged-in user. Socket/runtime-directory permissions are user-only.

The receiver verifies Unix peer UID/credentials where supported. A JSON field declaring `origin` is not authentication.

The declared origin must match the expected channel and validated peer context.

Messages use typed allowlists with bounded fields. Arbitrary nested JSON/text blobs are rejected.

Secret protection is defense in depth:

1. avoid fields that normally contain secrets;
2. producer filters/redacts conservatively;
3. StateMemory validates/filters again before persistence.

Bounded structural paths such as project roots and runtime executable paths are permitted as provenance. Paths do not authorize recursive file reads or file-content ingestion.

## Failure Behavior

StateMemory failure must not stop BEAR. BEAR failure must not stop StateMemory. Obsidian/rendering failure must stop neither.

StateMemory-side requirements:

- invalid snapshot candidate leaves the last valid export intact;
- malformed/oversized live message is rejected without corrupting current state/history;
- invalid BEAR provenance is rejected without persistence;
- duplicate BEAR provenance is harmless;
- BEAR may connect before or after StateMemory starts;
- stale socket files are removed/recreated safely within the user runtime directory;
- renderer failure never rolls back a committed provenance event;
- repeated resident-observer crashes are rate-limited by the user-level service manager rather than entering a rapid restart loop.

## Schema Compatibility

Protocol name and major `schema_version` are validated before payload interpretation.

- schema 1 reader accepts schema 1 and ignores unknown optional fields;
- incompatible required semantic changes require schema 2;
- schema 1 reader rejects schema 2;
- StateMemory never migrates WorkbenchOS persistent data.

## Obsidian Presentation

StateMemory remains the sole writer of generated provenance pages.

Target generated information architecture:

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

Existing generated pages may be reused rather than duplicated when they already serve the same purpose.

The dashboard should surface bounded workstation, StateMemory, BEAR, resource, recent-change, and active-project status with links to detail pages.

The BEAR page should expose runtime status, safe build/provider metadata, StateMemory freshness, resource authority, service health, performance baselines, and recent curated BEAR provenance.

Timeline rendering may use Obsidian-compatible Markdown/Mermaid.

Durable events are committed immediately. Markdown rendering is debounced. Rendering failures leave durable truth intact and mark views for later regeneration.

StateMemory-owned generated files are disposable/rebuildable. Deleting them must not delete historical truth. Human-owned vault directories remain untouched.

## Testing Requirements

StateMemory implementation uses RED → GREEN TDD.

Tests must cover:

- deterministic schema-v1 snapshot generation from fixtures;
- atomic snapshot replacement;
- snapshot size validation;
- NDJSON event framing and size bounds;
- typed allowlist enforcement;
- secret-like payload rejection/redaction;
- peer/origin validation where supported;
- idempotent BEAR provenance ingestion;
- lineage/feedback-loop prevention;
- live-watcher debounce and delivery-mode metadata;
- degraded/unavailable coverage behavior;
- renderer failure independent of persistence;
- complete regeneration of supported Obsidian pages from durable data;
- startup before/after BEAR using temporary sockets;
- socket loss/recreation and reconnect behavior;
- protocol/schema incompatibility behavior;
- preservation of all existing StateMemory regression tests.

Shared checked-in protocol fixtures must match the canonical WorkbenchOS cross-repository contract before real IPC integration is enabled.

## Real-Kubuntu Acceptance Requirements

After isolated tests pass, the StateMemory side participates in the controlled acceptance sequence from the canonical spec, including:

- observer/socket/export verification;
- harmless project/Git live-change delivery;
- durable history confirmation;
- Obsidian update confirmation;
- StateMemory restart while BEAR remains healthy;
- snapshot reconciliation after reconnect;
- one curated BEAR provenance event persisted exactly once;
- post-integration idle overhead measurement.

## v1 Completion Boundary

StateMemory's side of v1 is complete only when:

- it continues to work without BEAR;
- supported watched changes are near-instant while periodic sources are labeled honestly;
- the atomic snapshot can reconcile missed events;
- BEAR provenance is durable/idempotent without exposing a StateMemory control API;
- origin/lineage prevents loops;
- privacy boundaries remain intact;
- generated Obsidian views are useful and fully rebuildable;
- failure of BEAR, IPC, or presentation does not corrupt StateMemory;
- no network listener, root service, autonomous mutation, or BEAR-triggered `scan-now` exists in v1;
- the existing StateMemory suite plus new contract/integration tests pass.

## Implementation Order Constraint

The protocol models and shared fixtures are implemented/tested before enabling the resident observer or BEAR IPC path. A detailed implementation plan will be written only after the canonical and companion design specifications are reviewed and approved.