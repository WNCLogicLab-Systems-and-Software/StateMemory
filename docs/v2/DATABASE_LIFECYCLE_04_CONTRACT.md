# StateMemory Database Lifecycle, Integrity, Backup and Recovery Contract (Assignment 04)

## Scope

This contract covers the Assignment 04 (`SM04-ANTIGRAVITY-01`) database lifecycle, schema admission, WAL/transaction atomicity, bounded administrative integrity checking, consistent backup creation, and validated independent restore controls across `v2/src/storage.rs`, `v2/src/v2_storage.rs`, `v2/src/checkpoints.rs`, `v2/src/observation.rs`, `v2/src/lifecycle.rs`, `v2/src/correlation.rs`, `v2/src/doctor.rs`, and `v2/src/cli.rs`.

## 1. Initialization, Schema Admission, and Safe Open Paths

- **Path and Header Validation:** `validate_existing_sqlite_path` and `validate_no_symlink_ancestors` reject symlinked ancestors, symlink leaves (including dangling symlinks), non-regular files, non-current-user ownership (using `symlink_metadata`), empty files on read-only open, and non-SQLite byte headers (checking the 16-byte `"SQLite format 3\0"` signature via `O_NOFOLLOW`) before modifying permissions (`0o600` files / `0o700` parent directories) or invoking SQLite.
- **Transactional Initialization:** `initialize_database` and `initialize_v2_extension` create new database files with `O_NOFOLLOW | O_CREAT | O_EXCL` (`0o600`) and wrap schema DDL, partial-table verification, singleton `schema_version` / `v2_schema_version` checks (`COUNT(*) == 1`, positive integer, `<= SCHEMA_VERSION` / `V2_EXTENSION_SCHEMA_VERSION`), and migrations inside `TransactionBehavior::Immediate`.
- **Read-Only Access:** `open_database_read_only` enforces `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` and never creates missing files. Read-only `VACUUM INTO` backup/restore sources use `open_database_vacuum_source` (`SQLITE_OPEN_READ_ONLY` without `query_only = ON` after `validate_existing_sqlite_path(true)`), keeping the source file strictly read-only while allowing SQLite `VACUUM INTO` staging.

## 2. Transaction Atomicity and WAL Consistency

- `record_project_checkpoint` wraps `v2_checkpoints` insertion and `record_v2_event_conn` inside a single `TransactionBehavior::Immediate` transaction so partial `v2_events` failures roll back cleanly without orphaned checkpoint rows.
- `record_removal` wraps `record_event_conn` and `delete_observed_state_conn` inside one `TransactionBehavior::Immediate` transaction.
- `record_observation` opens the database through `open_database_read_write`.
- Busy contention remains bounded via `DEFAULT_BUSY_TIMEOUT`.

## 3. Bounded Administrative Integrity Checking & Redaction

- `run_doctor` delegates to `run_doctor_with_options` with a bounded default `integrity_timeout` (`30s`) and optional cancellation flag (`cancel_integrity`).
- Integrity verification uses `PRAGMA integrity_check(1);` monitored by an interrupt watchdog thread (`conn.get_interrupt_handle()`) and bounded busy polling (`20ms` retry slice capped by `integrity_timeout`/`cancel_integrity`). Interruption or timeout maps `sqlite_integrity` (and skips subsequent contended schema reads to preserve the response bound) and `DoctorReport.status` to `"incomplete"`, never `"healthy"`.
- Structural `PRAGMA integrity_check` failures and SQLite open/query errors return fixed redacted details (`(details redacted)`) so arbitrary database row/page contents are never surfaced in reports or CLI errors (`execute_backup` / `execute_restore` via `format_doctor_error`).
- `v1_schema_version` (`3` or `4`, singleton row) and `v2_schema_version` (`1..=4`, singleton row when any V2 table is present; uninitialized when zero V2 tables exist) report `"error"` -> `"failing"` when malformed, duplicated, partial, or unsupported.

## 4. Atomic Staging, Fsync, Backup, and Restore Guarantees

- **Lifecycle Path & Symmetric Alias Safety:** `validate_lifecycle_path`, `validate_sidecar_if_present`, and symmetric 3×3 `paths_alias_or_sidecar` (`[path, path-wal, path-shm]`) reject empty paths, `..` traversal components, symlinked ancestors/leaves (including dangling symlinks), non-regular files, wrong ownership, self-aliasing, and any source/destination main-to-sidecar or sidecar-to-sidecar aliasing (including backups named `{target}-wal` or `{target}-shm`) before creating directories or acquiring locks (`acquire_operation_lock` / `acquire_maintenance_lock`).
- **Destination Sidecar & Orphan Admission:** Both backup (`04-F01`) and restore (`04-F03`) validate destination sidecars (`-wal`, `-shm`) up front and again after pre-publish hooks. Under `!allow_replace`, pre-existing or concurrently appearing destination sidecars fail closed without modifying foreign bytes. Orphaned `-wal`/`-shm` files without a main database fail closed under both `!allow_replace` and `allow_replace`.
- **Replacement Quiescence & Rollback Recovery:** Replacement restores (`allow_replace = true`) verify source target validity before generating an exclusively created (`.statememory-rollback-<pid>-<nonce>-<seq>.db`, `O_NOFOLLOW | O_CREAT | O_EXCL`, `0o600`) rollback artifact (`"rollback_kind": "sqlite_consistent_snapshot"` for valid SQLite targets, `"raw_file_copy_unverified"` only for corrupt targets with zero `-wal`/`-shm` sidecars; corrupt targets with sidecars fail closed). `quiesce_target_wal` executes `PRAGMA wal_checkpoint(TRUNCATE);`, verifies `(busy == 0 && checkpointed == log)` and zero-byte `-wal` truncation before replacement, and unlinks validated sidecars strictly after atomic `fs::rename` succeeds. `RollbackCleanup` removes unused rollback files on unmutated prepublication aborts and retains rollback artifacts after target WAL quiescence, mutation, or `"published_durability_unconfirmed"` (`"durability_confirmed": false`) post-publish directory sync uncertainty.
- **Pre-Validation & Schema Preservation:** Backup and restore validate source SQLite integrity (`PRAGMA integrity_check(1)` redacted) and schema tables/versions (`validate_database_schema`), with exact V1/V2 logical record count parity verified against the static source in `restore_database`, restoring V1-only backups as V1-only and V1+V2 backups as V1+V2 without unconditional V2 table creation, while subjecting all subsequent ordinary/diagnostic/AI-context/derived-view reads to active policy consent and legacy pre-decode attribution/collector filtering (`v2_storage::list_ordinary_v2_coverage_with_profiles`, `v2_storage::list_all_v2_states_projection`, `correlation::coverage_projection`).
