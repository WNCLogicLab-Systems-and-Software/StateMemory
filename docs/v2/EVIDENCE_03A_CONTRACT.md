# StateMemory — 03A-02 evidence contract

Status: DRAFT FOR ENGINEERING REVIEW; not an implemented or qualified wire contract.
Date: 2026-11-29. Accepted 02D baseline: `d1dc7e45d6dc1ecabdd42260f624c2e9f1deb440`.
03A-01 owner-run verifier reports 63/0/0 at `v2/verification/20261129T203644Z`; exact changed-source identities, focused regression and three-file privacy scan passed. The owner reports local checkpoint `5a2039c`. All existing production protections remain in force.

## 1. Version register

These are independent version axes, not interchangeable product versions. Confirmed against the accepted 02D source unless noted.

| Contract | Existing version | Source | Proposed 03A treatment |
|---|---|---|---|
| Rust engine package | 2.0.0-alpha.0 | `v2/Cargo.toml` | No product release or version bump by implication |
| V1 SQLite schema | 4 | `storage.rs` | Preserve canonical data; no migration in this draft |
| V2 SQLite extension | 4 | `v2_storage.rs` | Preserve; new provenance persistence requires a separate migration decision |
| V1 snapshot | 1 | `protocol.rs` | Keep wire compatibility |
| V2 snapshot | 1 | `v2_protocol.rs` | Keep wire compatibility |
| Managed live event | 2 | `protocol.rs`, `LIVE_PRIVACY_02D_PROTOCOL.md` | Keep scope-local identity, reconnect; schema 1 accepted by validator, not emitted as fallback by managed service |
| BEAR ingress | 1 (ingress fixture/envelope inspected) | `bear_ingest.rs` | Full consumer/validator contract still to be verified; unchanged |
| Generated manifest | 1 | `generated_manifest.rs` | Keep authoritative ownership boundary; no changes |
| Proposed richer evidence read surface | 1, new protocol name `logiclab-statememory-evidence` | Not implemented | Separate explicit opt-in, no existing snapshot replacement |

The new protocol name, version number and interface below are proposed design choices, not owner-approved external commitments. They avoid conflating a new evidence representation with database or existing wire schema versions.

## 2. Evidence meaning

SQLite remains canonical; the export is a bounded, read-only projection. A record's identity, authorization, origin, time and confidence are distinct dimensions. A state or event does not become verified solely because it appears in a generated file, a report, a timestamp field or an AI context.

Evidence kinds (use only when the origin can be established): `direct_observation`, `reconstructed_history`, `derived_summary`, `user_reported`, `unknown`. A user-reported outcome is not proof of causality. A derived summary is not an independent observation. No numeric confidence is fabricated; unknown origin or confidence remains unknown. A source identifier is a bounded registered collector/producer identifier, not a guessed process name or filename. A projection's engine version identifies the exporter, not the producer of stored historical observations. A build identifier is null unless the actual corresponding producer or exporter build identity is established. Do not insert an ambient Git HEAD as an observation producer identity.

## 3. Freshness and clock semantics

| Field | Meaning | Non-guarantees |
|---|---|---|
| first_observed_at | Earliest established observation of the current retained lineage | Not installation time or lifetime first occurrence |
| last_changed_at | Last established meaningful change | Not ignored dynamic field refresh, export or repeated verification |
| last_verified_at | Latest established successful verification of this state | Not a later failed collector attempt |
| last_attempt_at | Most recent established collector attempt | Not necessarily a success |
| last_success_at | Latest established successful collection | Not advanced by degraded/unavailable coverage under current V2 coverage rules |
| observed_at | Existing legacy state payload or coverage timestamp, according to its current contract | Cannot substitute for every richer clock |
| generated_at | Time the projection was produced | Never proof of observation freshness |

Represent each richer time as an object `{ "value": null, "basis": "unknown" }` or a validated RFC3339 value with basis `recorded`, `legacy_unqualified`, or `inferred`. `recorded` requires evidence of the field's semantics, not merely a non-null SQLite column. `legacy_unqualified` is a stored value of unestablished precision/origin; `inferred` must identify a documented deterministic inference and must not masquerade as recorded evidence. Unknown has null value; do not synthesize the current time. Prefer unknown over guessing. Legacy fallback values from the existing decoder MUST NOT silently become recorded timestamps: `decode_v2_state_row` uses `observed_at` for missing first/change/verified clocks, and coverage uses it for missing last attempt. Existing migrations can also backfill stored values. Reading the nullable column alone cannot distinguish a backfill from a direct observation. The initial richer projection should conservatively label stored historical clocks `legacy_unqualified` unless provenance is established. Explicit null remains unknown; raw read paths must not reuse the compatibility fallback. No retrospective rewrite of history is authorized.

