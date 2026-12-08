---
name: sm-resume
description: >-
  Recover current StateMemory engineering state from live repository, Git, and
  checkpoint evidence before starting or resuming work.
---

# StateMemory Resume

Use this skill at the start of a session or after context compaction to establish exact repository truth.

## Steps

1. Read the release documentation (`README.md`, `RELEASE_NOTES_2.0.0-alpha.0.md`, `QUALIFICATION_DISCLOSURES.md`).
2. Inspect live Git and worktree state:

```bash
# Directory: <statememory-checkout>
cd <statememory-checkout>
git status -sb && git rev-parse HEAD && git log --oneline -n 5
```

3. Compare live `HEAD`, branch, and working tree against the engineering checkpoint.
4. If live state conflicts with documented state, report the discrepancy before editing code.

## Validation

Confirm the branch is the development branch and `HEAD` matches or intentionally advances the documented candidate SHA, and `demo_vault/` has no unintended changes.
