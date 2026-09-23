# StateMemory repository status

Status date: 2026-09-22

## Primary line

- Default branch: `development`
- Accepted development head before current follow-up: `0a4b8ef8ad2d4ff425bdb2fda641ec35bcaac75c`
- Active implementation: promoted Rust V2 under `v2/`
- Live binary: `~/.local/libexec/logiclab-statememory/statememoryd`
- Python V1 under `src/statememory/`: preserved regression/reference and rollback-era implementation
- Authority boundary: StateMemory remains observation/provenance/history only; BEAR remains permissions, approvals, deterministic action, containment, and execution authority.

## Accepted migration evidence

- Rust promotion verifier: `PASS=56 FAIL=0 SKIP=0`
- Real-workstation shadow campaign: 13/13 equal, 0 mismatches, 0 errors, 7,552-second span
- Guarded promotion bundle: `promotion-bundle-003`
- Post-promotion observer: active/running
- Post-promotion scheduled scans: successful
- Stable deployed Rust binary matched the accepted shadow-tested SHA-256

## Accepted AI OS integration evidence

- PR #9 merged at `43883aa`: bounded BEAR `application.launch` / `game.launch` provenance.
- PR #10 merged at `29cf2aa`: non-live unified `reconcile` path composes V1 compatibility + Core V2 + Developer V2.
- PR #11 merged at `78cf5f6`: manager-native session/toolchain observation with bounded mise evidence and reused V1 nvm/uv/rustup/project/PATH evidence.
- PR #12 merged at `0a4b8ef`: read-only BJARKI Context history adapter using the public `current-v1.json` snapshot as durable correctness source.

Latest accepted PR #12 repository gate:

```text
SUMMARY PASS=57 FAIL=0 SKIP=0
Artifacts: v2/verification/20260922T233739Z
```

Final isolated real-workstation Context acceptance:

```text
overall_status = healthy
context_status = healthy
coverage_status = healthy
baselines = 1
transitions = 0
v2_revision = 96
```

The obsolete Stage-0 Python `statememory.context_ingest` user service was subsequently stopped, disabled, removed from installed systemd state, and archived. Its Stage-0 donor worktree remains preserved at `ee71812`.

## Optional dependency result

StateMemory does **not** require BJARKI to run.

- BJARKI is absent from Rust package dependencies.
- live StateMemory systemd units do not require BJARKI.
- the live `scan` path is independent of BJARKI Context.
- missing Context is represented as `unavailable` coverage.
- invalid/private Context is represented as `degraded` coverage.
- unavailable/degraded Context preserves prior Context evidence rather than fabricating removal.
- StateMemory never uses Context `control.sock`.
- `live.sock` is not a durable-correctness dependency.

BEAR and manager-native toolchain sources likewise remain optional inputs to their evidence domains rather than prerequisites for ordinary workstation observation.

## Branch classification

### Primary / archival lines

- `development` — source of truth for new work.
- `archive/python-v1-pre-rust-promotion` — exact pre-Rust-promotion recovery/reference line.

### Frozen donor lines

Do not merge these wholesale merely for cleanup:

- `integration/stage0-statememory-v1`
- `feature/context-provenance-ingest-v0.1`
- `feature/obsidian-semantic-views-v1`

The semantic-view donor is still intentionally available for Issue #8.

### Absorbed / cleanup candidates

The recent BEAR repair, unified reconciliation, session/toolchain, and BJARKI Context feature branches have been merged into `development` and are not runtime dependencies. They may be deleted after branch-history housekeeping.

## Current work: Issue #13 / draft PR #14

Draft PR #14 contains the documentation refresh and optional-source independence regression gates. It does not change the live timer.

`statememoryd reconcile` is the verified composition surface, but the installed periodic service still executes `statememoryd scan`.

Issue #13 owns the separate live-promotion gate:

1. repository-level optional-source independence tests;
2. explicit proof that generated systemd units do not depend on BJARKI;
3. real-workstation `scan` versus isolated `reconcile` comparison;
4. runtime/cadence measurement;
5. rollback preservation;
6. explicit reversible timer cutover only after the evidence passes.

Do **not** silently change the timer while implementing the gate.

## Next development order

1. Issue #13 — live unified reconciliation promotion evidence and rollback gate.
2. Issue #8 — semantic Obsidian/Base presentation and normalized AI OS projections.
3. Only then add small upstream-first Development, AI, Gaming, Desktop, Artifact, Security, or remote-device adapters where a historical gap is demonstrated.

Work/Development/Personal/Gaming/Education are profile/view concepts, not duplicate storage authorities.

Computer Map remains an experimental read-only projection, not a second source of truth.

## Verification rule

For substantial Rust changes:

```bash
bash v2/tools/verify_local.sh
```

For service-affecting changes, add explicit live rollout and rollback evidence. A successful build or unit suite alone is not promotion evidence.
