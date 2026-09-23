---
status_schema: 1
project: LogicLab StateMemory
repository: KurtusCobain/logiclab-statememory
lifecycle: active-development
system_role: durable-observational-provenance-and-history
default_branch: development
default_branch_head_observed: a7d0f672e87fd7cf7b8d55eb99ab4420454d0175
live_implementation: rust-v2
live_periodic_command: statememoryd-scan
current_milestone: live-unified-reconciliation-promotion-gate-v1
milestone_state: cutover-staging-and-live-acceptance
active_issue: 13
active_pull_request: 16
active_branch: feature/live-reconcile-cutover-v1
queued_issue: 8
frozen_context_ingest_donor: 0b22f6592587e9942ad5edb52c5a5bda71c5f6fe
frozen_obsidian_semantic_views_donor: 2ec13873309b54f32db7d0b34e6267d358351582
python_v1_archive_branch: archive/python-v1-pre-rust-promotion
observed_at: 2026-09-22
---

# LogicLab StateMemory Project Status

This is the compact current-state contract for humans and coding workers. Fresh Git state and fresh real-workstation evidence outrank this summary if they disagree.

## Current status

| Field | Current value |
| --- | --- |
| Primary role | Local-first durable observational provenance/history plus rebuildable projections |
| Default branch | `development` |
| Accepted development head | `a7d0f672e87fd7cf7b8d55eb99ab4420454d0175` |
| Live implementation | Promoted Rust V2 |
| Live resident path | `statememoryd observe` |
| Live periodic path | **still** `statememoryd scan` until PR #16 activation |
| Verified composition path | `statememoryd reconcile` |
| Current work | Issue #13 / draft PR #16 — reversible live reconcile cutover |
| Next feature after #13 | Issue #8 — semantic Obsidian / AI OS projections |

## Authority boundary

StateMemory owns bounded observation, provenance, coverage, history, and rebuildable projections.

It does not own:

| System | Canonical responsibility |
| --- | --- |
| **BEAR / WorkbenchOS** | capabilities, permissions, approval, deterministic execution, containment, runtime authority |
| **BJARKI Context** | current Activity/machine/project/workspace context |
| **Allied Memory** | learned procedures, decisions, failures/fixes, reusable operational knowledge |
| **Generated Obsidian / Computer Map / model views** | presentation derived from StateMemory; never durable authority |

The governing rule remains **one authority per responsibility**.

## Accepted integration line

The current `development` line includes:

1. PR #9 — bounded BEAR application/game-launch provenance.
2. PR #10 — unified non-live reconciliation.
3. PR #11 — manager-native session/toolchain observation.
4. PR #12 — read-only BJARKI Context history adapter.
5. PR #14 — optional-source independence hardening and post-Stage-0 documentation repair.
6. PR #15 — non-mutating real-workstation reconcile promotion evidence tooling.

## Accepted Issue #13 evidence

Repository-level optional-source verification:

```text
SUMMARY PASS=58 FAIL=0 SKIP=0
Artifacts: v2/verification/20260923T003926Z
```

Real-workstation promotion comparison:

```text
Evidence: v2/verification/reconcile-promotion-20260923T005020Z/report.json
safe_to_consider_cutover = true
scan_seconds = 45.076905
reconcile_seconds = 46.520912
reconcile_to_scan_ratio = 1.032
v1_snapshot_equal = true
generated_tree_equal = true
context_coverage = healthy
```

All six reconciliation adapters were healthy. The scan and reconcile paths produced the same V1 snapshot and the same 131-file generated tree. Reconcile added about 1.44 seconds / 3.2% over scan, well below the 15-minute cadence.

The evidence commands targeted only isolated database copies. The live database mtime advanced during the run while the existing timer remained active; that is recorded as concurrent live-service activity, not evidence-tool mutation.

## Optional-upstream independence

BJARKI is an optional bounded evidence producer, not a StateMemory runtime/package/systemd dependency.

- missing Context => `unavailable` coverage, prior projection retained;
- malformed/private Context => `degraded` coverage, prior projection retained;
- no Context control-socket use;
- no Context live-socket dependency for durable correctness;
- generated StateMemory units contain no BJARKI dependency.

BEAR provenance and manager-native toolchain sources are likewise optional evidence inputs to their domains rather than prerequisites for ordinary machine observation.

## Current cutover boundary

Draft PR #16 intentionally changes the **generated periodic unit template** from:

```text
logiclab-statememory-scan.service
ExecStart=.../statememoryd scan
```

to:

```text
logiclab-statememory-scan.service
ExecStart=.../statememoryd reconcile
```

The unit name stays stable to avoid needless service/timer churn.

PR #16 also adds a preparation-only cutover bundle that:

- validates the accepted promotion report;
- stages an exact candidate release binary;
- captures the current deployed binary and all three user units;
- backs up the live SQLite database and snapshots;
- stages proposed reconcile units;
- generates separate human-executed activation and rollback scripts;
- does not mutate systemd or live StateMemory during preparation.

The live workstation remains on `scan` until the generated activation plan is explicitly executed.

## Remaining Issue #13 gates

1. full local verifier on PR #16;
2. build the exact PR #16 release binary;
3. prepare and inspect the cutover bundle;
4. execute the explicit reversible activation;
5. verify first live reconciliation, observer/timer health, and V1/V2 snapshots;
6. preserve/verify rollback evidence;
7. close Issue #13 only after post-cutover acceptance.

## Preserved donor / archive branches

Do not delete before remaining donor value is exhausted:

- `integration/stage0-statememory-v1`
- `feature/context-provenance-ingest-v0.1`
- `feature/obsidian-semantic-views-v1`
- `archive/python-v1-pre-rust-promotion`

Issue #8 may selectively reuse the semantic-view donor. Do not merge donor branches wholesale.

## Next development sequence

```text
Issue #13
  PR #16 verifier
  cutover bundle
  explicit live activation
  post-cutover acceptance
        |
        v
Issue #8
  semantic Obsidian / Bases
  normalized human/model projections
        |
        v
small upstream-first adapters only when justified
```

## Verification

For substantial Rust changes:

```bash
bash v2/tools/verify_local.sh
```

For service-affecting changes, repository verification is necessary but not sufficient. Preserve explicit rollout and rollback evidence.

## Source precedence

1. fresh Git/repository state and direct workstation evidence;
2. Allied Memory governance/security/engineering rules;
3. accepted local verification artifacts and real-machine acceptance;
4. `docs/v2/REPOSITORY_STATUS.md` and this file;
5. historical PRs, Stage-0 branches, and donor documents.