For new observations, distinguish ignored dynamic changes, identical verification and meaningful change per 03A-01. If time moves backward, do not silently sort away the discrepancy or claim chronological certainty. For this initial read contract, retain recorded timestamp values and mark chronology ambiguous; the subsequent ingestion policy must separately define ordering and reject or retain out-of-order evidence without destructive rewrites. A deleted and reappearing state begins a new retained lineage unless a durable identity establishes otherwise. A healthy empty collection differs from unavailable, degraded or unattempted coverage. A later failure never implies absence of previously observed state; a lack of observations does not establish absence of a component. No universal time-to-stale threshold is introduced. Consumer-specific thresholds must be explicit and distinguish age from coverage and uncertainty.

## 4. Proposed first read surface

Prefer a dedicated query-only command (working name `evidence-preview`) returning JSON, rather than changing `current-v1.json`, `current-v2.json`, resident IPC, generated vault files or BEAR. Start with V2 state and coverage evidence only, excluding event payload/history and V1 parity from the first implementation. V1 remains available through its existing authorized surfaces. A versioned file publication path, if later needed, requires separate revocation/atomicity and stale-file qualification. This narrower read-first approach reduces the number of new persisted copies.

Illustrative shape (synthetic and intentionally not a final validator fixture):

```json
{
  "protocol": "logiclab-statememory-evidence",
  "schema_version": 1,
  "generated_at": "2026-09-20T20:00:00Z",
  "access_mode": "ordinary",
  "profiles": ["core"],
  "exporter": {"engine_version": "2.0.0-alpha.0", "build_id": null},
  "states": [{
    "state_type": "core-os",
    "subject": "system:os",
    "profile": "core",
    "kind": "unknown",
    "producer_id": null,
    "producer_build_id": null,
    "first_observed_at": {"value": null, "basis": "unknown"},
    "last_changed_at": {"value": null, "basis": "unknown"},
    "last_verified_at": {"value": "2026-09-20T19:50:00Z", "basis": "legacy_unqualified"},
    "chronology": "unknown",
    "state": {"kernel_release": "synthetic-kernel"}
  }],
  "coverage": []
}
```

`profiles` identifies the authorized projection scope, not proof of which collectors executed. A coverage entry is separate from a state, identifies an authorized registered collector, and has current coverage status, nullable reason code and qualified attempt/success clocks. Missing coverage must not be manufactured as healthy. Use existing payload validation and privacy field restrictions; strict new schema rejects unknown fields, invalid timestamps, unsupported kinds/bases, malformed null combinations, duplicate profile entries, unauthorized profile attribution and oversized payloads. Bound collection counts, row payload sizes and total bytes with explicit failure; do not silently truncate results and claim completeness. Exact bounds and fixture schema are to be set from existing protocol limits during implementation. No cross-scope persistent ID is introduced. Do not expose raw row IDs, global revision, raw state hashes, build paths, configuration paths, host/user identity, or counts of hidden/unresolved rows. No producer/collector data guessed from a neighboring record.

## 5. Authorization and consistency gates

Require explicit ordinary visibility scope derived from valid current policy; request filters may narrow but never expand scope. Reuse authoritative policy checks, attribution classification and existing collector/state authorization. No optional unfiltered mode in the new ordinary surface. Filter rows before deriving any count, date, source list, identifier or diagnostic conclusion; hidden evidence must not change visible output at a fixed generated time and scope. Prefer one read-only SQLite transaction for a consistent state/coverage read; do not migrate, initialize missing DB, collect, update audit records, write exports, or change configuration. Revalidate policy before returning ordinary output, fail closed on change/invalid config; acknowledge external editor race and already-returned bytes as existing limitations, not eliminated by this contract. Explicit historical access remains an independent existing interface; the new first read surface does not provide a historical mode. Administrative database-health envelopes remain separate and must not be included as ordinary evidence. No automatic external data transfer.

## 6. Fixture and compatibility matrix (required; not yet run)

