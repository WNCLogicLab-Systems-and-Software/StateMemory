# 03C-02A evidence access matrix and corrective plan

Protected baseline: `e9f4c265a530974421eb219490c88ccbc2300f6b`, tree
`df0f3f467f11ab43ce33e83342abfff9b2499d68`, clean development checkout.
Discovery archive SHA-256: `0a4b98327ec9fe07dd8ed464600fa8160dc197a9385bda53aed53b3c4e6c054a`;
all 32 manifest entries verified before implementation. The forwarded assignment
supersedes its proposed implementation order and escalates F-03C-05 for the
confirmed Computer Map consent bypass. Other findings remain separately gated.

## Authority and interpretation

Configuration selection is local policy authority, not authentication against a
same-UID user. Database overrides select retained storage, never grant consent.
Use `CollectionAuthorizer`, existing attribution readers, and source-byte
revalidation; no new policy system, schema, protocol, dependencies or defaults.

Ordinary requests may narrow selected profiles. Admit the requested scope through
the existing consent contract: acknowledgement plus consent coverage; absent
`consented_profiles` retains the accepted Core fallback after acknowledgement.
Explicit empty consent grants no nonempty ordinary scope. Missing/malformed
policy must not disclose ordinary evidence. Explicit empty selected/requested
scope remains a valid empty projection under an existing valid configuration.
Retained disabled evidence is never deleted to achieve visibility filtering.

Historical access is distinct: explicit historical intent plus
`historical_access_enabled` and an explicit scope. Its existing default remains
unchanged. No collection consent is added to deliberate historical inspection.
The convenience historical flags mean all retained history; a simultaneous
profile request must be honored or rejected, never silently ignored.

## Command-by-command matrix (recorded before implementation)

In the table, ordinary admission means existing valid config, requested scope
within selected profiles, `CollectionAuthorizer::from_config(..., false)` before
sensitive reads, and `verify_current()` immediately before returning output.
Revocation/invalid policy produces structured denial without stored values.
Filtering precedes decoding, counts, references and limits in existing scoped
readers. Administrative whole-database labels describe scope, not OS controls.

| Interface | Mode and configuration authority | Selection / consent / requested scope | Admission and final publication | Missing/malformed, revocation, retained evidence | DB override / compatibility |
| --- | --- | --- | --- | --- | --- |
| `computer-map` | Ordinary, explicit/default config | Requested profiles narrow selection; matching consent required | **Correct** missing consent admission and final check | Deny unavailable policy or unconsented nonempty request; retain rows | Existing override preserved; healthy JSON unchanged |
| `inventory` | Ordinary, explicit/default config | Same as Computer Map | **Correct** same shared omission | Same | Override preserved; inventory envelope unchanged |
| `history --summary` | Ordinary, explicit/default config | Same scoped consent | **Correct** admission and final check | Same; hidden rows excluded from summary counts/dates | Override preserved; summary unchanged |
| `v2-history --summary` | Ordinary, explicit/default config | Same scoped consent | **Correct** admission and final check | Same | Override preserved; schemas 1–3 limitations assigned to 04 |
| Above commands with `--include-historical-disabled` (Inventory has no such flag) | Explicit historical, config historical policy | Deliberate all-history request; no collection consent | Existing historical admission; revalidate source policy before return | Malformed policy denies; missing-policy behavior must be reviewed; historical-policy revocation denies | Override preserved; historical labels retained; reject ambiguous `--profile` combination |
| `historical-inspect` | Explicit historical, config historical policy | Required `--scope`, `--unresolved` or `--all`; never implicit ordinary consent | Existing historical admission; inspect final source check | Disabled policy denies; retain history; do not change default | Existing override/audit support; preserve documented scoped inspection |
| `evidence-preview` | Ordinary, existing policy-bound config | Narrow requested profiles, consent authorizer | Already checks admission and final policy | Existing fixed denials; empty scope valid; malformed hidden payloads excluded | No override, historical or acknowledgement options; frozen protocol unchanged |
| `project-diagnose`, `project-incidents`, `project-checkpoint`, `project-outcome` | Ordinary Developer policy | Existing selected/requested Developer scope and consent | Existing authorizer + final checks | Denial on revoked Developer; scoped retained history | Existing overrides; checkpoint identities/causation unchanged |
| `status` coverage fields | Administrative envelope containing profile-derived counts | Coverage requires admitted current selected scope and consent | Reproduced count disclosure; corrected without blocking administrative metadata | Unconsented/missing policy withholds coverage as null counts plus `access_status: withheld`; valid empty scope produces zero counts; whole-DB bytes/path remain administrative | Override preserved; healthy authorized shape unchanged |
| `doctor`, `version` | Administrative health/build metadata | No ordinary detailed evidence projection | Existing health/build checks | Whole-DB inspection intentionally available | Existing DB override; no consent imposed on administrative operation |
| `backup`, `restore`, `purge` | Explicit administrative lifecycle | Deliberate DB/file operation | Existing lifecycle/ownership guards | Retention/removal behavior unchanged | Existing override preserved; no OS access-control claim |
| `scan`, `reconcile`, direct Core/Developer/Toolchain/Context previews and scans | Collection plus ordinary output/export | Existing collector authorization and requested profile handling | Existing startup/dispatch and final source checks | Existing invalid-policy denial/revocation invalidation | Preserve existing synthetic qualification and healthy output |
| `current-v1.json`, `current-v2.json` | Existing snapshot publication through authorized callers | Scoped current profiles | Existing publication guards; test nonregression | Existing delivered file bytes are not recalled by a read command | Frozen V1/V2 JSON, schema and chronology preserved |
| Generated evidence views | Ordinary publication, manifest ownership | Existing current selected/consented profiles | Existing caller and manifest publication policy | Revocation prunes only owned unmodified views; human files preserved | No demo vault; no renderer redesign |
| `vault-init` | Administrative scaffold publication, no DB evidence read | Existing selected profiles control scaffolding | Existing manifest ownership guards | Does not disclose retained observations; collection consent not imposed on empty scaffold creation | No owner/demo vault access; no redesign |
| Resident IPC delivery | Ordinary current-policy delivery, `SharedPolicyState` | Existing per-client/current scope intersection | Existing revision/current-policy checks and queue invalidation | No stale queue delivery after recognized revocation | Wire versions and scope-local references unchanged |
| `vault-verify`, systemd config/status helpers | Administrative configuration/file integrity | No new evidence projection | Existing guards | No additional ordinary evidence admitted | No installed units or production access during this assignment |

