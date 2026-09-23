# StateMemory repository status

Status date: 2026-09-23

## Canonical line

- Canonical branch: `main`
- Historical Rust/live-reconcile baseline before later semantic/Local-AI work: `72a8dd1b8eeb6fc92059c3f82d2da24b2b60c5ec`
- Verified Local-AI implementation source: `6c8c4afd17660feb58fdefb937f9e7bcae3155fb`
- Accepted current `main` lifecycle baseline: `143830634969c266beaf4c8db23952f12be47d6f`
- Active implementation: Rust V2 under `v2/`
- Live binary: `~/.local/libexec/logiclab-statememory/statememoryd`
- Live resident command: `statememoryd observe`
- Live periodic command: `statememoryd reconcile`
- Stable periodic unit name: `logiclab-statememory-scan.service`
- Python V1: archive/regression/reference only
- Current milestone: stable/maintenance posture; Local-AI/Ollama Evidence v1 accepted + merged; no active feature milestone

GitHub now reports `main` as the default branch. `development` is no longer a canonical development line and may be removed after the normal branch-safety checks in `docs/BRANCH_POLICY.md`.

## Accepted production evidence

Rust migration and reconciliation promotion are complete.

Key accepted evidence:

- Python/Rust parity and repeated real-machine shadow comparison passed before Rust promotion;
- live Rust observer and scheduled observation were accepted;
- optional-source independence was verified;
- isolated `scan` versus `reconcile` comparison produced equal V1 snapshots and equal generated trees;
- pre-cutover verifier: `PASS=60 FAIL=0 SKIP=0`;
- PR #16 merged reversible live-reconcile cutover tooling;
- deployed binary SHA-256: `a8867ea5dd719dd252ef294706737dcbb6faa7601ea4ee6a51df78ce92250c2e`;
- activation-triggered reconciliation succeeded;
- later timer-triggered reconciliation independently returned `Result=success` / `ExecMainStatus=0`;
- timer remained `active/waiting`;
- both V1 and V2 snapshots refreshed;
- compatibility/Core/Developer/Toolchain/Context/snapshot adapters were healthy.

The accepted timer-fired run started at 21:25:44 EDT and exited at 21:26:28 EDT, comfortably inside the 15-minute cadence.

Rollback evidence is preserved at:

```text
v2/verification/reconcile-cutover-20260923T011701Z
```

Normal scheduling rollback restores the exact pre-cutover binary and units without automatically restoring the database.

## Python V1 archive

The exact complete pre-Rust repository is preserved at:

```text
archive/python-v1-final
commit 946073e11bf55e92364f4a4ec54ab42a81d10388
```

The original archive pointer `archive/python-v1-pre-rust-promotion` remains as a second stable reference to the same checkpoint.

The Python package and tests still present on the Rust line are retained only because they remain useful as a compatibility/regression oracle. They are not the production implementation.

See `docs/PYTHON_V1_ARCHIVE.md`.

## Optional dependency result

StateMemory does not require BJARKI, BEAR, or a specific tool manager to start and perform unrelated observation.

Whole-reconciliation tests verify:

- missing Context reports `unavailable` and preserves prior Context state;
- privacy-invalid Context reports `degraded` and preserves prior Context state;
- rejected private values do not leak into `current-v2.json`;
- generated StateMemory systemd units contain no BJARKI dependency;
- optional-source failure does not prevent unrelated adapter/snapshot success.

StateMemory remains observation/provenance/history authority only. BEAR remains capability/approval/execution authority.

## Branch classification

### Canonical

- `main` — new work and accepted current repository truth.

### Permanent Python archives

- `archive/python-v1-final`
- `archive/python-v1-pre-rust-promotion`

### Frozen donor/history branches with unique commits

- `integration/stage0-statememory-v1`
- `feature/context-provenance-ingest-v0.1`
- `feature/obsidian-semantic-views-v1`

These must not be deleted or merged wholesale until their remaining donor value is explicitly exhausted.

### Merged cleanup candidates

Branches proven to have no unique commits relative to the accepted Rust line are listed in `docs/BRANCH_POLICY.md`. They may be deleted after GitHub's default branch is changed to `main`.

The former `development` branch should not remain a second long-lived source of truth after the default-branch transition.

## Current work

The migration/core-integration phase is complete.

Issue #8 closed after PR #22 merged at `ef820b391f52d17ad0d9668a5058effe7de302f5`. Final exact-head workstation evidence was `PASS=61 FAIL=0 SKIP=0` with artifact `v2/verification/20260923T041814Z`.

Accepted presentation/read-model behavior now includes:

- deterministic StateMemory-owned semantic frontmatter;
- generated `StateMemory.base` and bounded `AI OS Evidence.md`;
- Context/Toolchain/BEAR relationships derived only from durable StateMemory evidence;
- the existing read-only Computer Map as the model-facing AI domain;
- authority-gated stale runtime semantic cleanup;
- byte-identical delete/regenerate reconstruction of StateMemory-owned semantic views.

Issue #24 / Local-AI Ollama Evidence v1 is accepted and merged through PR #25. The verified implementation source remains `6c8c4afd17660feb58fdefb937f9e7bcae3155fb`; the accepted merge/current baseline is `143830634969c266beaf4c8db23952f12be47d6f`. Canonical verifier evidence is `v2/verification/20260923T054953Z` with `PASS=61 FAIL=0 SKIP=0`, supplemented by the permanent real-workstation acceptance record in `docs/v2/LOCAL_AI_OLLAMA_EVIDENCE_V1_ACCEPTANCE.md`. StateMemory is now in stable/maintenance posture with no active Phase F adapter. Bugs, security fixes, verification, compatibility repairs, and maintenance of existing accepted contracts remain valid work. A new evidence domain requires a concrete historical or diagnostic gap that existing evidence cannot answer; the mere existence of another observable subsystem is not sufficient justification.

## Verification

```bash
cargo build --manifest-path v2/Cargo.toml --locked
bash v2/tools/verify_local.sh
```

Service-affecting changes additionally require explicit live rollout and rollback evidence.