| Fixture | Required assertion |
|---|---|
| Legacy null timestamps and legacy backfill | No fabricated known timestamp or producer; explicit unknown/unqualified |
| Direct state refresh, identical sample, meaningful change | 03A-01 semantics; unchanged history for ignored fields |
| Healthy then unavailable/degraded then healthy | Last success retained during failure; attempt clock and coverage reflect latest attempt |
| Healthy empty / unavailable / no coverage | Distinct representations; no false absence or success claim |
| Core, Developer, combined, empty scope | Only permitted resolved evidence; empty remains empty |
| Hidden/unresolved interleaved canaries | Entire ordinary output invariant at fixed clock except permitted visible evidence; no hidden IDs/counts/dates |
| Attempted scope expansion; invalid or changed policy | Fail closed, no output containing evidence, no mutation |
| Out-of-order/invalid timestamps | No invented ordering; invalid format rejected; ambiguity documented |
| Missing DB, corrupt row, oversized payload | Controlled failure; no DB creation; no partial successful export |
| Existing schema-1 snapshots and schema-2 live fixtures | Legacy strict validator and existing emitted contracts unchanged |
| BEAR/Python/Obsidian consumers | Test actual available consumers in isolation; unavailable consumer compatibility remains explicitly unqualified |

## 7. Engineering sequence and exit

1. Freeze 03A-01 after confirming exact source, regression log, changed-file scan and verifier evidence. Preserve its separate commit.
2. Review this draft against raw storage, CLI policy, legacy consumer contracts and actual collector provenance before implementing the new read surface. Resolve bounds, raw timestamp representation, and unknown-source handling.
3. Implement in small Rust slices with tests and synthetic fixtures. Keep Python V1 frozen as compatibility reference. Never mutate production, demo vault, BEAR or existing services.
4. Complete 03A-04 nested checkpoint and residual ordinary visibility review. Document unavailable consumers, performance and external races. Require native verification, changed-file privacy scan, exact committed tree qualification and independent review plus owner acceptance. Do not commence 03B or publish/deploy.

Source references (accepted baseline): `v2/src/v2_storage.rs` lines 18–40, 510–625, 771–781; `v2/src/v2_snapshot.rs`; `v2/src/v2_protocol.rs` lines 85–177; `v2/src/protocol.rs` lines 145–220; `v2/Cargo.toml`; `v2/src/generated_manifest.rs`; `v2/src/bear_ingest.rs`; `docs/v2/LIVE_PRIVACY_02D_PROTOCOL.md`. This is a design document, not a native qualification or a promise of current consumer compatibility.

## 8. 03A-03A raw read implementation candidate

The initial storage slice introduces `read_scoped_v2_evidence` and `V2EvidenceRecords`. It accepts an already-authorized explicit profile scope; the future command must establish and revalidate policy. It reads schema 4 in one read-only transaction, with no migration or creation. SQL excludes disabled and unresolved attribution before payload decoding. A second domain classification and existing profile match check excludes conflicting attribution. No compatibility reader is changed. Null timestamps are preserved; non-null timestamps are not yet assigned provenance labels. The reader caps visible state rows at 25,000 total, coverage rows at 128, and aggregate visible text at 8 MiB. The future serializer must separately bound complete output. This deliberately conservative first reader refuses older schemas rather than silently upgrading or making historical attribution assumptions; older existing surfaces remain unchanged. Raw inputs are not a validated wire contract. Timestamp and structural payload validation, producer provenance, chronology, authorization at the CLI boundary and actual consumer fixtures remain required. Two Rust regressions are added but have not been run in the patch preparation environment. SQL checks using Python SQLite are not native test evidence.

## 9. 03A-03B initial protocol implementation candidate

03A-03A is locally committed at `09e9ab8b9d6f9bb243cde438fdcc5862252a9c0d`. Owner-run full verifier: 63 PASS, 0 FAIL, 0 SKIP (`v2/verification/20261129T221447Z`). Both named raw-reader regressions passed; the two-file scanner reported zero findings. The earlier draft and implementation-stage wording above are retained as historical design notes.

The new Rust `evidence_protocol` module implements the schema-1 builder and parsed-value validator, not a command or persistent export. The validator takes the externally admitted ordinary scope explicitly; its root `profiles` must equal that scope in canonical lexical order with no duplicates. The builder rejects out-of-scope, unresolved or conflicting records. The validator independently checks domain attribution, existing profile authorization, duplicate state identities and collector identities, exact envelope fields, supported coverage status and bounded structural payloads using the existing V2 validator. This does not authenticate external JSON or establish caller policy. The subsequent command must establish policy and revalidate it immediately before output.

