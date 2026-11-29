# Assignment 03A — Evidence provenance, freshness and schema compatibility

Status: OWNER_AUTHORIZED; INITIAL IMPLEMENTATION CANDIDATE UNQUALIFIED.

Accepted engineering baseline: `d1dc7e45d6dc1ecabdd42260f624c2e9f1deb440`. The documentation-only acceptance commit must be separate from subsequent 03A implementation. Use the existing private development worktree and isolated fixtures; all restrictions in `AGENTS.md` and `PRIVACY_02D_ACCEPTANCE.md` remain in force.

## 1. Goal

Make StateMemory evidence interpretable without inventing observations, sources, recency, causal relationships, or privacy scope. Keep existing wire contracts stable until a versioned replacement is qualified. Do not add hardware or runtime collectors, repair authority, automatic cloud transmission, or new AI dependencies in this assignment.

## 2. Initial source audit (accepted baseline)

The following source findings were inspected at the accepted SHA. The first two source files were also verified against the exact Git blob identities in the owner-provided source archive.

| Source | Observation | Consequence |
| --- | --- | --- |
| `v2/src/v2_observation.rs`, `record_v2_observation_tx` | Ignored-field-only changes take the normal state-upsert path, despite returning `changed: false` and emitting no event. | A dynamic reading can incorrectly advance the semantic change clock. |
| `v2/src/v2_storage.rs`, `put_v2_state_conn` and row decoders | Storage has first-observed, last-changed, last-verified, last-success and last-attempt fields. Null timestamp fallback and legacy migration may substitute `observed_at`. | Historical precision cannot be inferred from such values. |
| `v2/src/v2_snapshot.rs`, `build_v2_snapshot_with_profiles` | Exports schema 1, coverage status/observed time/reason and state subject/observed time/payload; the stored freshness clocks are omitted. The profile scope is optional at the low-level builder. | Export consumers cannot distinguish state change from collector verification; caller audit is required before adding a new ordinary export. |
| `v2/src/v2_protocol.rs`, `validate_v2_snapshot` | Schema 1 rejects unknown root, state and coverage fields. | Adding fields directly would break strict consumers; a versioned compatibility plan is required. |
| `v2/Cargo.toml`, `v2_storage.rs`, `docs/v2/LIVE_PRIVACY_02D_PROTOCOL.md` | Package version 2.0.0-alpha.0, V2 DB extension schema 4, V2 snapshot schema 1, managed live-event schema 2 are separate contracts. | A common version number must not be inferred. |

Do not change the legacy snapshot meaning as an incidental side effect of new work. The legacy schema is still the default until compatibility qualification and explicit promotion.

## 3. 03A-01 — Freshness storage correction (first implementation slice)

Patch `v2/src/v2_observation.rs` and `v2/src/v2_storage.rs` to distinguish semantic changes from ignored dynamic-field refreshes. Reuse the existing transactional write path and state validation. A refresh updates the payload/hash, legacy payload observation time and last verification, without changing first observation or last semantic change or emitting a new event. An identical observation advances verification only; a meaningful field change advances change and verification times and creates the normal event. Retain legacy observed-time behavior for compatibility. Do not backfill or repair historical timestamps in this slice.

Extend the existing `ignored_dynamic_field_updates_state_without_new_event` regression with synthetic timestamp assertions for a dynamic refresh, unchanged sample and semantic change. Validate locked Cargo check/tests, strict Clippy, formatting and the complete isolated verifier; then verify scoped privacy scanning. The supplied patch has passed applicability and synthetic SQLite checks against extracted baseline/candidate SQL, but has not yet compiled or run in Rust.

## 4. 03A-02 — Define the versioned evidence contract

Deliver an explicit version register covering package/product, database schema (V1 and V2 extension), export wire schema (V1/V2), live event, BEAR ingress and generated-manifest formats. Separate identity, attribution, source provenance and confidence. Define unknown/null semantics and migration provenance; missing producer/build metadata must be unknown, never invented. Establish a stable source descriptor that identifies a collector/producer/build only when actually recorded. Do not expose usernames, host identifiers, internal paths or hidden-profile existence in ordinary metadata. Differentiate directly observed data, reconstructed history, derived summaries and user-reported outcomes.

Freshness semantics for new contracts:

- `first_observed_at`: first known observation in the current retained record lineage, not installation time.
- `last_changed_at`: last known semantic change, not every verification or ignored dynamic reading.
- `last_verified_at`: last successful verification of this state; a retained state may remain visible after a later collection failure.
- `last_attempt_at`: actual most recent collector attempt when known.
- `last_success_at`: actual most recent successful collection when known; not advanced by degraded or unavailable attempts.
- `generated_at`: publication time, never evidence freshness.

A legacy migration/backfill or fallback is not necessarily proof of a true first observation/change. Distinguish inferred/legacy values from directly recorded timestamps, or use explicit unknown if the evidence cannot establish the distinction. Define chronology, deletion/reappearance, retention, partial collection, and out-of-order observations; avoid assuming wall clocks are monotonic. Do not add a global arbitrary stale-age threshold.

## 5. 03A-03 — Implement versioned privacy-aware export and fixtures

After the first slice is qualified, implement a deliberately versioned richer export using the existing authoritative privacy and projection architecture. Keep legacy strict validators and current files compatible; use explicit version selection or a separate versioned surface until qualified. Require explicit ordinary profile scope, verify policy before publication/return, filter attribution before deriving metadata, and fail closed for invalid or missing authorization. Preserve canonical SQLite evidence. Audit actual publication and query callers, including optional unfiltered snapshot helpers. Separate ordinary metadata from administrative database-health envelope data. Do not introduce additional unfiltered public entry points.

Create synthetic workstation fixtures covering Core-only, Developer-only, combined profiles, empty scope, unresolved historical records, healthy empty coverage, degraded and unavailable coverage, later verification without change, ignored field updates, unknown legacy provenance, out-of-order timestamps, and hidden canaries. Validate both protocol versions, malformed/unknown schema rejection, payload limits, ordinary output noninterference (including counts, timestamps and identifiers), and legacy consumer compatibility. Document schema-2 live consumer reconnect behavior, scope-local coordinates, partial NDJSON EOF handling, and no claim of replay/deduplication across scopes. Qualify the available consumers without touching production or BEAR/BJARKI. Record unavailable consumers as blockers before deployment.

## 6. 03A-04 — Closure of carried limitations

Review historical nested checkpoint evidence, scope-local references, and remaining diagnostic ordinary outputs. Distinguish confirmed source defects from historical-data limitations. No silent migration or deletion of canonical evidence. Record a concrete policy and regression for any newly confirmed material leak. Defer collector expansion to 03B, diagnostic-rule expansion and visual views to 03C, destructive history management to 04, and performance qualification to 06 (measure limited regression cost in 03A as needed).

## 7. Exit gate

Separate implementation commits, exact source/tree and evidence hashes, unchanged privacy boundaries, documented protocol compatibility and bounded synthetic fixtures. Require actual locked native compilation, tests, strict Clippy, formatting, Python V1 regressions, complete isolated verifier, scoped privacy scan, clean candidate rerun, independent source review, and owner acceptance. Record test counts and limitations honestly. Keep historical documentation and demo distribution blocked. Stop at the 03A gate; do not begin 03B, deploy, merge to main or publish a release.
