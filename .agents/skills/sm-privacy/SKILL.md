---
name: sm-privacy
description: >-
  Audit StateMemory observation profile defaults, consent gates, historical SQLite
  retention vs. ordinary visibility filtering, and secret-key exclusions.
---

# StateMemory Privacy Audit

Use this skill when inspecting or changing profile configuration, collectors, snapshots, IPC, or view visibility.

## Steps

1. Check profile defaults and consent enforcement in [profile.rs](../../../v2/src/profile.rs), [config.rs](../../../v2/src/config.rs), and [cli.rs](../../../v2/src/cli.rs):
   - Missing `profiles` defaults strictly to Core only (`DEFAULT_PROFILES`).
   - Explicit `"profiles": []` remains empty (zero collection).
   - Invalid profile names fail closed.
   - Non-core observation requires `first_run_notice_acknowledged: true` or `--acknowledge-privacy`.
2. Verify disabled-profile historical rows remain in SQLite while being excluded from `current-v1.json`, `current-v2.json`, history summaries, IPC responses, `Computer Map`, and generated Obsidian views unless explicitly requested.
3. Run privacy regression tests:

```bash
# Directory: /home/dad/Projects/logiclab-statememory-dev
cd /home/dad/Projects/logiclab-statememory-dev
STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1 cargo test --manifest-path v2/Cargo.toml --locked --test privacy_e2e
```

## Validation

Confirm `privacy_e2e` passes and `verify_local.sh` privacy surface checks report zero forbidden keys.
