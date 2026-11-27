---
name: sm-resume
description: >-
  Recover current StateMemory engineering state from live repository, Git, and
  checkpoint evidence before starting or resuming work.
---

# StateMemory Resume

Use this skill at the start of a session or after context compaction to establish exact repository truth.

## Steps

1. Read [AGENTS.md](../../../AGENTS.md) and [DEVELOPMENT_CHECKPOINT.md](../../../docs/DEVELOPMENT_CHECKPOINT.md).
2. Inspect live Git and worktree state:

```bash
# Directory: /home/dad/Projects/logiclab-statememory-dev
cd /home/dad/Projects/logiclab-statememory-dev
git status -sb && git rev-parse HEAD && git log --oneline -n 5
```

3. Compare live `HEAD`, branch (`develop/developer-preview`), and working tree against `docs/DEVELOPMENT_CHECKPOINT.md`.
4. If live state conflicts with documented state, report the discrepancy before editing code.

## Validation

Confirm branch is `develop/developer-preview`, `HEAD` matches or intentionally advances the documented candidate SHA, and `demo_vault/` has no unintended changes.
