# BEAR ↔ StateMemory Provenance Integration — StateMemory Companion Design

## Status

Approved through architectural design review on 2026-08-19. This is the StateMemory-side companion to the canonical cross-repository design:

`KurtusCobain/WorkbenchOS/docs/superpowers/specs/2026-08-19-statememory-bear-provenance-integration-design.md`

If the two documents disagree, the canonical cross-repository specification controls and this companion must be updated before implementation proceeds.

The v1 wire contract was frozen on 2026-08-19 before implementation.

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

Initial live-watched classes may include configured project roots plus relevant Git metadata, approved project environment descriptors, approved project-local environment roots, and configured runtime-manager roots such as nvm, rustup, and uv.

The observer must ignore StateMemory's own generated/export writes as watcher triggers. BEAR provenance arriving over `bear-provenance.sock` is handled directly by the ingestion path and is not a filesystem watcher source.

Sources without a safe bounded watcher remain periodic. The existing deeper 15-minute scan remains the reconciliation/backstop.

## Delivery and Freshness Semantics

The v1 fields are intentionally orthogonal:

- `delivery_mode`: `live_watched` or `periodic`;
- `coverage_status`: `healthy`, `degraded`, or `unavailable`;
- `last_success_at`: most recent successful coverage timestamp;
- optional bounded degradation/failure reason code.

A `live_watched` collector can be degraded; degradation is not a delivery mode.

Freshness is based on collector coverage health rather than naively treating an old subject `observed_at` as stale. An unchanged subject can remain current while its watcher/collector is healthy.

For the initial 15-minute periodic scan, successful periodic coverage remains current for 20 minutes. `live_watched` coverage is current while the watcher/live channel and most recent baseline/reconciliation are healthy.

## Protocol Contract Freeze — v1

Normative schema-1 decisions:

1. StateMemory snapshot and live event envelopes carry integer `revision`.
2. `revision` comes from the durable monotonic `events.id` sequence. A snapshot uses the maximum durable event ID visible when built, or `0`; a live event uses the row ID for that change.
3. A newly validated snapshot remains authoritative even when its revision is unchanged. The revision guard exists to prevent older live events from rolling evidence backward.
4. A live event at or below the already reconciled revision may remain history but cannot roll current evidence backward.
5. Snapshot maximum: 8 MiB UTF-8.
6. StateMemory live event maximum: 64 KiB UTF-8 per NDJSON line.
7. BEAR provenance maximum: 64 KiB UTF-8 per NDJSON line.
8. ACK maximum: 4 KiB UTF-8 per NDJSON line.
9. Transport is at-least-once; exactly-once means one durable StateMemory row per BEAR `event_id` despite repeated delivery/lost ACK.
10. Wire timestamps are RFC3339 with explicit offset; newly generated protocol timestamps normalize to UTC `Z`.
11. Live observer debounce target is 250 ms per collector key.
12. Controlled idle “near-instant” acceptance is **≤2.0 seconds** from supported filesystem change to validated BEAR receipt.
13. BEAR outbound retry queue is capped at 256 events or 1 MiB encoded, whichever is reached first.

## Atomic Snapshot Export

StateMemory publishes UTF-8 JSON at `~/.local/state/logiclab/statememory/export/current-v1.json` with a hard limit of 8 MiB.

Required envelope:

