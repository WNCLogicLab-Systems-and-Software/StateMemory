# 03C-02B diagnostic, freshness and checkpoint contract

Owner forwarding accepts 03C-02A with its documented limitations at commit
`b2c3d8f000ab0a317b0c796fbf523fb0f6eb595a`, tree
`ad1e2a3fd9c06c76697c40ad23bb124787094f4e` and authorizes 03C-02B only.
Historical qualification records and process incidents remain unchanged.

## Design and implementation plan

Use existing SQLite records, attribution, exact `sm_time`, scoped references and
03C-02A admission/final checks. No new store, collector, dependency or protocol.
Implement with native RED before each correction, focused GREEN, independent
scoped review, full precommit and exact-commit qualification and review archive.
All artifacts use persistent ignored `v2/verification/03c02b`. Source inventories
are explicit; demonstration and production resources are excluded from reads,
hashes, traversal and test inputs. Do not start a conflicting job until the prior
process has terminated.

1. `correlation.rs`: test all relevant/window/recovery selectors. Include canonical
   Developer toolchain events whose before/after project association matches the
   requested project, plus separately labeled machine-wide runtime context.
   Apply profile, canonical attribution and project predicates before SQL LIMIT.
   Unrelated project events cannot consume slots. Preserve exact ordering and
   scope-local ordinal references.
2. Preserve only a bounded allowlisted `changed_fields` projection from V2 details:
   maximum 64 structural field names, at most 64 characters per name; no arbitrary
   details, before/after bodies or private values. Parse only admitted records;
   oversized/malformed details yield no projected detail rather than raw output.
   V1 environment events belong to build/dependency inputs. Existing group IDs
   remain; Core system context gains additive disjoint subdivisions for hardware/
   driver and OS/package evidence. Subdivision references are partitions, not
   additional events. All counts reconcile to selected candidates.
3. Add a focused diagnostic current-evidence module using read-only scoped SQL.
   Preserve existing `diagnostic` meaning and null behavior. Add root
   `checkpoint_status: known_good|absent`, `comparison_performed` and
   `current_evidence`. An explicitly unavailable/inaccessible checkpoint retains
   command failure rather than masquerading as absence. No-checkpoint output
   contains no invented interval, diff, events or known-good claim. Current
   project/repository, descriptors and project runtime relationships are bounded
   allowlisted projections, with original stored clocks and explicit incomplete
   status when applicable. Existing Git relationship records remain separately
   scoped. A state with no verification clock has unknown freshness, not a new
   inferred verification time.
4. Enrich diagnostic coverage limitations from admitted canonical coverage rows.
   Preserve existing status/reason fields; add actual V2 attempt/success/observation
   clocks and V1 success clock with unavailable clocks null. Emit fixed missing-
   coverage indicators for applicable known collectors, and disabled-Core policy
   limitation without reading Core evidence. Retained/failed runtime indicators
   are projected from existing states, never invented per-field clocks.
5. `doctor.rs`/CLI: propagate optional dependency warnings into existing degraded
   status; preserve healthy/degraded/failing enums and existing exit behavior.
   `doctor --config PATH [--profile LIST]` adds admitted observation coverage,
   distinct from administrative checks. `status --coverage` adds the same scoped
   coverage view; default authorized healthy counts retain their shape. Failed
   coverage reads produce unavailable/null, not fabricated zero; unconsented
   administrative Status retains 03C-02A withheld behavior. Reuse accepted ordinary
   admission/finalizers; do not change shared policy semantics.
6. `historical_access.rs`: replace raw V2 timestamp ordering with exact `sm_time`
   before result selection. Preserve original strings, canonical IDs, tie-break
   by event ID, explicit historical policy and legacy schema limitations.
7. `checkpoints.rs`/CLI: add `project-checkpoint --project NAME --list [--limit N]`.
   Default 20, maximum 100, reject zero/excess. Existing Developer admission and
   consent, read-only resolved Developer project/provenance filter before LIMIT,
   order `sm_time(observed_at) DESC, id DESC`, fetch one extra for scoped truncation.
   JSON: `{project, checkpoints: [existing checkpoint JSON], limit, truncated}`.
   Reject list/latest/diff/record conflicts and `--limit` outside list mode.
   Preserve record/latest/idempotency and all checkpoint bytes/hashes.

## Regression and compatibility gates

Native controls cover project requirements, unrelated/global runtimes and dense
limits; three diagnostic intervals; allowlisted versus private details; event
group reconciliation; absent and existing checkpoints; current/retained/failed
evidence and clocks; missing coverage and disabled Core; malformed hidden rows;
Doctor warning/degraded/unavailable/admin separation; exact historical offsets,
fractions and ties; bounded project-only checkpoint listing/nonmutation; final
policy revocation; all 130 inherited named tests and frozen Python.

Additions do not establish causation (`not-inferred` everywhere), OS isolation,
project activation, universal runtime applicability, verified absence of missing
facts, or public readiness. Legacy V2 schemas 1–3, human formatting, general event
timelines, AI export, generated views and 03C-03 remain outside this assignment.
Retain 23 cumulative source heuristics, inherited 105 exact / 192 heuristic / 13
unscanned historical findings and prior process disclosures without raw values or
allowlist expansion. Use 40 authorization repetitions unless shared enforcement
changes, in which case use 120. Chief and owner acceptance remain separate.

## Projection bounds and review dispositions

Current evidence admits at most 256 records and 1 MiB of raw selected JSON, depth
8, arrays of 128 values and text of 4096 bytes without control characters. Exceeding
these bounds rejects publication; unknown keys are omitted. V2 details are projected
only when valid JSON of at most 65536 bytes, with correctly typed arrays/text.
Stored Git `last_known_good_preserved` is retained and determines retained freshness;
`healthy` and `not_a_repo` probe status alone do not imply failed observation. No
verification clock still means unknown freshness, even for a healthy stored probe.
Missing coverage checks include all 16 existing Core collectors and the applicable
existing Developer collectors. A narrowed Status coverage request narrows all
coverage counts before reads as well as its additive limitations view.

Independent source review identified four substantiated defects in the initial
candidate: narrowed Status counts, Git freshness/retention, incomplete expected Core
coverage and V1 canonical attribution filtering. Four additional native controls
failed before correction and pass afterward. Shared admission and finalization
helpers remain unchanged. Native regression assertions inherited from 03C-02A
remain intact; three healthy Doctor fixtures now provide deterministic synthetic
git/sqlite3 prerequisites while preserving their original healthy assertions.

Qualification artifacts retain the first 61 PASS / 2 FAIL / 0 SKIP verifier attempt
and all superseded focused receipts. Reading the inherited scanner revealed that
its include filtering occurs after directory traversal. Its first invocation
therefore implies excluded-directory enumeration; source semantics show no excluded
file-content read or hash. No demonstration contents or hashes were emitted. Later
scanner invocations stage only explicit authorized inputs before traversal through
a qualification-only wrapper, with byte identities and original scanner unchanged.
The scanner default setup also acquires live identity values; earlier invocations
imply these reads. The qualification adapter now substitutes only task-disclosed
values and synthetic test inputs. Unknown host/machine exact values are explicitly
unscanned; heuristic checks remain unchanged. These process deviations are disclosed separately from historical 03C-02A incidents.

The final archive records successful precommit/exact-commit results and independent
review dispositions. They establish controlled local qualification only; Chief of
Staff review and final owner acceptance of 03C-02B remain pending. 03C-03 is gated.
