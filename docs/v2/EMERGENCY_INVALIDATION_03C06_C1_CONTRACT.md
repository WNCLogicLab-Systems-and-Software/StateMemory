# 03C-06-C1 emergency projection invalidation contract

## Authority and protected baseline

Owner-forwarded CF-01 only. Required checkout and develop/developer-preview branch;
protected commit59a28ac7e22b76249b62ea69a2834bee04ed4924,
tree71ddf230f1b18e5de92041ad594f5fecad65bbf6,
parent7ab8fe2f2e0c246683b63dc6131f5037f9cabf22. Prior archive SHA-256
a07ff5a072ba308dea04a64c9d67c6c581a256c0d87e7b6ef6bab7ed111814b6.
03C06 and all historical receipts remain intact. Chief accepted IQ01-IQ06; IQ07/CF01
requires corrected candidate review. Chief source observation was not a Chief runtime
reproduction. Native synthetic implementer reproduction is distinguished below.

## Native CF-01 disposition and narrow correction

`refresh_visibility_projections` first invokes its unchanged retained refresh body.
Only if that returns failure does emergency invalidation run. Previously each of its
three sequential operations used `?`, allowing generated cleanup failure to skip V1
and V2, or V1 failure to skip V2. Native RED attempt4 reproduced this with actual
production APIs and disposable destinations:1PASS/8FAIL. Attempts1-3 contain compilation
or fixture expectation errors and are preserved, not counted as defect reproductions.

All three existing operations are now called independently in the same order:
ownership-aware generated cleanup with empty profiles; existing V1 empty-scope atomic
snapshot publisher; existing V2 empty-scope atomic snapshot publisher. Each result is
captured before aggregation. No alternate writer, ownership inference, permission
mechanism, retry service, collector, schema, protocol or dependency is introduced.

If all emergency operations succeed, return the original refresh error unchanged.
Otherwise return the existing `ReconcileError { code: &'static str }` type, with one
of seven fixed component combinations. Prefix remains
`visibility_projection_refresh_failed_emergency_`; suffixes are `generated`, `v1`,
`v2`, `generated_v1`, `generated_v2`, `v1_v2`, `generated_v1_v2`.
These identify failed attempts, not successful deletion or safety of every file.
No raw path, observed content, environment, or underlying database/I/O error enters
this bounded error code. The ordinary success return and inner refresh body are unchanged.

## Caller and publication contracts

`verify_operation_policy` propagates refresh errors and never returns policy success
on revocation. Scan converts the error to its existing unauthorized variant. CLI
finalizers and resident observer/service map failures to existing bounded
`policy_projection_refresh_failed` unauthorized outcomes. Resident projection revision
advances only on success; startup does not admit IPC after refresh failure. These
callers are unchanged; their existing generic outward errors remain intentional.
Direct refresh/verify callers can inspect the component error code.

GeneratedSession/generated_cleanup retain sole generated-file ownership authority.
Corrupt/symlinked manifests reject mutation; human-authored, human-modified and
unmanifested files and foreign temporary files remain preserved. A failed cleanup can
have partial effects and does not promise transactional rollback. An error code does
not certify inaccessible destinations safe. Successfully replaced snapshot destinations
contain empty authorized scope; preserved human conflicts may still contain old evidence.
The snapshot publishers retain their established private, owned-parent, symlink-parent,
size, temp-file, atomic persist and durability checks. No broader atomicity or same-UID
hostile mutation guarantee is claimed.

## Deterministic fixture and acceptance matrix

New native suite `emergency_invalidation_03c06_c1` exercises actual production refresh,
GeneratedSession cleanup, and both publishers. It calls no collectors or external
commands. Initial Core+Developer admission produces actual V1 and V2 Developer evidence
and managed project views, an explicit checkpoint, failed outcome and V1 event. Core remains admitted when Developer consent/profile is
removed. Invalid selected Core coverage deterministically fails ordinary V1 construction
before ordinary publication; empty emergency scope excludes that row. No hidden row is
decoded to induce the emergency error.

Destination failures use a corrupt manifest or a symlinked manifest, and nonempty
directories at the actual snapshot destinations. They do not depend on UID/root/chmod
behavior. Previously published bytes are preserved explicitly inside blocked destination
fixtures as `previous-publication.json`, showing that unresolved destinations retain
prior material and are not certified cleaned. Restoring consent alone does not fix
filesystem obstructions; fixtures explicitly remove their own obstructions and restore
valid Core coverage before checking subsequent authorized recovery.