```json
{
  "protocol": "logiclab-statememory",
  "schema_version": 1,
  "snapshot_id": "snap-...",
  "revision": 42,
  "generated_at": "2026-08-19T19:00:00Z",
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

Publication is build complete candidate → validate → same-directory temporary file → flush/close → atomic replace. Invalid/oversized candidates leave the previous valid export intact.

## StateMemory → BEAR Live Events

`live.sock` uses UTF-8 NDJSON, one complete event per line, maximum 64 KiB encoded.

Required envelope:

```json
{
  "protocol": "logiclab-statememory-event",
  "schema_version": 1,
  "event_id": "sm-43",
  "revision": 43,
  "origin": "statememory",
  "occurred_at": "2026-08-19T19:00:01Z",
  "observed_at": "2026-08-19T19:00:01Z",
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

`bear-provenance.sock` is a separate UTF-8 NDJSON channel, one event per line, maximum 64 KiB. It accepts typed provenance only and exposes no StateMemory commands.

Required envelope:

```json
{
  "protocol": "bear-provenance",
  "schema_version": 1,
  "event_id": "bear-...",
  "origin": "bear",
  "occurred_at": "2026-08-19T19:00:02Z",
  "category": "operating-profile",
  "event_type": "profile.activated",
  "subject": "BEAR",
  "details": {}
}
```

Initial curated classes may include structured forms of BEAR lifecycle/recovery, safe build/version identity, service health, operating-profile changes, resource-budget and material authority transitions, hardware-profile approvals, capability availability/approval/revocation, local-model load/unload metadata without prompts/content, bounded important runtime failures, project identity approval, project-memory lifecycle metadata without conversation capture, configuration/schema migration milestones, and explicitly initiated performance baselines.

StateMemory rejects arbitrary debug logs, terminal stdout/stderr, prompts, responses, unrestricted tool payloads/environment data, arbitrary source/document content, credentials, tokens, keys, cookies, shell/browser/clipboard/message history, and other non-allowlisted payloads.

## Acknowledgment and Idempotency

After validation and, for success, durable persistence, StateMemory returns one UTF-8 NDJSON acknowledgment no larger than 4 KiB:

```json
{
  "protocol": "bear-provenance-ack",
  "schema_version": 1,
  "event_id": "bear-...",
  "status": "persisted"
}
```

Statuses are `persisted`, `duplicate`, or `rejected`; `rejected` may carry only a bounded non-secret reason code.

Retransmission after a lost acknowledgment remains idempotent and creates one durable event. Existing deterministic unique event-key semantics may be extended with upstream `source_event_id` lineage.

## Lineage and Loop Prevention

Imported provenance retains validated channel context, `origin`, upstream `event_id`, and original occurrence time.

A BEAR event later exposed back through StateMemory is not a new BEAR event. A StateMemory-originated event is not re-imported as BEAR provenance unless BEAR performs a distinct meaningful action with a new identity.

StateMemory's own generated/export paths are also excluded from filesystem watcher triggers.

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

The dashboard surfaces bounded workstation, StateMemory, BEAR, resource-authority, recent-change, and active-project status. The BEAR page surfaces safe runtime/build/provider metadata, StateMemory freshness, resource authority, service health, performance baselines, and recent curated BEAR provenance.

Durable events commit immediately; Markdown regeneration is debounced. Generated pages are disposable/rebuildable from durable StateMemory data. Human-owned vault directories remain untouched.

## Testing Requirements

StateMemory implementation follows RED → GREEN TDD and must cover deterministic schema-v1 snapshots, atomic publication and size validation, watcher debounce and self-write ignore rules, honest delivery/coverage/freshness metadata, NDJSON framing and size bounds, allowlist/secret enforcement, peer/origin checks where supported, idempotent BEAR provenance ingestion, lineage/echo-loop prevention, renderer failure independent of persistence, full regeneration of supported Obsidian views, both startup orders, socket loss/recreation, schema incompatibility behavior, and preservation of the existing StateMemory regression suite.

Shared checked-in protocol fixtures must be byte-identical to the WorkbenchOS copies before real IPC is enabled.

## Real-Kubuntu Acceptance

After isolated suites pass:

- verify resident observer, sockets, and export;
- make a harmless supported project/Git change and verify validated BEAR receipt in ≤2.0 seconds under controlled idle conditions;
- verify durable history and Obsidian update/regeneration;
- restart StateMemory while BEAR remains healthy and degrades evidence appropriately;
- verify reconnect + snapshot reconciliation;
- persist one safe curated BEAR provenance event, force a lost ACK/resend, and verify exactly one durable row plus duplicate acknowledgment;
- verify its Obsidian presentation;
- measure post-integration idle overhead.

## v1 Completion Boundary

StateMemory's side is complete only when it remains independently usable; live-watched, periodic, degraded, and unavailable coverage are represented honestly by separate delivery/health fields; snapshots repair missed events; BEAR provenance is durable/idempotent without a control channel; lineage and self-write filtering prevent loops; privacy boundaries remain intact; Obsidian views are useful and rebuildable; IPC/rendering failures do not corrupt StateMemory; no network listener/root service/autonomous mutation/BEAR `scan-now` exists; existing plus new tests pass; and real-Kubuntu latency/performance acceptance is recorded.

## Implementation Order Constraint

Protocol models and shared fixtures are established/tested first. The resident observer and real IPC paths are enabled only after those contracts are stable. The canonical implementation plan is maintained in WorkbenchOS at `docs/superpowers/plans/2026-08-19-statememory-bear-provenance-integration.md`.
