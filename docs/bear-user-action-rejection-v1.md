# BEAR user-action rejection compatibility

Base: canonical `main` at `13fa2524ba185191067ded537882c00fc47e70f8`.

The existing `bear-provenance` schema version 1 accepts category `user-action`,
event type `user_action.rejected`, and exactly these details:

```json
{
  "action": "application.launch",
  "outcome": "rejected",
  "reason_code": "application_id_mismatch"
}
```

Actions are limited to `application.launch`, `window.focus`, and `unsupported`.
The subject must equal the action, and outcome must be exactly `rejected`.
Reason codes are the 23 finite BEAR pre-effect boundary codes listed in
`v2/src/protocol.rs`. `application_launch_failed` is excluded because it occurs
after a launch attempt. `context_changed_unexpectedly` is included because a
read-only window resolver can report that failure before the focus effect.

Unknown root or detail fields, missing fields, incorrect types, arbitrary
action/reason/outcome text, and subject mismatches are rejected before storage.
Only validated protocol metadata and the three bounded details use the existing
ingestion, storage, ACK, and idempotency paths. No new database or transport is
introduced. Existing application, game, and window provenance is unchanged.

Persistence tests use temporary databases to verify `persisted`, `duplicate`,
exact stored metadata/details, all allowed actions/reasons, private payload
rejection with zero inserted events, and same-ID content conflict without
overwrite. The valid fixture is byte-identical to the one checked by WorkbenchOS's
rejection serializer on `feature/bear-user-action-rejection-provenance-v1`.

No deployed StateMemory or BEAR service, installed binary, production database,
or systemd configuration is changed. Local compatibility tests do not establish
that an older running receiver supports this event before deployment.
