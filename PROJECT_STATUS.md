---
status_schema: 1
project: LogicLab StateMemory
repository: KurtusCobain/logiclab-statememory
lifecycle: active-development
system_role: durable-observational-provenance-and-history
default_branch: development
default_branch_head_observed: a661a4d746d7fa40bdf1810d677a2deb8dcb96ca
live_implementation: rust-v2
live_periodic_command: statememoryd-reconcile
current_milestone: semantic-obsidian-ai-os-projections-v1
milestone_state: queued-after-live-reconcile-acceptance
active_issue: 8
active_pull_request: none
active_branch: none
queued_issue: none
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
| Accepted development head | `a661a4d746d7fa40bdf1810d677a2deb8dcb96ca` |
| Live implementation | Promoted Rust V2 |
| Live resident path | `statememoryd observe` |
| Live periodic path | `statememoryd reconcile` — accepted live path |
| Verified composition path | `statememoryd reconcile` |
| Current work | Issue #8 — semantic Obsidian / AI OS projections |
| Next feature | Issue #8 — semantic Obsidian / AI OS projections |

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
7. PR #16 — reversible periodic `scan` → `reconcile` cutover tooling and promoted unit template.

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

## Accepted live reconciliation promotion

Issue #13 is complete.

The guarded cutover deployed release binary:

```text
a8867ea5dd719dd252ef294706737dcbb6faa7601ea4ee6a51df78ce92250c2e
```

The stable periodic unit name remains `logiclab-statememory-scan.service`, but its accepted live command is now:

```text
ExecStart="/home/dad/.local/libexec/logiclab-statememory/statememoryd" reconcile
```

The first activation-triggered live reconciliation completed successfully with `Result=success` and `ExecMainStatus=0`, while the resident observer and timer remained active.

The first **timer-triggered** reconciliation then started at 2026-09-22 21:25:44 EDT and exited successfully at 21:26:28 EDT:

- timer state: `active/waiting`;
- service result: `success`;
- exit status: `0`;
- wall time: about 44.1 seconds;
- `current-v1.json` refreshed at 21:26:28 EDT;
- `current-v2.json` refreshed at 21:26:28 EDT;
- overall reconciliation status: `healthy`;
- compatibility-v1, Core V2, Developer V2, Toolchain V2, Context V2, and snapshot-v2 all healthy;
- Context coverage healthy with no invented transition;
- unchanged evidence produced zero unnecessary Core/toolchain/developer transitions on the timer-fired pass.

Rollback evidence remains preserved under:

```text
v2/verification/reconcile-cutover-20260923T011701Z
```

It contains the exact pre-cutover deployed binary, all three prior user units, a consistent SQLite backup, and hash-guarded activation/rollback plans. The rollback database is intentionally not auto-restored during a normal scheduling rollback so newer observation history is not discarded.

Rollback was not deliberately exercised on the healthy live service. It is accepted as independently verified from the hash-pinned staged evidence plus the repository's isolated cutover-bundle verifier.

## Next development sequence

```text
Issue #8
  semantic Obsidian / Bases
  normalized human/model projections
        |
        v
small upstream-first adapters only when justified
```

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
