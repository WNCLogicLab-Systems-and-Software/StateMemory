# Branch policy

StateMemory uses a small set of branch roles so historical experiments do not compete with current repository truth.

## Canonical line

`main` is the canonical source for new StateMemory work.

The former `development` line was the migration/integration branch used while Rust V2 and unified reconciliation were being proven. GitHub now uses `main` as the default branch, so `development` is no longer a canonical development line.

## Permanent archives

Keep:

- `archive/python-v1-final` — exact complete Python V1 checkpoint `946073e11...`.
- `archive/python-v1-pre-rust-promotion` — original archive alias to the same Python checkpoint.

These are recovery/reference lines. Do not force-update them.

## Frozen donor/history branches

Keep until their remaining donor value is exhausted:

- `integration/stage0-statememory-v1` — unique Stage-0 history/recovery material.
- `feature/context-provenance-ingest-v0.1` — unique Context-ingest donor material.
- `feature/obsidian-semantic-views-v1` — unique semantic-view donor/history used selectively by completed Issue #8.

Do not merge these wholesale. Port only justified behavior into current code with current tests/privacy/authority rules.

## Merged branch cleanup candidates

The following branches contain no commits that are not already reachable from the accepted Rust line and may be deleted after `main` becomes the GitHub default branch:

```text
design/bear-provenance-integration
docs/accept-live-reconcile-v1
feature/bear-user-action-provenance-v1
feature/bjarki-context-history-v1
feature/live-reconcile-cutover-v1
feature/live-reconcile-promotion-gate-v1
feature/live-reconcile-shadow-gate-v1
feature/session-toolchain-observation-v1
feature/typed-obsidian-metadata-v0.1
feature/unified-v2-reconciliation-v1
feature/semantic-ai-os-projections-v1
feature/semantic-evidence-relationships-v1
feature/computer-map-ai-projection-v1
feature/semantic-regeneration-cleanup-v1
v2/rust-foundation
master
```

`development` may also be removed after local checkouts have switched to `main`, no open PR targets `development`, and a final comparison confirms it has no unique unclassified commits. The GitHub default branch is already `main`.

## Cleanup rule

Before deleting any branch, compare it against `main`.

A branch with unique commits must be preserved or explicitly classified before deletion. Never infer "merged" from its name alone.

## Current development order

1. Core migration/integration through Issue #8 is complete.
2. Add small upstream-first evidence adapters only where a demonstrated historical/diagnostic gap remains.
3. Strengthen bounded cross-domain historical correlation as source coverage supports it.
4. Any service-affecting change requires repository verification plus explicit real-machine rollout/rollback evidence.
