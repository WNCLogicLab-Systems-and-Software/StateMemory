# Assignment 03A-04A — nested checkpoint provenance

Baseline: `a702d7e024e083fd87814d534eb7cfb291d08041` (owner-reported clean local commit). 03A-03D owner verification `20261129T225417Z`: 63 PASS, 0 FAIL, 0 SKIP; all three named compatibility regressions passed; two changed files scanned with no findings.

## Defect and correction

A developer-attributed checkpoint row may predate the developer-only source retrieval contract. Its nested evidence, including runtime labels and evidence hashes, is not independently attributable merely from the enclosing row. Do not infer nested provenance from a migrated attribution column.

New checkpoint evidence carries `provenance_scope: developer-resolved-v1` at write time, after the existing developer-only state retrieval. Ordinary latest, first-after, and explicit-ID checkpoint readers require that marker and resolved developer attribution before selecting or decoding rows. A guarded SQLite CASE prevents invalid legacy JSON from disrupting ordinary selection. The decoded evidence must also satisfy the existing structural protocol and match its stored evidence hash. Direct comparison refuses unqualified or mismatched checkpoint evidence before reading current state. No migration stamps old rows; no historical row is deleted or rewritten by this change. The enclosing API shapes remain unchanged apart from the additive evidence marker.

## Compatibility and user impact

Latest and first-after now mean latest and first-after *eligible* checkpoint. Old unmarked rows do not serve as known-good diagnostic baselines; explicit lookup returns no checkpoint for those rows. If no eligible baseline remains, ordinary lookup/diff returns no baseline and the explicit diagnostic ID path refuses it. Record a fresh checkpoint only when the project is actually known good; never automatically recreate historical success. A repeated historical request may create a new checkpoint identity because the marker changes the evidence hash. No automatic repair, migration, historical reclassification or deletion is performed. Old checkpoint events and administrative metadata have not been changed in this slice.

The marker identifies the new writer contract, not an authenticated source or proof of the original collector's consent. Earlier observed-state rows may themselves have migrated attribution; this change does not establish original producer identity or timestamp provenance. The existing writer reads several independent state queries, not a single atomic historical snapshot. Same-user database writers can forge marker/hash pairs; the hash is only an integrity consistency check. No claim is made about hidden event counts, historical event payloads, diagnostics metadata outside the checkpoint baseline path, external consumer compatibility or performance. Those require separate audit and qualification (03A-04B and exit review). The new evidence-preview schema is unchanged.

## Required native tests

- `checkpoint_provenance_excludes_legacy_before_selection_and_decode`: marker written, unmarked and invalid JSON rows excluded before selection/decode, unresolved row excluded, earlier and later qualified baselines selected correctly, direct legacy comparison refused, historical bytes and row count preserved.
- `checkpoint_provenance_rejects_mismatched_qualified_evidence`: stored and direct-comparison evidence with a mismatched hash refused.

Run the full isolated verifier including existing checkpoint idempotency, diagnostics, outcome/recovery, privacy and snapshot regressions; scan the changed paths. No independent acceptance, release, deployment or 03B authorization follows from this slice alone.
