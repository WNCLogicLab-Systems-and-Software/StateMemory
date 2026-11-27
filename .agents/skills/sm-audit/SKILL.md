---
name: sm-audit
description: >-
  Perform focused source correctness, containment, locking, subprocess-bound,
  and pre-commit privacy/secret diff audits on StateMemory changes.
---

# StateMemory Source & Security Audit

Use this skill before committing or declaring a remediation checkpoint complete.

## Steps

1. Check single-authority invariants:
   - File ownership & cleanup: [generated_manifest.rs](../../../v2/src/generated_manifest.rs), [generated_cleanup.rs](../../../v2/src/generated_cleanup.rs)
   - DB locking order: [database_lock.rs](../../../v2/src/database_lock.rs)
   - Subprocess bounds: [bounded_process.rs](../../../v2/src/bounded_process.rs)
2. Verify symlink and path traversal safety (`symlink_metadata`, `O_NOFOLLOW`, canonical prefix checks, no `..` traversal, fail-closed corrupt manifest handling).
3. Inspect the full diff for private paths, PII, credentials, or unintended edits to `demo_vault/` or Python V1 code:

```bash
# Directory: /home/dad/Projects/logiclab-statememory-dev
cd /home/dad/Projects/logiclab-statememory-dev
git status -sb
git diff --stat
```

## Validation

Confirm zero secrets/PII in diff, zero unintended edits outside scope, and all clippy (`-D warnings`) and fmt checks pass.
