---
name: sm-verify
description: >-
  Execute targeted regression tests and the full StateMemory qualification suite,
  recording observed results in the engineering checkpoint.
---

# StateMemory Verification

Use this skill to validate changes incrementally and run the full qualification gate.

## Steps

1. During iteration, run only relevant targeted tests:

```bash
# Directory: <statememory-checkout>
cd <statememory-checkout>
STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1 cargo test --manifest-path v2/Cargo.toml --locked --test manifest_safety
```

2. At the final checkpoint, run the full qualification gate:

```bash
# Directory: <statememory-checkout>
cd <statememory-checkout>
cargo fmt --manifest-path v2/Cargo.toml -- --check
STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1 cargo test --manifest-path v2/Cargo.toml --locked
cargo clippy --manifest-path v2/Cargo.toml --locked --all-targets -- -D warnings
env PYTHONPATH=src pytest tests/
STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1 bash v2/tools/verify_local.sh
```

3. Record exact observed counts, exit codes, and `v2/verification/<stamp>` artifact path in the engineering checkpoint.

## Validation

All commands exit 0 with zero failures, zero warnings (`-D warnings`), and zero skipped checks without explanation.
