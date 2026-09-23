---
status_schema: 1
project: LogicLab StateMemory
repository: KurtusCobain/logiclab-statememory
lifecycle: stable-maintenance
system_role: durable-observational-provenance-and-history
canonical_branch: main
github_default_branch_observed: main
github_default_branch_migration: complete
accepted_rust_head: 6c8c4afd17660feb58fdefb937f9e7bcae3155fb
accepted_merge_baseline: 143830634969c266beaf4c8db23952f12be47d6f
live_implementation: rust-v2
live_periodic_command: statememoryd-reconcile
current_milestone: stable-maintenance
active_issue: null
python_v1_archive_branch: archive/python-v1-final
python_v1_archive_commit: 946073e11bf55e92364f4a4ec54ab42a81d10388
frozen_context_ingest_donor: 0b22f6592587e9942ad5edb52c5a5bda71c5f6fe
frozen_obsidian_semantic_views_donor: 2ec13873309b54f32db7d0b34e6267d358351582
observed_at: 2026-09-23
---

# LogicLab StateMemory Project Status

This is the compact current-state contract. Fresh Git state and direct workstation evidence outrank this summary if they disagree.

## Current truth

| Field | Current value |
| --- | --- |
| Canonical branch | `main` |
| GitHub default branch | `main` |
| Production implementation | Rust V2 under `v2/` |
| Live resident command | `statememoryd observe` |
| Live periodic command | `statememoryd reconcile` |
| Stable service names | `logiclab-statememory-observer.service`, `logiclab-statememory-scan.service`, `logiclab-statememory-scan.timer` |
| Python V1 | archived/reference/regression only |
| Current work | Stable/maintenance posture; no active feature milestone or Phase-F adapter |

## Production acceptance

Rust is the accepted production implementation.

The unified periodic reconciliation promotion is complete:

- repository verifier: `PASS=60 FAIL=0 SKIP=0`;
- PR #16 cutover implementation merged at `a661a4d746d7fa40bdf1810d677a2deb8dcb96ca`;
- acceptance documentation merged at `72a8dd1b8eeb6fc92059c3f82d2da24b2b60c5ec`;
- deployed release binary SHA-256: `a8867ea5dd719dd252ef294706737dcbb6faa7601ea4ee6a51df78ce92250c2e`;
- activation-triggered reconciliation succeeded;
- later systemd timer-triggered reconciliation succeeded independently;
- `current-v1.json` and `current-v2.json` both refresh normally;
- compatibility-v1, Core V2, Developer V2, Toolchain V2, Context V2, and snapshot-v2 were healthy at live acceptance.

The historical service filename `logiclab-statememory-scan.service` remains for compatibility, but its accepted `ExecStart` is `statememoryd reconcile`.

## Authority boundary

StateMemory owns **bounded observation, provenance, coverage, history, and rebuildable projections**.

It does not own action authority.

| System | Canonical responsibility |
| --- | --- |
| **BEAR / WorkbenchOS** | capability, permission, approval, containment, deterministic execution |
| **BJARKI Context** | current Activity/machine/project/workspace context |
| **StateMemory** | durable observed provenance/history and normalized evidence |
| **Allied Memory** | learned procedures, decisions, failures/fixes, cross-project knowledge |
| **Generated views** | rebuildable presentation only |

The governing rule remains **one authority per responsibility**.

## Optional-upstream independence

StateMemory must remain useful when optional evidence sources are absent.

- missing BJARKI Context => honest `unavailable` coverage, prior Context state retained;
- invalid/private Context => honest `degraded` coverage, prior Context state retained;
- no BJARKI service/runtime dependency in StateMemory systemd units;
- BEAR provenance is optional input;
- tool managers are optional evidence providers;
- failure in one optional source must not collapse unrelated observation.

## Python V1 preservation

The exact complete pre-Rust repository is permanently preserved at:

```text
archive/python-v1-final
946073e11bf55e92364f4a4ec54ab42a81d10388
```

The original pointer `archive/python-v1-pre-rust-promotion` is also retained.

The Python files still visible on the Rust line are compatibility/regression reference material, not live authority.

Recovery and worktree instructions are in `docs/PYTHON_V1_ARCHIVE.md`.

## Branch policy

Permanent archives:

- `archive/python-v1-final`
- `archive/python-v1-pre-rust-promotion`

Frozen donors with unique history:

- `integration/stage0-statememory-v1`
- `feature/context-provenance-ingest-v0.1`
- `feature/obsidian-semantic-views-v1`

Merged migration/feature branches should be deleted after GitHub's default branch is switched to `main`. See `docs/BRANCH_POLICY.md`.

## Current milestone

Issue #8 is complete.

The semantic/AI OS presentation milestone was accepted through PRs #19–#22:

- PR #19 / merge `6bdc3414e6d0354892b1735cc364fab12a6a6086` — owned semantic frontmatter and `StateMemory.base`;
- PR #20 / merge `448b94b7a00d9ff1d73d39c27517357bc5232c1d` — bounded Context/Toolchain/BEAR semantic relationships and `AI OS Evidence.md`;
- PR #21 / merge `38a842dcc62b4cb5d849303829db8694db7fd42b` — existing `computer-map` AI domain as the model-facing projection;
- PR #22 / merge `ef820b391f52d17ad0d9668a5058effe7de302f5` — authority-gated stale runtime-view cleanup plus delete/regenerate reconstruction guarantees.

Final exact-head workstation acceptance for Slice 4:

```text
6337497b64484b4d9a962054c2c31bf898df3ab1
PASS=61 FAIL=0 SKIP=0
Artifacts: v2/verification/20260923T041814Z
```

The StateMemory core architecture is now considered stable:

- one Rust service and one durable database;
- `observe` for resident observation and `reconcile` for periodic composition;
- V1 compatibility plus normalized V2 evidence;
- optional-source coverage semantics that preserve prior evidence when sources are unavailable/degraded;
- rebuildable human-facing semantic views;
- Computer Map as the bounded model-facing projection;
- BEAR/BJARKI/Allied Memory authority boundaries unchanged.

The next phase is not another migration. Add upstream evidence domains one at a time only when a concrete historical or diagnostic question cannot be answered with existing evidence.

Issue #24 / Local AI / Ollama Evidence v1 is complete. The verified implementation source remains `6c8c4afd17660feb58fdefb937f9e7bcae3155fb`; PR #25 merged the documentation-complete candidate through merge commit `143830634969c266beaf4c8db23952f12be47d6f`. Canonical verifier evidence is `v2/verification/20260923T054953Z` (`PASS=61 FAIL=0 SKIP=0`) plus the recorded real-workstation Ollama acceptance in `docs/v2/LOCAL_AI_OLLAMA_EVIDENCE_V1_ACCEPTANCE.md`. StateMemory is now in stable/maintenance posture: bug fixes, security fixes, verification, compatibility repairs, and maintenance of accepted contracts remain valid work. There is no active Phase F adapter. A new evidence domain requires a concrete historical or diagnostic question that existing StateMemory cannot answer; observability alone is not sufficient justification.

## Verification

For substantial Rust changes:

```bash
cargo build --manifest-path v2/Cargo.toml --locked
bash v2/tools/verify_local.sh
```

For service-affecting changes, repository verification is necessary but not sufficient. Preserve explicit real-machine rollout and rollback evidence.

## Source precedence

1. fresh Git/repository state and direct workstation evidence;
2. Allied Memory governance/security/engineering policy;
3. accepted verification and live rollout evidence;
4. `docs/v2/REPOSITORY_STATUS.md` and this file;
5. historical branches, handoffs, and donor documentation.
