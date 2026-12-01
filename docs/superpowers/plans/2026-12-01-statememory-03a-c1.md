# StateMemory 03A-C1 Implementation Plan

Goal: Correct chronology without changing stored representations, schema, privacy or provenance.

Architecture: Reuse chrono RFC3339 parsing at the SQLite query boundary. Scope queries by existing visibility, project and category predicates before exact temporal ordering and limits. Preserve id as the equal-instant tie breaker. No unrestricted application-side history scan.

Spec: Owner-authorized Assignment 03A-C1, 2026-12-01.

- [x] Reproduce checkpoint, incident, diagnostic and history failures with native synthetic tests.
- [x] Introduce one shared exact timestamp comparison implementation and integrate the five named modules.
- [x] Verify nanoseconds, offsets, mixed representations, dense limits, strict/inclusive intervals, stored-local-date semantics and hidden malformed noninterference.
- [ ] Run full native verification and cumulative privacy screening; preserve individual counts and exclusions.
- [ ] Commit the candidate and prepare a hash-bound local review package, awaiting independent review and owner acceptance.

Restrictions: no production access, deployment, schema migration, license change, publication, main merge or Assignment 03B.

Worker review: initial accepted extended-fraction regression reproduced and corrected. Follow-up static review reports no remaining actionable findings; independent acceptance remains pending. Initial full verifier: 62 PASS / 1 FAIL (resident policy startup/config-change race); unchanged focused regression rerun passed. Preserve both outcomes in final evidence.
