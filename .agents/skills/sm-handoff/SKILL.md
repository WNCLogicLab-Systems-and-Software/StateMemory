---
name: sm-handoff
description: >-
  Produce accurate independent-review evidence and update
  docs/DEVELOPMENT_CHECKPOINT.md for GPT-6.2, Grok, and human owner review.
---

# StateMemory Independent Review Handoff

Use this skill after all qualification checks pass and changes are committed on `develop/developer-preview`.

## Steps

1. Update [DEVELOPMENT_CHECKPOINT.md](../../../docs/DEVELOPMENT_CHECKPOINT.md) with:
   - Exact candidate commit SHA
   - Active assignment & last verified checkpoint
   - Canonical `DP-01` through `DP-17` dispositions (never rename IDs; never mark all 17 closed or claim independent acceptance)
   - Actual observed test counts and `v2/verification/<stamp>` artifact path
   - Known remaining limitations and next authorized action (await GPT-6.2 review)
2. Collect exact git and production-protection evidence:

```bash
# Directory: /home/dad/Projects/logiclab-statememory-dev
cd /home/dad/Projects/logiclab-statememory-dev
git status -sb && git rev-parse HEAD && git diff --name-status 9f46f03c64ec49bdc683acd30b316f187f0a7d65..HEAD
```

3. Push only to `develop/developer-preview` (never `main` or tags) and present the 9-point review handoff report.

## Validation

Confirm working tree is clean, remote `origin/develop/developer-preview` matches local `HEAD`, and every reported SHA, file path, and test count matches direct tool output.