The actual initial schema is the illustrative envelope in section 4 with the following additions and restrictions:

- Every state also includes `observed_at` as a qualified clock. Each coverage entry has exactly `collector_id`, `profile`, `coverage_status`, `reason_code`, `observed_at`, `last_success_at`, `last_attempt_at`, and `chronology`.
- Only `unknown` (null) and `legacy_unqualified` (valid stored RFC3339) clock bases are supported for this first schema; `observed_at` must be a stored non-null value. `recorded` and `inferred` are future design possibilities requiring a provenance contract, not silently accepted by this validator. State `kind` is `unknown`; producer identifiers and build identifiers must be null. The exporter engine version identifies the projection engine; the builder uses `BUILD_INFO.version`, while the validator accepts bounded version text without claiming authenticity.
- `chronology` is `ambiguous` when a first/change/verification clock is reversed, a coverage success exceeds attempt, or any supplied clock exceeds generation time; otherwise it is `unknown`. Comparisons use parsed instants rather than string ordering. No general chronology confidence or stale threshold is inferred.
- Bounds: 25,000 total states, 128 distinct state types, 128 coverage records, existing V2 structural bounds, and an 8 MiB compact JSON limit checked with a bounded serialization counter. There is no truncation. The later CLI must separately ensure its actual serialized representation and framing fit the output limit; pretty JSON is not covered by the compact bound.
- Validation acts on a parsed JSON value; it is not a duplicate-object-key-rejecting raw JSON parser or a signature verifier. It does not guarantee that permitted structural text fields contain no private information. No new host/user identity or path metadata is added to the envelope; existing profile-authorized payloads retain their original structural fields. No persistent identifier or database cursor is exposed.

Existing snapshots, live messages, BEAR ingress, Python, database schema and generated files are unchanged. Native Rust compilation, all new regressions, actual CLI policy integration, complete consumer fixtures and independent review are still required. No public contract, release, production change or 03B authorization is implied.

## 10. 03A-03C authorized CLI implementation candidate

The owner reports local protocol checkpoint `21384c6c9e58c1706e62b97ecf96707253f741a7`. Owner-run verification at `v2/verification/20261129T223156Z` reported 63 PASS, 0 FAIL, 0 SKIP, all five named protocol tests passed and the three-file scanner returned zero findings.

The experimental query `statememoryd evidence-preview [--config PATH] [--profile LIST]` uses an existing valid configuration (default location if omitted), with the selected database bound to that configuration. No database override, collection, acknowledgement, historical mode, timestamp override or output-file option is accepted. The requested ordinary scope can narrow but never expand the configured profiles. Consent is required for the requested nonempty scope under the existing authorizer; empty scope stays empty. Missing configuration is rejected, including for an empty request. The config path is checked by the existing isolation guard before loading; the config loader checks database and generated-root isolation. A schema-4 V2 database is required, including for an empty scope. No initialization or migration is attempted.

The command uses the authoritative `CollectionAuthorizer`, verifies current policy before the raw reader and after building and measuring the result, and returns only the validated ordinary value. The existing executable serializes compact JSON followed by a newline; the command reserves one byte of its 8 MiB budget for this framing. Failed read/validation errors use fixed messages rather than exposing stored values. No automatic export, generated file, collector, historical inspection or external transfer is introduced. Selection of an alternate configuration remains an existing local trust boundary, not an authentication mechanism against a same-UID attacker. Policy revalidation immediately before returning the value cannot make the subsequent stdout write atomic with an external editor; unobserved A-B-A changes and already delivered bytes are not recalled. SQLite read-only operations do not intentionally write canonical state; filesystem-level SQLite locking or existing WAL sidecar behavior is not an immutable-file guarantee. Existing consumers and contracts are unchanged.

Four actual-binary synthetic regressions cover scoped reads, empty scopes, historical and consent override rejection, missing and malformed config/database, legacy schema refusal, hidden malformed payload exclusion, protected database path refusal and database/config preservation. A unit regression exercises the actual final policy boundary following a deterministic policy change. Native compilation, tests, formatting and Clippy are required before checkpoint. The complete fixture/consumer matrix and residual visibility audit remain outstanding; no 03B or deployment authorization is implied.
