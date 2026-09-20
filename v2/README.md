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

## Phase 1 parity implementation

The branch now contains Rust implementations for:

- V1 coverage/delivery enums and records;
- bounded snapshot/live-event/BEAR protocol validation;
- V1 secret-prone BEAR field rejection and event allowlists;
- SQLite schema v3 initialization and migration;
- deterministic event identity and revision tracking;
- observed-state and collector-coverage persistence;
- V1 bounded `current-v1.json` projection and atomic publication;
- same-user Unix IPC runtime-directory and `SO_PEERCRED` checks;
- typed/idempotent BEAR provenance ingestion and ACK framing.

These are migration implementations, **not yet promotion evidence**. The active Python service remains unchanged.

## Local verification

This branch intentionally does not contain a fabricated lockfile. On a Rust-enabled Kubuntu development machine, run:

```bash
cd v2
cargo generate-lockfile
cargo fmt --check
cargo check
cargo test
cargo run --quiet
```

After the dependency set is confirmed, commit the generated `Cargo.lock` and switch the final gates to `--locked`.

Expected daemon identity includes `authority=observation-only` and `profiles=core`.

## Migration order

1. core models and contract fixtures — **IMPLEMENTED / NEEDS CARGO VERIFICATION**
2. V1 storage, coverage and privacy parity — **IMPLEMENTED / NEEDS CARGO VERIFICATION**
3. snapshot, Unix IPC and BEAR-ingest parity — **IMPLEMENTED / NEEDS CARGO VERIFICATION**
4. lifecycle, observer and debounce parity — pending
5. existing developer/runtime/package collectors — pending
6. Core PC profile — pending
7. Personal Desktop and Developer V2 profiles — pending
8. Gaming profile — pending
9. known-good checkpoints and historical correlation — pending
10. shadow comparison and explicit service promotion — pending

Do not switch the active StateMemory user service to Rust merely because the new binary builds. Promotion requires behavioral parity evidence and explicit acceptance.
