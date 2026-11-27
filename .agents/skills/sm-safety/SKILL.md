---
name: sm-safety
description: >-
  Verify isolated execution paths, environment guards, and untouched production
  StateMemory boundaries before and after engineering changes.
---

# StateMemory Safety & Production Isolation

Use this skill before running tests or modifying code, and again before handoff.

## Steps

1. Review protected boundaries in [AGENTS.md](../../../AGENTS.md) and [config.rs](../../../v2/src/config.rs).
2. Verify read-only production baseline without mutating any live state:

```bash
# Directory: /home/dad/Projects/logiclab-statememory-dev
cd /home/dad/Projects/logiclab-statememory-dev
sha256sum ~/.local/libexec/logiclab-statememory/statememoryd
stat -c '%n size=%s mtime=%Y' ~/.local/libexec/logiclab-statememory/statememoryd ~/.local/state/logiclab/statememory/statememory.db ~/Knowledge/LogicLab
systemctl --user is-active logiclab-statememory-observer.service logiclab-statememory-scan.timer
git status -- demo_vault
```

3. Run all development binaries and Cargo tests with isolated synthetic temp paths and:
   `STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1`
4. Verify isolation tests pass (`lifecycle_e2e` Step 17 and `config.rs` isolation tests).

## Validation

Confirm production binary SHA-256 and mtime are unchanged, systemd units remain active/undisturbed, `demo_vault/` is unmodified, and no test writes outside temporary directories or `/home/dad/Projects/logiclab-statememory-dev`.
