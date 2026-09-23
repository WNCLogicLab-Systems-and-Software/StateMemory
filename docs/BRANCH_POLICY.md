# Branch policy

StateMemory uses a small set of branch roles so historical experiments do not compete with current repository truth.

## Canonical line

`main` is the canonical source for new StateMemory work.

The former `development` line was the migration/integration branch used while Rust V2 and unified reconciliation were being proven. It should not become a second long-lived source of truth after the GitHub default branch is changed to `main`.

## Permanent archives

Keep:

- `archive/python-v1-final` — exact complete Python V1 checkpoint `946073e11...`.
- `archive/python-v1-pre-rust-promotion` — original archive alias to the same Python checkpoint.

These are recovery/reference lines. Do not force-update them.

## Frozen donor/history branches

Keep until their remaining donor value is exhausted:

- `integration/stage0-statememory-v1` — unique Stage-0 history/recovery material.
- `feature/context-provenance-ingest-v0.1` — unique Context-ingest donor material.
- `feature/obsidian-semantic-views-v1` — unique semantic-view donor for Issue #8.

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
v2/rust-foundation
master
```

`development` may also be removed after:

1. GitHub default branch is `main`;
2. local checkouts have switched to `main`;
3. no open PR targets `development`;
4. `main` is verified to contain the accepted Rust/live-reconcile history.

## Cleanup rule

Before deleting any branch, compare it against `main`.

A branch with unique commits must be preserved or explicitly classified before deletion. Never infer "merged" from its name alone.

## Current development order

1. Issue #8 — semantic Obsidian/Base and normalized AI OS projections.
2. Small upstream-first evidence adapters only where a demonstrated gap remains.
3. Any service-affecting change requires repository verification plus explicit real-machine rollout/rollback evidence.
