# StateMemory repository status

Status date: 2026-09-22

## Primary line

- Default branch: `development`
- Accepted head before current cutover branch: `a7d0f672e87fd7cf7b8d55eb99ab4420454d0175`
- Active implementation: promoted Rust V2 under `v2/`
- Live binary path: `~/.local/libexec/logiclab-statememory/statememoryd`
- Current live periodic command: `statememoryd scan`
- Verified target composition command: `statememoryd reconcile`
- Python V1 remains preserved as regression/reference and historical rollback-era implementation.
- StateMemory remains observation/provenance/history only; BEAR remains capability/approval/execution authority.

## Accepted migration and integration evidence

The original Rust migration remains accepted:

- 13/13 real-machine Python/Rust equal shadow runs;
- guarded Rust promotion;
- successful live observer and scheduled Rust scans.

Post-promotion AI OS slices now accepted on `development`:

- PR #9 — bounded BEAR application/game-launch provenance;
- PR #10 — unified non-live V1/Core/Developer reconciliation;
- PR #11 — manager-native session/toolchain observation;
- PR #12 — bounded BJARKI Context history adapter;
- PR #14 — optional-source independence regression gates and current status repair;
- PR #15 — non-mutating live reconcile promotion evidence tool/runbook.

Latest completed repository gate:

```text
SUMMARY PASS=58 FAIL=0 SKIP=0
Artifacts: v2/verification/20260923T003926Z
```

Accepted real-workstation reconcile comparison:

```text
Evidence: v2/verification/reconcile-promotion-20260923T005020Z/report.json
safe_to_consider_cutover = true
scan = 45.076905s
reconcile = 46.520912s
ratio = 1.032
V1 snapshots = equal
generated trees = equal (131 files each)
all six reconcile adapters = healthy
Context coverage = healthy
```

The comparison commands targeted only isolated database copies. The live database mtime advanced concurrently because the existing live timer remained active; that is not attributed to the evidence tool.

## Optional dependency result

StateMemory does not require BJARKI to run.

Whole-reconciliation tests now permanently verify:

- missing Context reports `unavailable`, retains prior Context evidence, and does not break unrelated adapters;
- privacy-invalid Context reports `degraded`, retains prior Context evidence, and does not leak the rejected private value;
- generated user-systemd units contain no BJARKI dependency.

BEAR and tool managers remain optional bounded evidence providers rather than StateMemory startup/runtime prerequisites.

## Current work — Issue #13 / draft PR #16

PR #16 is the explicit live cutover slice.

Repository unit generation keeps the existing compatibility service name
`logiclab-statememory-scan.service` but changes its generated command to:

```text
statememoryd reconcile
```

The timer name and observer remain stable.

The branch adds `v2/tools/reconcile_cutover_bundle.py`, which prepares exact binary/unit/database rollback evidence and separate human-executed activation/rollback plans. Preparing the bundle does not mutate the live binary, database, unit files, or service state.

Required sequence:

1. full repository verifier on PR #16;
2. exact release build;
3. prepare/inspect cutover bundle against the accepted promotion report;
4. explicit activation;
5. first live reconciliation;
6. observer/timer/V1/V2 verification;
7. preserve rollback bundle until Issue #13 is accepted.

## Branch classification

### Primary / archive

- `development` — source of truth.
- `archive/python-v1-pre-rust-promotion` — exact pre-Rust recovery/reference line.

### Frozen donors

- `integration/stage0-statememory-v1`
- `feature/context-provenance-ingest-v0.1`
- `feature/obsidian-semantic-views-v1`

Do not merge donors wholesale. Issue #8 may selectively port semantic-view behavior.

### Merged feature branches

BEAR repair, unified reconciliation, session/toolchain, BJARKI Context, optional-source hardening, and reconcile-promotion tooling are already represented in `development`; they are not runtime dependencies.

## Next order

1. finish Issue #13 live reconcile cutover and acceptance;
2. Issue #8 semantic Obsidian/Base and normalized AI OS projections;
3. then small upstream-first adapters only where a demonstrated historical gap exists.

Computer Map remains a derived read-only projection, not a second source of truth.

## Verification rule

```bash
bash v2/tools/verify_local.sh
```

Service-affecting changes additionally require explicit rollout and rollback evidence.
