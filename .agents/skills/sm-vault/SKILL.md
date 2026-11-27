---
name: sm-vault
description: >-
  Inspect generated-file ownership, single-writer compliance, Markdown, Canvas,
  Bases, and vault verification integrity.
---

# StateMemory Vault & Ownership Audit

Use this skill when modifying or auditing generated Obsidian views, Bases, Canvas, provisioning, or cleanup.

## Steps

1. Review [PRODUCT_CONTRACT.md](../../../docs/PRODUCT_CONTRACT.md) Section 2.
2. Verify all production view modules route through `GeneratedSession` / `generated_manifest.rs` and zero rogue writers or heuristic ownership checks exist:

```bash
# Directory: /home/dad/Projects/logiclab-statememory-dev
cd /home/dad/Projects/logiclab-statememory-dev
grep -rn "atomic_write\|write_generated\|fs::write\|fs::remove_file\|is_statememory_owned_markdown" v2/src/project_views.rs v2/src/runtime_views.rs v2/src/bear_views.rs v2/src/daily_views.rs v2/src/setup_history_views.rs v2/src/system_provenance_views.rs v2/src/computer_map.rs v2/src/obsidian_semantics.rs v2/src/vault_provision.rs v2/src/generated_cleanup.rs
```

3. Run manifest safety tests and verify a synthetic vault (never touch `demo_vault/` or `~/Knowledge/LogicLab`):

```bash
# Directory: /home/dad/Projects/logiclab-statememory-dev
cd /home/dad/Projects/logiclab-statememory-dev
STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1 cargo test --manifest-path v2/Cargo.toml --locked --test manifest_safety
```

## Validation

Confirm zero non-test raw `fs::write`/`atomic_write`/`fs::remove_file` calls in view renderers and all `manifest_safety` tests pass.
