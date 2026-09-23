---
status_schema: 1
project: LogicLab StateMemory
repository: KurtusCobain/logiclab-statememory
lifecycle: active-development
system_role: durable-observational-provenance-and-history
default_branch: development
default_branch_head_observed: 0a4b8ef8ad2d4ff425bdb2fda641ec35bcaac75c
live_implementation: rust-v2
live_periodic_command: statememoryd-scan
current_milestone: live-unified-reconciliation-promotion-gate-v1
milestone_state: independence-shadow-and-rollback-gate
active_issue: 13
active_pull_request: 14
active_branch: feature/live-reconcile-promotion-gate-v1
queued_issue: 8
frozen_context_ingest_donor: 0b22f6592587e9942ad5edb52c5a5bda71c5f6fe
frozen_obsidian_semantic_views_donor: 2ec13873309b54f32db7d0b34e6267d358351582
python_v1_archive_branch: archive/python-v1-pre-rust-promotion
observed_at: 2026-09-22
---

# LogicLab StateMemory Project Status

This is the compact current-state contract for humans and coding workers. It summarizes repository truth; fresh Git state and fresh verification evidence outrank this file if they disagree.

## Current status

| Field | Current value |
| --- | --- |
| Primary role | Local-first durable observational provenance/history plus rebuildable projections |
| Default branch | `development` |
| Accepted development head | `0a4b8ef8ad2d4ff425bdb2fda641ec35bcaac75c` |
| Live implementation | Promoted Rust V2 under `v2/` |
| Live resident path | `statememoryd observe` |
| Live periodic path | `statememoryd scan` |
| Unified composition path | `statememoryd reconcile` — verified but not yet promoted to the live timer |
| Current work | Issue #13 — live unified reconciliation promotion gate |
| Next feature after #13 | Issue #8 — semantic Obsidian / AI OS projections |
| Active implementation PR | Draft PR #14 — `feature/live-reconcile-promotion-gate-v1` → `development` |

## Authority boundary

StateMemory owns **bounded observation, provenance, coverage, history, and rebuildable projections**.

It does not own:

| System | Canonical responsibility |
| --- | --- |
| **BEAR / WorkbenchOS** | capabilities, permissions, approval, deterministic execution, containment, runtime authority |
| **BJARKI Context** | current Activity/machine/project/workspace context |
| **Allied Memory** | learned procedures, decisions, failures/fixes, reusable operational knowledge |
| **Generated Obsidian / Computer Map / model views** | presentation derived from StateMemory; never durable authority |

The governing rule remains: **one authority per responsibility**.

## Accepted post-promotion integration

The current `development` line includes:

1. PR #9 — bounded BEAR `application.launch` / `game.launch` provenance.
2. PR #10 — non-live unified V1/Core V2/Developer V2 reconciliation.
3. PR #11 — manager-native session/toolchain observation.
4. PR #12 — read-only BJARKI Context history adapter.

Latest accepted repository-wide verification for PR #12:

```text
SUMMARY PASS=57 FAIL=0 SKIP=0
Artifacts: v2/verification/20260922T233739Z
```

The final isolated real-workstation Context reconciliation was healthy with one baseline and zero invented transitions. The obsolete Stage-0 Python Context consumer was then stopped, disabled, removed from installed systemd state, and archived while its donor worktree remained preserved.

## Optional-upstream independence

StateMemory must remain useful without optional upstreams.

### BJARKI

BJARKI is **not a runtime or package dependency of StateMemory**.

- no BJARKI dependency exists in `v2/Cargo.toml`;
- StateMemory's live systemd units do not require or order themselves after BJARKI;
- the live `scan` path does not read BJARKI Context;
- `context-scan` / `reconcile` read only the public Context snapshot;
- a missing snapshot reports `unavailable` coverage;
- malformed/private/oversized input reports `degraded` coverage;
- unavailable/degraded Context does not prove prior Context state disappeared;
- StateMemory never connects to Context `control.sock`;
- Context `live.sock` is not required for durable correctness.

Correct dependency direction:

```text
BJARKI Context --optional bounded observations--> StateMemory history
StateMemory ----------------------------------X--> BJARKI authority/control
```

### BEAR

StateMemory remains useful when BEAR sends no provenance. BEAR provenance is an optional curated input stream, not a prerequisite for ordinary workstation observation.

### Tool managers

mise and other manager-native toolchain sources are optional evidence providers. Missing/degraded manager coverage must not erase unrelated StateMemory state.

## Current live-reconciliation gate

Issue #13 exists because `reconcile` should not become the periodic live path merely because its feature tests pass.

Before changing the installed timer, the repository must prove:

1. whole-orchestrator success when BJARKI is absent;
2. whole-orchestrator success with degraded/private-invalid Context while retaining prior Context evidence;
3. no new BJARKI systemd/runtime dependency;
4. optional manager failure isolation;
5. real-workstation `scan` versus isolated `reconcile` comparison;
6. acceptable periodic runtime;
7. an explicit rollback path to `statememoryd scan`;
8. a reversible, separately recorded live cutover.

Until those gates pass, the installed timer remains on `scan`.

## Preserved donor / archive branches

Do not merge these wholesale and do not delete them before their remaining donor value is exhausted:

- `integration/stage0-statememory-v1`
- `feature/context-provenance-ingest-v0.1`
- `feature/obsidian-semantic-views-v1`
- `archive/python-v1-pre-rust-promotion`

The semantic-view donor remains relevant to Issue #8.

Recently merged implementation branches such as the BEAR repair, unified reconciliation, session/toolchain, and BJARKI Context branches contain no required runtime dependency. They may be removed as branch housekeeping after current donor/reference needs are checked.

## Next development sequence

```text
Issue #13
  documentation truth
  optional-source regression gates
  real-workstation shadow/runtime evidence
  rollback proof
  explicit scan -> reconcile cutover decision
        |
        v
Issue #8
  semantic Obsidian / Bases
  normalized human/model projections
        |
        v
small upstream-first adapters only when justified
```

Do not add new collectors merely to broaden inventory while Issue #13 is unresolved.

## Verification

For substantial Rust changes:

```bash
bash v2/tools/verify_local.sh
```

For service-affecting changes, repository verification is necessary but not sufficient. Record real rollout and rollback evidence.

## Source precedence

When determining current StateMemory truth:

1. fresh Git/repository state and direct workstation evidence;
2. Allied Memory governance/security/engineering rules;
3. accepted local verification artifacts and real-machine acceptance;
4. `docs/v2/REPOSITORY_STATUS.md` and this file;
5. historical PRs, Stage-0 branches, and donor documents.

Historical Stage-0 status must not override the promoted Rust line.
