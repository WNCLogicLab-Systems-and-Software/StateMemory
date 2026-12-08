# Assignment 02D — Live delivery privacy and compatibility

Status: protocol specification for the resident live-delivery path. Consumer-side schema-2 compatibility must be qualified separately before deployment.

## Delivery boundary

The resident live server uses the existing `SharedPolicyState`. Policy reload, subscription admission, enqueue and nonblocking socket writes serialize through that state's lock. A process-local admission generation changes when a different source configuration is observed, including invalid or unreadable policy. An observation producer captures its configuration, authorizer and generation together. It may not enqueue to a later generation, including an observed A → B → A configuration sequence.

The live socket disconnects existing subscribers on a generation change and discards every unsent frame or frame suffix. Invalid policy rejects subscriptions. Subscribers must reconnect and read a currently authorized snapshot. An explicitly empty profile selection may connect but receives no profile evidence. The server does not reuse a truncated stream: clients must discard a final incomplete NDJSON record at EOF. Bytes already accepted by the OS socket buffer before revocation is recognized cannot be recalled and may be read later. There is no claim of a kernel transaction with an external config editor, or detection of changes that occur and revert without being observed.

The resident producer uses the policy-bound API; direct raw/unscoped publication cannot bypass that server. The unmanaged server remains a low-level library/test facility, not an authorized resident entry point. Its database publication helper now requires explicit profile scope.

## Live wire schema 2

The resident producer emits `protocol: logiclab-statememory-event`, `schema_version: 2`. `revision` is the count of ordinary-visible V1 events through this event, under the admitted profile selection. `event_id` is `sm-visible-<revision>`. It no longer contains the internal SQLite row ID. A gap may represent visible history that did not generate a live notification; it must not imply hidden history. Unknown attribution remains hidden. These values are scope-local view coordinates, not global durable event IDs, authentication tokens, or replay cursors. They may change across profile changes, deletion or database replacement. A reconnect is a new subscription; refresh the ordinary snapshot and do not use old-scope identifiers to deduplicate new-scope messages.

The validator continues accepting legacy schema 1 live-event fixtures; the managed resident endpoint does not emit schema 1 as a fallback, because that would reintroduce the global-ID disclosure. Snapshot and BEAR-ingress schema validation are unchanged. Existing consumers must explicitly qualify schema 2 and reconnect behavior before deployment. No BEAR code or production resources are changed here.

Ordinary V1/V2 snapshot and CLI revision counts are likewise view-local; they do not advance for hidden rows. Reconciliation adapter summaries report scoped counts rather than internal global cursors. If count retrieval fails the affected summary field is null rather than a raw cursor. Internal storage/diagnostic cursors are not migrated by this patch.