Bits:1=generated cleanup failure,2=V1 failure,4=V2 failure. Tests cover every mask0-7,
plus a symlink-manifest variant of1. Accessible snapshot assertions require current
publication clock, empty state arrays and absence of synthetic Developer canary; blocked
destinations retain their prior-publication file. Cleanup success removes the owned
project dashboard; cleanup failure preserves its original bytes. Each scenario checks
human/unmanifested/modified notes, generated and export foreign temp files, exact canonical
rows before/after failure, subsequent authorized refresh and unchanged canonical rows.
The symlink target bytes are preserved. No ownership bypass occurs during recovery.

| Required control | Native coverage |
| --- | --- |
| 1 successful emergency unchanged | c1_emergency_success_preserves_original_refresh_failure (mask0) |
| 2 cleanup failure cannot block accessible snapshots | c1_generated_failure_does_not_block_v1_or_v2 (mask1) |
| 3 V1 failure cannot block V2 | c1_v1_failure_does_not_block_v2 (mask2) |
| 4 V2 failure reported | c1_v2_failure_is_reported_after_other_attempts (mask4) |
| 5 multiple independent failures | masks3,5,6,7, literal bounded error combinations |
| 6 revoked ordinary evidence absent in invalidated outputs | every accessible V1/V2 assertion, masks0-6 |
| 7 unresolved destinations never reported safe | all error masks1-7; original refresh remains failure at mask0 |
| 8 human-authored and human-modified preserved | all9scenarios |
| 9 foreign temporary files preserved | all9scenarios, generated and export roots |
| 10 corrupt/untrusted manifest grants no deletion | masks1,3,5,7 and symlink variant |
| 11 canonical history unchanged | exact typed raw row comparisons across all7canonical tables, all9scenarios |
| 12 restored consent supports recovery | all9scenarios after fixture obstruction removal and Core evidence repair |

Canonical tables compared: observed_states,events,collector_coverage,v2_states,
v2_events,v2_collector_coverage,v2_checkpoints. Project outcomes reside in canonical
V2 events. Fixture policy and obstruction setup/repair are explicit test actions,
not product history mutations or automated product repair.

## Qualification, privacy and feature freeze declaration

Require one independent scoped source review, all242inherited named regressions and
all823inherited primary Rust executions plus new native controls;63precommit and63exact
verifier gates including strict Clippy/format/locked offline builds; frozenPython156tests
plus5subtests; separate frozen local candidate and120authorization repetitions
(100resident+10disabled+10malformed). No inherited assertion may be weakened.
Final logs and machine receipt establish observed results; this source contract alone
is not evidence that pending runs passed. Exact corrective diff, three changed-source
identities, source review bindings, original/packaged screened log identities, failed
attempts, matrices, source/privacy scans, manifest/CRC and separate JSON/SHA are supplied.

Historical03C06changed source/package0exact/0heuristic/0unscanned; cumulative23historical
heuristics; tracked historical105exact/192heuristic/13unscanned remain disclosed without
rescanning protected trees. Inherited03C05package3exact/6heuristic findings and9protected-line
records remain separately disclosed. No allowlist expansion or historical source sanitation.
Unknown host/machine exact-value coverage NOT_SCANNED. Screened review copies remove
only task-disclosed local paths/values and known synthetic identifier presentation; exact
source and diff remain unchanged. Screening is disclosed with separate original and
packaged hashes. Public-distribution readiness NOT_ESTABLISHED.

Return **FEATURE_FREEZE_CANDIDATE_FOR_CHIEF_AND_OWNER_REVIEW** after qualification.
CF01 engineering disposition is corrected and locally qualified only when backed by
final receipts. Final Chief acceptance and owner feature-freeze acceptance remain pending.
DP17 OWNER_ACCEPTANCE_REQUIRED; actual Obsidian rendering NOT_RUN; Assignment04 gated.
No production/demo/owner-vault access, live inventory, network, model/provider, install,
sudo, actual project scripts, new features, schema/dependency/protocol version changes,
Allied/Codex memory writes, push, merge, deployment, publication or release.
