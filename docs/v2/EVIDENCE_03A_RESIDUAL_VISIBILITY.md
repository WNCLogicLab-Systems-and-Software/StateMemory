# 03A-04B — residual evidence visibility

Baseline: owner-reported clean commit `bfaef319651c7c72bf98b52d2a449a2ad8f26366`, 03A-04A verifier 63/0/0 and two named regressions passed.

## Corrections

- Incident selection now requires the 03A-04A writer marker before choosing a baseline or recovery, then uses the same checkpoint decoder and integrity validation as other ordinary checkpoint paths. Invalid unmarked JSON is ignored before decoding. Corrupt marked evidence fails the query, rather than being silently accepted. No old rows are mutated. Legacy checkpoints may no longer delimit incidents; record a new checkpoint only after an actual known-good result.
- Modern attributed V1 history list/date/type and V1/V2 summary queries filter resolved authorized profile rows in SQL before payload or metadata decoding. The modern limited lists apply their limit after filtering. Malformed hidden rows cannot block these readers. Explicit unscoped history and the earlier schema-without-attribution compatibility classifiers remain unchanged; legacy compatibility is not the evidence-preview provenance contract.
- `status` and `doctor` carry additive `access_mode: administrative` and `metadata_scope: whole-database` fields. They retain whole-database operational metadata (including paths and size) and are not ordinary evidence exports. These labels are not new authorization controls. Do not forward these outputs as scoped evidence. No existing output fields are removed. The preexisting restore-isolation test used an owner-specific absolute path and changed process-global environment variables. It is replaced with an executable-level test using a synthetic HOME, protected sentinel and explicit replace request; no real production path is touched.

## Identifier review and remaining limitations

The existing diagnostic serializer projects all nested event references through `scoped_event_ordinals` and the incident serializer uses the same mapping, including the public incident ID. Raw database IDs are internal to these flows. The ordinals are scope-relative and not durable across scope changes, purge, or reattribution. Existing 02D differential tests check ordinary report and incident equality and outcome-reference agreement. Live protocol schema 2 uses a separate session-local ordinal; do not interpret it as a durable database key. Do not alter existing snapshot or live schemas for this slice.

Historical checkpoint event metadata can still appear as historical observations; it is not a qualified baseline. The marker and hash do not authenticate historical collection. Existing snapshot/legacy readers, derived view publication, whole-database maintenance, same-user writers and historical performance remain distinct surfaces, not covered by the new modern history differential regression. Native qualification and independent exact-candidate review remain required. External BEAR clients and actual Obsidian visual acceptance remain unqualified.

## Native qualification

Run all isolated verifier gates and confirm `evidence_visibility_incidents_require_qualified_boundaries`, `evidence_visibility_modern_history_filters_before_decoding`, and `evidence_visibility_administrative_outputs_are_labeled`. Re-run the existing project diagnostic differential, attribution compatibility and 03A regressions. Confirm the relocated `restore_database_rejects_protected_production_path` regression. Scan all six changed source/test paths plus this document. No production installation, data migration, history purge, push, release or license mutation is authorized.
