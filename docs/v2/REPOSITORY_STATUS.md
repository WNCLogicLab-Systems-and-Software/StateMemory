# StateMemory repository status

Status date: 2026-09-21

## Primary line

- Default branch: `development`
- Active implementation: Rust V2 under `v2/`
- Live binary: `~/.local/libexec/logiclab-statememory/statememoryd`
- Python V1 under `src/statememory/`: preserved regression/reference and rollback-era implementation
- Authority boundary: StateMemory remains observation/provenance/history only; BEAR remains permissions, approvals, deterministic action, and execution authority.

## Accepted migration evidence

- Full local verifier: `PASS=56 FAIL=0 SKIP=0`
- Real-workstation shadow campaign: 13/13 equal, 0 mismatches, 0 errors, 7,552-second span
- Guarded promotion bundle: `promotion-bundle-003`
- Post-promotion observer: active/running
- Post-promotion scheduled scans: successful
- Stable deployed Rust binary matched the accepted shadow-tested SHA-256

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

Near-term implementation order:

1. Issue #5 — accept current BEAR `application.launch` / `game.launch` provenance in Rust;
2. Issue #6 — compose the already-implemented V1/Core V2/Developer V2 scans behind one bounded reconciliation path;
3. Issue #4 — add manager-native session/toolchain observation beginning with mise;
4. Issue #7 — add the read-only BJARKI Context history adapter;
5. Issue #8 — port semantic Obsidian/Base presentation and extend derived AI OS projections;
6. only then expand additional upstream-first Development, AI, Gaming, Desktop, Artifact, Security, and remote-device adapters.

Work/Development/Personal/Gaming/Education remain useful profile/view concepts, but they must not become duplicate authorities or storage silos.

Computer Map remains an experimental read-only projection, not a second source of truth.

## Verification rule

For substantial Rust changes:

```bash
bash v2/tools/verify_local.sh
```

For service-affecting changes, add explicit live rollout and rollback evidence. Do not infer that a successful build alone is promotion evidence.
