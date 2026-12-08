---
name: sm-handoff
description: >-
  Produce accurate independent-review evidence and update the engineering checkpoint for independent review.
---

# StateMemory Independent Review Handoff

Use this skill after all qualification checks pass and changes are committed on the development branch.

## Steps

1. Update the engineering checkpoint with:
   - Exact candidate commit SHA
   - Active assignment & last verified checkpoint
   - Canonical `DP-01` through `DP-17` dispositions (never rename IDs; never mark all 17 closed or claim independent acceptance)
   - Actual observed test counts and `v2/verification/<stamp>` artifact path
   - Known remaining limitations and next authorized action (await independent review)
2. Collect exact git and production-protection evidence:

```bash
# Directory: <statememory-checkout>
cd <statememory-checkout>
git status -sb && git rev-parse HEAD && git diff --name-status HEAD~1..HEAD
```

3. Push only to the development branch (never `main` or tags) and present the 9-point review handoff report.

## Validation

Confirm working tree is clean and the remote development branch matches local `HEAD`, and every reported SHA, file path, and test count matches direct tool output.
