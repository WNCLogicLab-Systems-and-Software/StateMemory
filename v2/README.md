# StateMemory V2 Rust workspace

This directory contains the migration-era Rust implementation of StateMemory V2.

The Python V1 implementation remains the behavioral authority until the parity and promotion gates in `docs/v2/STATE_MEMORY_V2_DESIGN.md` are satisfied.

## Current foundation

- Rust package: `statememory-v2`
- daemon binary: `statememoryd`
- version: `2.0.0-alpha.0`
- authority: observation-only
- default profile: `core`
- optional profile vocabulary: personal desktop, developer, gaming

The initial scaffold intentionally contains no production collectors and does not replace or modify the V1 systemd service.

## Local verification

Run from `v2/` on a machine with Rust/Cargo installed:

```bash
cargo fmt --check
cargo check --locked
cargo test --locked
cargo run --locked --quiet
```

Expected daemon identity includes `authority=observation-only` and `profiles=core`.

## Migration order

1. core models and contract fixtures;
2. V1 storage, coverage and privacy parity;
3. snapshot, Unix IPC and BEAR-ingest parity;
4. lifecycle, observer and debounce parity;
5. existing developer/runtime/package collectors;
6. Core PC profile;
7. Personal Desktop and Developer V2 profiles;
8. Gaming profile;
9. known-good checkpoints and historical correlation;
10. shadow comparison and explicit service promotion.

Do not switch the active StateMemory user service to Rust merely because the new binary builds. Promotion requires behavioral parity evidence and explicit acceptance.