## Regression-first execution plan

1. Add native executable tests with persisted synthetic Core/Developer evidence,
   content assertions and byte-preservation checks. Record baseline RED separately
   for Computer Map, Inventory, History, V2 History and status coverage. Preserve
   positive historical and Evidence Preview controls.
2. Correct demonstrated ordinary paths through a shared CLI admission helper and
   final policy check. Preserve healthy shapes; use existing readers. Add native
   policy-change publication tests using the actual finalizer, without production
   test hooks. Review historical admission/source identity independently.
3. Exercise partial consent, explicit scope/empty scope, invalid/missing policy,
   DB overrides, hidden malformed rows, counts and limits. Carry generated-view,
   resident delivery, exact chronology and frozen Python regressions unchanged.
4. Obtain one independent scoped security/correctness review, resolve supported
   findings, then full precommit 63-gate verification and source privacy scans.
5. Freeze a separate corrective commit, verify commit/tree and run full exact-commit
   qualification plus 100 resident + 10 disabled + 10 malformed authorization runs.
   Reconcile counts; bind receipts to source identity; preserve failed attempts.
6. Build the requested review ZIP and validation JSON/SHA-256 with manifest,
   source/diff identities, RED/GREEN, review, privacy and qualification evidence.
   Chief/owner acceptance remains pending; no push/merge/deploy or 03C-02B.

## Review focus and limits

Check narrow consent versus broad configured selection; missing policy with an
explicit DB; source removal/malformed/revocation immediately before publication;
hidden malformed payloads affecting summaries; historical flag/profile ambiguity.
No same-UID isolation, atomic external-editor/stdout transaction, unobserved
edit/revert detection, recall of delivered bytes, public readiness or legacy
schema lifecycle hardening is claimed.

## Native adjudication and compatibility disposition

Native baseline RED reproduces Computer Map and Inventory branch content after
consent revocation, History and V2 History retained summary counts, Status coverage
counts, and ignored narrower historical `--profile` requests. A blocked native
SQLite read demonstrates publication after an intervening policy change. The
historical inspection positive control and Evidence Preview controls distinguish
the accepted separate historical contract from ordinary consent enforcement.

Independent source review identified raw invalid-profile strings in config-error
denials at the six reviewed command loaders. Native RED confirms this; corrected
loaders return fixed text. Existing ordinary DB/reader errors on the four repaired
commands are also fixed messages. No raw stored values are added to denials.

Intentional denial changes: nonempty unconsented ordinary requests; ordinary
requests without an existing policy (even with an explicit DB); source changes
recognized before return; ambiguous historical all-scope flag plus `--profile`;
and fixed configuration/read error text. Correctly consented ordinary JSON shapes,
explicit historical defaults/labels, and administrative functionality remain.
Source revalidation for historical access deliberately checks admitted bytes,
without requiring collection consent or changing historical policy defaults.

The source review is scoped worker evidence, not Chief of Staff sign-off. Full
qualification, frozen commit/tree, repetitions and archive validation are recorded
in the separate review package; this matrix alone does not assert their success.
