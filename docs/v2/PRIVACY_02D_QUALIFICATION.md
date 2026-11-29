# Assignment 02D — Engineering qualification candidate

Disposition: ENGINEERING_QUALIFICATION_PASSED; INDEPENDENT_ACCEPTANCE_PENDING.

Baseline: `b4849e913a14b55871a304a6fae70cf079c7f60a`. Branch: `develop/developer-preview`.

## Scope

- SM-R01: compatibility scan and reconciliation policy revalidation.
- SM-R02: deferred targeted/resident publication and startup visibility refresh.
- SM-R03: synchronized live IPC revocation, generation invalidation, partial-frame disconnects and visible event references; live protocol schema 2.
- SM-R04: conservative interrupted-publication ownership and preservation of ambiguous or externally modified files.
- Additional DP-03 work: profile-filtered diagnostic queries, scoped event references and ordinary CLI profile-override restrictions for history, v2-history, inventory and computer-map.

## Owner-run qualification

- 2026-11-29 UTC; verification evidence directory `v2/verification/20261129T083007Z`.
- Full verifier: 63 PASS, 0 FAIL, 0 SKIP (working-tree candidate).
- Rust: 443 reported passing test executions summed from test-result lines; includes nested/subprocess executions where present. Not a count of unique tests.
- Python: 156 passed plus five subtests.
- Formatting, locked check/test/build and strict Clippy: PASS.
- New ordinary CLI scope regression explicitly passed in the Cargo test log.
- Expanded scanner: 31 changed source/test/tool/document files, zero exact or heuristic findings, no unscanned artifacts, no allowlisted findings. Scanner coverage is limited; it does not establish the absence of all secrets.

## Boundaries and outstanding qualification

This is a candidate, not independent acceptance. Historical nested checkpoint provenance, full schema-2 and scope-local-reference consumer compatibility, long-lived database performance and remaining collection-override semantics require review. No canonical history deletion or production migration is authorized. Existing historical documentation and owner demonstration artifacts remain blocked from distribution. DP-17 remains OWNER_ACCEPTANCE_REQUIRED. No main merge, release, tag, license decision, public distribution or Assignment 03 authorization. Canonical remediation ledger dispositions remain subject to independent review and owner acceptance.

Rerun the isolated verifier on the clean committed candidate and record its exact SHA and results before private branch publication and independent review.
