# Assignment 02D — Live delivery privacy and compatibility

Status: managed resident implementation accepted with documented limitations at the 02D source checkpoint. Owner-run native qualification and independent source review are complete for the accepted scope. Consumer-side schema-2 compatibility remains gated before deployment. See [02D acceptance record](PRIVACY_02D_ACCEPTANCE.md).

## Delivery boundary

The resident live server uses the existing `SharedPolicyState`. Policy reload, subscription admission, enqueue and nonblocking socket writes serialize through that state's lock. A process-local admission generation changes when a different source configuration is observed, including invalid or unreadable policy. An observation producer captures its configuration, authorizer and generation together. It may not enqueue to a later generation, including an observed A → B → A configuration sequence.

The live socket disconnects existing subscribers on a generation change and discards every unsent frame or frame suffix. Invalid policy rejects subscriptions. Subscribers must reconnect and read a currently authorized snapshot. An explicitly empty profile selection may connect but receives no profile evidence. The server does not reuse a truncated stream: clients must discard a final incomplete NDJSON record at EOF. Bytes already accepted by the OS socket buffer before revocation is recognized cannot be recalled and may be read later. There is no claim of a kernel transaction with an external config editor, or detection of changes that occur and revert without being observed.

The resident producer uses the policy-bound API; direct raw/unscoped publication cannot bypass that server. The unmanaged server remains a low-level library/test facility, not an authorized resident entry point. Its database publication helper now requires explicit profile scope.

## Live wire schema 2

The resident producer emits `protocol: logiclab-statememory-event`, `schema_version: 2`. `revision` is the count of ordinary-visible V1 events through this event, under the admitted profile selection. `event_id` is `sm-visible-<revision>`. It no longer contains the internal SQLite row ID. A gap may represent visible history that did not generate a live notification; it must not imply hidden history. Unknown attribution remains hidden. These values are scope-local view coordinates, not global durable event IDs, authentication tokens, or replay cursors. They may change across profile changes, deletion or database replacement. A reconnect is a new subscription; refresh the ordinary snapshot and do not use old-scope identifiers to deduplicate new-scope messages.

The validator continues accepting legacy schema 1 live-event fixtures; the managed resident endpoint does not emit schema 1 as a fallback, because that would reintroduce the global-ID disclosure. Snapshot and BEAR-ingress schema validation are unchanged. Existing consumers must explicitly qualify schema 2 and reconnect behavior before deployment. No BEAR code or production resources are changed here.

Ordinary V1/V2 snapshot and CLI revision counts are likewise view-local; they do not advance for hidden rows. Reconciliation adapter summaries report scoped counts rather than internal global cursors. If count retrieval fails the affected summary field is null rather than a raw cursor. Internal storage/diagnostic cursors are not migrated by this patch.

## Qualification required

- Deterministic real Unix listener tick with a small send buffer: partial frame, queued tail, revocation recognized elsewhere, EOF without subsequent server-buffered bytes, then successful new subscription; stale A → B → A producer is rejected.
- Threaded actual Unix listener: hidden predecessor/interleaved rows do not affect visible ordinals; idle subscriptions revoked; invalid policy disconnects; authorized delivery still works; raw publication rejected.
- Unreadable source restored to identical bytes must recover without reusing admission generation.
- Synthetic Core-only reconciliation with retained Developer events: ordinary adapter summaries must exclude their revisions.
- Complete isolated verifier, formatting, strict Clippy, existing compatibility fixtures and consumer requalification. Measure the cost of repeated source checks and visible-prefix counting on representative history volumes; no performance result is asserted.

## Historical follow-up noted during the original IPC patch

The accepted 02D candidate subsequently added profile-filtered diagnostic queries, scoped references, and ordinary CLI subset enforcement. The paragraph below records the original review item, not an uncorrected claim about the accepted candidate. Residual provenance and visibility obligations remain tracked in the acceptance record and 03A/03C.

The existing project diagnostic/checkpoint/outcome/incident command paths require a focused ordinary-visibility review. In particular, `correlation.rs` selects software/core and subject-matching history without profile attribution predicates in several query paths; `cli.rs`, `checkpoints.rs` and `incidents.rs` expose internal revision or event identifiers. Do not infer broad DP-03 closure from the live fix. Preserve internal history and evidence identity, but gate ordinary diagnostic results on the current authorized profiles and avoid hidden-record metadata disclosure. Scope and qualify this separately; do not commence Assignment 03 or release until the owner and independent reviewer resolve the remaining privacy gate.
