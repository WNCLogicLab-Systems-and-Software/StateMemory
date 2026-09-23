# Branch policy

StateMemory uses a small set of branch roles so historical experiments do not compete with current repository truth.

## Canonical line

`main` is the canonical repository truth. StateMemory is currently in stable/maintenance posture; this is not a freeze and does not prohibit justified bug, security, compatibility, verification, or maintenance work.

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

Merged feature branches are temporary. After an accepted merge, delete the branch once a final comparison proves it has zero commits outside `main`, unless it has deliberate archive or donor/history value.

As of 2026-09-23, the following remaining merged branches were reconfirmed with `ahead_by=0` relative to current `main` and are safe cleanup candidates:

```text
chore/post-issue8-consolidation
feature/computer-map-ai-projection-v1
feature/local-ai-ollama-evidence-v1
feature/semantic-ai-os-projections-v1
feature/semantic-evidence-relationships-v1
feature/semantic-regeneration-cleanup-v1
```

They are not long-lived lines of authority. Remove them when remote branch deletion is available.

## Cleanup rule

Before deleting any branch, compare it against `main`.

A branch with unique commits must be preserved or explicitly classified before deletion. Never infer "merged" from its name alone.

## Maintenance posture

StateMemory is not abandoned or frozen forever. Current policy is:

1. Preserve the accepted Rust V2, reconciliation, semantic projection, Computer Map, and Local-AI contracts.
2. Permit bugs, security fixes, verification, compatibility repairs, and required maintenance.
3. Open feature development only when a concrete historical or diagnostic question cannot be answered with existing evidence.
4. Do not add an evidence adapter merely because another subsystem can be observed.
5. Any service-affecting change still requires repository verification plus explicit real-machine rollout/rollback evidence.
