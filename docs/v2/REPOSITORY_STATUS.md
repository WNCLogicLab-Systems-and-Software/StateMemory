# StateMemory repository status

Status date: 2026-09-22

## Primary line

- Default branch: `development`
- Accepted `development` head for live reconcile cutover: `a661a4d746d7fa40bdf1810d677a2deb8dcb96ca`
- Active implementation: promoted Rust V2 under `v2/`
- Live binary path: `~/.local/libexec/logiclab-statememory/statememoryd`
- Current live periodic command: `statememoryd reconcile`
- Stable periodic service name remains `logiclab-statememory-scan.service` for compatibility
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
- PR #16 — reversible live reconcile cutover tooling and promoted periodic unit template.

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

## Live reconcile promotion accepted

Issue #13's live promotion is accepted.

Repository verifier before merge:

```text
SUMMARY PASS=60 FAIL=0 SKIP=0
Artifacts: v2/verification/20260923T010809Z
```

Merged cutover implementation:

```text
PR #16 merge: a661a4d746d7fa40bdf1810d677a2deb8dcb96ca
deployed binary SHA-256:
a8867ea5dd719dd252ef294706737dcbb6faa7601ea4ee6a51df78ce92250c2e
```

Live accepted periodic unit:

```text
logiclab-statememory-scan.service
ExecStart="/home/dad/.local/libexec/logiclab-statememory/statememoryd" reconcile
```

Activation acceptance:

- observer active;
- timer active;
- first explicit reconciliation returned `Result=success`, `ExecMainStatus=0`;
- both V1 and V2 snapshots published;
- all reported V2 coverage domains healthy.

Timer-fired acceptance:

```text
LastTriggerUSec = Tue 2026-09-22 21:25:44 EDT
ExecMainStartTimestamp = Tue 2026-09-22 21:25:44 EDT
ExecMainExitTimestamp = Tue 2026-09-22 21:26:28 EDT
Result = success
ExecMainStatus = 0
timer = active/waiting
```

The timer-fired reconciliation reported `overall_status=healthy`; compatibility-v1, core-v2, developer-v2, toolchain-v2, context-v2, and snapshot-v2 were all healthy. It refreshed `current-v1.json` and `current-v2.json` at 21:26:28 EDT.

Rollback evidence is retained at `v2/verification/reconcile-cutover-20260923T011701Z`. Normal rollback restores the exact pre-cutover binary and units without automatically restoring the database.

Rollback is independently verified from staged/hash-pinned evidence and the isolated verifier fixture rather than deliberately exercised against the healthy live service.

## Current work

Issue #8 — semantic Obsidian/Base presentation and normalized AI OS projections — is now the next implementation milestone. Generated views remain rebuildable presentation only, never a second source of truth.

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

1. Issue #8 semantic Obsidian/Base and normalized AI OS projections;
2. then small upstream-first adapters only where a demonstrated historical gap exists.

Computer Map remains a derived read-only projection, not a second source of truth.

## Verification rule

```bash
bash v2/tools/verify_local.sh
```

Service-affecting changes additionally require explicit rollout and rollback evidence.
