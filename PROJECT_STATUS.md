---
status_schema: 1
project: LogicLab StateMemory
repository: KurtusCobain/logiclab-statememory
lifecycle: active-development
system_role: durable-observational-provenance-and-history
canonical_branch: main
github_default_branch_observed: development
github_default_branch_migration: pending-owner-setting-switch
accepted_rust_head: 38a842dcc62b4cb5d849303829db8694db7fd42b
live_implementation: rust-v2
live_periodic_command: statememoryd-reconcile
current_milestone: semantic-obsidian-ai-os-projections-v1
active_issue: 8
python_v1_archive_branch: archive/python-v1-final
python_v1_archive_commit: 946073e11bf55e92364f4a4ec54ab42a81d10388
frozen_context_ingest_donor: 0b22f6592587e9942ad5edb52c5a5bda71c5f6fe
frozen_obsidian_semantic_views_donor: 2ec13873309b54f32db7d0b34e6267d358351582
observed_at: 2026-09-22
---

# LogicLab StateMemory Project Status

This is the compact current-state contract. Fresh Git state and direct workstation evidence outrank this summary if they disagree.

## Current truth

| Field | Current value |
| --- | --- |
| Canonical branch | `main` |
| GitHub default branch | still observed as `development` until the repository setting is switched |
| Production implementation | Rust V2 under `v2/` |
| Live resident command | `statememoryd observe` |
| Live periodic command | `statememoryd reconcile` |
| Stable service names | `logiclab-statememory-observer.service`, `logiclab-statememory-scan.service`, `logiclab-statememory-scan.timer` |
| Python V1 | archived/reference/regression only |
| Current work | Issue #8 Slice 4 — authoritative generated-view cleanup and regeneration proof |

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

Issue #8 is active.

Slice 1 was accepted in PR #19 (merge `6bdc3414e6d0354892b1735cc364fab12a6a6086`) after full local verification:

```text
PASS=61 FAIL=0 SKIP=0
Artifacts: v2/verification/20260923T021048Z
```

Accepted Slice 1 behavior:

- deterministic StateMemory-owned semantic frontmatter on existing generated project/runtime/system/daily notes;
- foreign frontmatter is not claimed;
- human files and `.obsidian/` remain untouched;
- `Generated/Views/StateMemory.base` is generated;
- Python V1 compatibility still compares legacy Markdown bodies exactly after removing only exact StateMemory-owned semantic headers.

Slice 2 was accepted in PR #20 (merge `448b94b7a00d9ff1d73d39c27517357bc5232c1d`). It adds bounded Context/Toolchain/BEAR semantic relationships derived only from persisted StateMemory evidence.

Slice 3 was accepted in PR #21 (merge `38a842dcc62b4cb5d849303829db8694db7fd42b`). The existing read-only `computer-map` command now provides the bounded model-facing AI domain without another inventory or command.

Slice 4 is the final Issue #8 acceptance phase: conservative stale generated-view cleanup under explicit source authority plus delete/regenerate proof for StateMemory-owned semantic projections.

Issue #8 direction:

```text
normalized StateMemory truth
        |
        v
semantic Obsidian / Bases
human-readable projections
model-facing projections
```

Those views must remain rebuildable from durable StateMemory evidence and must not become a second source of truth.

The semantic-view donor branch may be inspected selectively, but it must not be merged wholesale.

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
