# StateMemory repository status

Status date: 2026-09-22

## Primary line

- Default branch: `development`
- Active implementation: Rust V2 under `v2/`
- Live binary: `~/.local/libexec/logiclab-statememory/statememoryd`
- Python V1 under `src/statememory/`: preserved regression/reference and rollback-era implementation
- Authority boundary: StateMemory remains observation/provenance/history only; BEAR remains permissions, approvals, deterministic action, and execution authority.

## Accepted migration evidence

- Rust promotion verifier: `PASS=56 FAIL=0 SKIP=0`
- Real-workstation shadow campaign: 13/13 equal, 0 mismatches, 0 errors, 7,552-second span
- Guarded promotion bundle: `promotion-bundle-003`
- Post-promotion observer: active/running
- Post-promotion scheduled scans: successful
- Stable deployed Rust binary matched the accepted shadow-tested SHA-256

## Accepted AI OS integration evidence

- PR #9 merged at `43883aa`: Rust accepts the current bounded BEAR `application.launch` / `game.launch` provenance contract.
- PR #10 merged at `29cf2aa`: non-live unified `reconcile` path composes V1 compatibility + Core V2 + Developer V2 and publishes one final `current-v2.json`.
- PR #11 merged at `78cf5f6`: manager-native session/toolchain observation v1 adds bounded mise/toolchain context and reuses existing V1 nvm/uv/rustup/project/PATH evidence with per-source removal authority.
- Current branch-wide verifier for Issue #4: `PASS=57 FAIL=0 SKIP=0`.
- Verification artifact: `v2/verification/20260922T042215Z`.
- Final isolated real-workstation toolchain reconciliation: all five adapters healthy.
- Real isolated result: V1 revision 121; V2 revision 92; profiles `[core, developer]`; Toolchain V2 evidence 33; mise manager rows 2; PATH-active rows 6; manager-installed rows 4; project environments 9; project requests 12.
- The real-machine gate deliberately stripped the interactive PATH to system directories and still discovered the user's actual mise installation, proving the service-vs-shell discrepancy is represented without copying shell PATH into systemd.
- Live systemd scan unit remains on `statememoryd scan`; promotion of `reconcile` to the timer is a separate future rollout gate.

See `docs/v2/SHADOW_PROMOTION_RUNBOOK.md` for the detailed evidence trail.

## Branch classification

### Merge/promotion line

- `v2/rust-foundation` — Rust rewrite, V1 parity, promotion tooling, and accepted live implementation. Merged into `development` through PR #3 at merge commit `235d686`.
- `archive/python-v1-pre-rust-promotion` — exact pre-merge Python-era `development` checkpoint retained as an archival recovery/reference line.

### Frozen donor / experimental lines

These branches contain work not included in stable Python V1 parity and must not be merged wholesale merely for cleanup:

- `integration/stage0-statememory-v1` — 38 unique commits; umbrella Stage-0 donor containing Context ingest, semantic Obsidian work, and typed application/game-launch provenance.
- `feature/context-provenance-ingest-v0.1` — 27 unique Context-ingest commits represented within Stage-0.
- `feature/obsidian-semantic-views-v1` — 9 unique semantic-view commits represented within Stage-0.

Adopt from these branches deliberately, feature by feature, only after checking the current Rust architecture and privacy/authority contracts.

### Historical / already absorbed lines

These contain no unique commits relative to the promoted Rust line and are retained only as branch history unless deleted manually later:

- `master`
- `design/bear-provenance-integration`
- `feature/typed-obsidian-metadata-v0.1`

## Promotion result

PR #3 is merged. `development` is the primary post-migration line and contains both the preserved Python V1 source/history and the promoted Rust V2 implementation.

## Next development rule

New work should branch from the merged `development` line. Do not branch new features from Python V1 or the frozen Stage-0 donors.

The cross-repository AI OS integration direction is now defined in `docs/v2/AI_OS_INTEGRATION_ARCHITECTURE.md`.

Completed AI OS integration slices:

1. Issue #5 / PR #9 — BEAR `application.launch` / `game.launch` provenance repair: complete.
2. Issue #6 / PR #10 — unified non-live V1/Core V2/Developer V2 reconciliation: complete.
3. Issue #4 / PR #11 — manager-native session/toolchain observation v1: complete.

Near-term implementation order:

1. Issue #7 — add the read-only BJARKI Context history adapter;
2. Issue #8 — port semantic Obsidian/Base presentation and extend derived AI OS projections;
3. only then expand additional upstream-first Development, AI, Gaming, Desktop, Artifact, Security, and remote-device adapters.

The installed timer remains on `scan`. Do not promote `reconcile` into the live systemd path as part of Issue #7; that still requires its own later evidence/rollback gate.

Work/Development/Personal/Gaming/Education remain useful profile/view concepts, but they must not become duplicate authorities or storage silos.

Computer Map remains an experimental read-only projection, not a second source of truth.

## Verification rule

For substantial Rust changes:

```bash
bash v2/tools/verify_local.sh
```

For service-affecting changes, add explicit live rollout and rollback evidence. Do not infer that a successful build alone is promotion evidence.
