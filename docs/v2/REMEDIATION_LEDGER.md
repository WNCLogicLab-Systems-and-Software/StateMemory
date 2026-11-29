# StateMemory V2 — Second Independent Review Remediation Ledger

**Date**: 2026-11-26  
**Auditor / Remediation Author**: WNC LogicLab Systems Intelligence  
**Target Repository**: `https://github.com/KurtusCobain/logiclab-statememory`  
**Branch**: `develop/developer-preview`  
**Reference Candidate**: `1c66550bd280913a5cecd5e71a00d62e05dc0320`  
**Status**: DP-01–DP-05 accepted within Assignment 02D scope, with documented limitations. DP-06–DP-16 retain prior dispositions; DP-17 remains `OWNER_ACCEPTANCE_REQUIRED`.

**Accepted 02D source**: `d1dc7e45d6dc1ecabdd42260f624c2e9f1deb440` — see [02D acceptance record](PRIVACY_02D_ACCEPTANCE.md). The original reference candidate and earlier remediation descriptions are retained as historical records; later reviewed corrections supersede conflicting earlier behavior.

---

## 1. Executive Summary

This ledger tracks the targeted engineering closure for StateMemory V2 against the canonical 17 independent review findings (DP-01 through DP-17). The canonical finding identifiers and titles authorized by WNC LogicLab Systems Intelligence are permanently maintained.

All work is conducted in `/home/dad/Projects/logiclab-statememory-dev` on branch `develop/developer-preview`. The operational production daemon, live database, systemd units, and live Obsidian vault remain 100% protected and untouched.

---

## 2. Canonical Finding Ledger (DP-01 through DP-17)

### DP-01 — Incorrect default privacy configuration
- **Canonical Finding**: Missing profile configuration must default strictly to Core Hardware and Operating System. Explicitly empty profile arrays (`[]`) must remain empty (zero collection). Invalid profile configurations must fail closed.
- **Remediation**:
  - `v2/src/profile.rs`: `DEFAULT_PROFILES = &[Profile::Core]`.
  - `v2/src/config.rs`: `profiles_from_json` returns `vec![Profile::Core]` ONLY when `profiles` key is absent (`None`). When `"profiles": []` is explicitly provided, it preserves an empty list (`Vec::new()`), disabling all non-core and core collections. Invalid profiles fail closed with a configuration error.
  - Superseded by 02A: omitted `profiles` defaults strictly to Core; legacy keys do not silently broaden collection scope.
- **Status**: **Accepted — default Core, explicit empty and fail-closed configuration contract.** See 02D acceptance record.
- **Verification Evidence**: `v2/tests/privacy_e2e.rs` (`test_privacy_configuration_edge_cases`), `v2/tests/lifecycle_e2e.rs`.

### DP-02 — Compatibility collectors and other collection paths bypass privacy selection
- **Canonical Finding**: Compatibility collectors, targeted scans, and reconciliation entry points must not bypass profile gating. All new installations require first-run disclosure and confirmation before observation begins.
- **Remediation**:
  - `v2/src/config.rs`: `enforce_privacy_consent` requires first-run disclosure & confirmation (`first_run_notice_acknowledged: true` or `--acknowledge-privacy`) for all new installations.
  - `v2/src/cli.rs`: Wired `enforce_privacy_consent` into every collection entry point: `scan`, `reconcile`, `observe`, `core-scan`, `developer-scan`, `local-ai-scan`.
  - `v2/src/reconcile.rs` & `v2/src/scan.rs`: Pre-collection gating ensures disabled adapters return `AdapterOutcome::disabled` without executing subprocesses or reading unauthorized evidence.
- **Status**: **Accepted scoped remediation — authoritative collection and revocation controls.** See 02D acceptance record.
- **Verification Evidence**: `v2/tests/privacy_e2e.rs` (`test_eight_step_privacy_lifecycle`), `v2/tests/lifecycle_e2e.rs`.

### DP-03 — Historical evidence exposure through exports and other ordinary interfaces
- **Canonical Finding**: Disabled-profile historical evidence must remain preserved in SQLite, but ordinary consumer interfaces (V1 compatibility exports, resident startup exports, generated semantic views, daily history, project and runtime views, BEAR interfaces, IPC, Computer Map, Bases, and Canvas) must enforce historical visibility policy.
- **Remediation**:
  - `v2/src/v2_snapshot.rs`: `publish_v2_snapshot_with_profiles` filters states by active profiles.
  - `v2/src/v2_history.rs`: `summarize_v2_history_with_profiles` filters summary categories by active profiles.
  - `v2/src/computer_map.rs`: `build_computer_map_with_options` routes and filters domains by active profiles.
  - `v2/src/snapshot.rs`: V1 compatibility export (`current-v1.json`) excludes developer projects and runtimes when Developer profile is disabled.
  - `v2/src/obsidian_semantics.rs`: Semantic view rendering takes `enabled_profiles`. Disabled profile views (e.g. AI OS Evidence, Gaming Context, Project dashboards) are omitted or pruned.
  - `v2/src/ipc.rs`: Socket responses enforce active profile filtering.
- **Status**: **Accepted scoped remediation with documented limitations — carry residual provenance, visibility and consumer compatibility work into 03A/03C.** See 02D acceptance record.
- **Verification Evidence**: Expanded canary test in `v2/tests/privacy_e2e.rs` inspecting SQLite persistence, V1/V2 snapshots, IPC responses, and generated markdown content.

### DP-04 — Recursive purge lacks ownership verification
- **Canonical Finding**: File deletion during recursive purge must not rely on heuristic substring checks or filename assumptions. Deletion must be cryptographically backed by manifest hashes.
- **Remediation**:
  - `v2/src/generated_manifest.rs`: Tracks `.statememory-manifest.json` recording SHA-256 digests and write-ahead `pending_sha256` intent under exclusive `.statememory-manifest.lock`, strict root/parent/target symlink rejection (`O_NOFOLLOW`), and fail-closed corrupt manifest handling.
  - `v2/src/generated_cleanup.rs`: `safe_purge_generated_directory` delegates to `safe_purge_generated_root_locked`, verifying disk SHA-256 against manifest before removing any file. Zero filename, directory, text, or YAML frontmatter fallback heuristics remain.
  - Bases (`.base`), Canvases (`.canvas`), and all unmanifested or human-modified files are never deleted or overwritten.
  - Symlinks (including symlinked roots, parents, subdirectories, and dangling target symlinks) are never traversed, followed, or deleted.
- **Status**: **Accepted — conservative manifest ownership and purge safety, including 02D interrupted recovery.** See 02D acceptance record.
- **Verification Evidence**: `v2/tests/manifest_safety.rs` (`verified_generated_files_are_correctly_purged`, `symlinks_parents_roots_and_path_traversal_are_rejected`, `missing_and_corrupt_manifests_behave_safely`).

### DP-05 — Generated cleanup can delete human-authored notes
- **Canonical Finding**: Routine generated detail cleanup and normal reconciliation must not delete human-authored notes or overwrite human-modified files.
- **Remediation**:
  - `v2/src/generated_manifest.rs` (`GeneratedSession`) is the single authoritative ownership-aware writer and cleanup coordinator used by every production renderer (`project_views.rs`, `runtime_views.rs`, `bear_views.rs`, `daily_views.rs`, `setup_history_views.rs`, `system_provenance_views.rs`, `computer_map.rs`, `obsidian_semantics.rs`, `vault_provision.rs`).
  - Removed all independent `atomic_write`/`write_generated`/raw `fs::write` paths and all heuristic cleaners (`is_statememory_owned_markdown`, `is_statememory_owned_semantic_markdown`, `is_sm_target` filename/directory checks, and unmanifested frontmatter fallback).
  - Unmanifested files (including forged `sm_generated: true` frontmatter) and human-modified generated files are strictly preserved with `OwnershipConflict` reporting; unchanged outputs skip redundant disk rewrites (`WriteOutcome::Unchanged`).
- **Status**: **Accepted — preserve human-authored and human-modified files, including ambiguous ownership recovery.** See 02D acceptance record.
- **Verification Evidence**: `v2/tests/manifest_safety.rs` (`human_notes_with_statememory_phrases_and_forged_frontmatter_are_never_purged`, `human_modified_generated_markdown_is_protected_across_renderers_cleanup_and_purge`, `human_authored_core_and_domain_documents_are_preserved_across_all_renderers`, `concurrent_generation_maintains_manifest_and_file_consistency`, `interrupted_publication_recovers_and_cleans_orphaned_temps`, `unchanged_output_skips_unnecessary_disk_rewrites`).

### DP-06 — Insufficient production path isolation
- **Canonical Finding**: Development commands, test suites, and subcommands must strictly prevent accidental access or modification of live production databases, services, or vaults.
- **Remediation**:
  - `v2/src/config.rs`: `assert_dev_isolation` and `is_production_path` detect and reject any execution pointing to `/home/dad/.local/state/logiclab/statememory/statememory.db`, `/run/user/1000/logiclab/statememory/`, or `/home/dad/Knowledge/LogicLab`.
  - Wired into `scan`, `reconcile`, `observe`, `purge`, `restore`, and `vault-init`.
- **Status**: **VERIFIED**
- **Verification Evidence**: Verified by negative path isolation tests and live production daemon inspection.

### DP-07 — Unsafe backup and restore destinations and active-database replacement
- **Canonical Finding**: Database restore must prioritize restoring into a new unused database. In-place replacement must be protected by exclusive maintenance locking, SQLite-consistent rollback backups, WAL checkpointing, directory synchronization, and self-target rejection.
- **Remediation**:
  - `v2/src/doctor.rs`: `restore_database` rejects self-target operations, validates backup integrity and schema version, and requires `--allow-replace` to overwrite existing files.
  - Takes a consistent SQLite rollback backup (`.statememory-rollback-{pid}-{nonce}.db`) before replacing.
  - In-place replacement acquires exclusive maintenance lock (holding both resident and maint locks). Checkpoints WAL sidecars (`PRAGMA wal_checkpoint(TRUNCATE)`) before atomic publication.
  - Calls `file.sync_all()` on restored database and `dir.sync_all()` on parent directory.
- **Status**: **VERIFIED**
- **Verification Evidence**: `v2/src/doctor.rs` unit tests, `v2/tests/lifecycle_e2e.rs` (Step 11).

### DP-08 — Singleton acquisition occurs after persistent mutations
- **Canonical Finding**: Lock acquisition must occur prior to persistent mutations. Maintenance locking must maintain resident inactivity throughout the entire operation without release-and-reacquire races.
- **Remediation**:
  - `v2/src/database_lock.rs`: `acquire_resident_lock` establishes exclusive resident daemon ownership via `{base}.resident.lock` with `0600` permissions.
  - `acquire_maintenance_lock(path, true)` holds BOTH the exclusive resident lock (`{base}.resident.lock`) and the exclusive maintenance lock (`{base}.maint.lock`) for its entire lifecycle, preventing resident daemons from starting while maintenance is underway.
  - `acquire_operation_lock` acquires shared operation lock against `{base}.maint.lock`.
- **Status**: **VERIFIED**
- **Verification Evidence**: `v2/src/database_lock.rs` unit tests for mutual exclusion and concurrency.

### DP-09 — Pause/resume can target incorrect processes or report unacknowledged success
- **Canonical Finding**: Process pause/resume must not rely on arbitrary PID signalling or report fake local success when unacknowledged. Scheduled reconciliation must respect paused state.
- **Remediation**:
  - `v2/src/control_server.rs`: Implemented authenticated Unix domain control socket at `<runtime_dir>/control.sock` (`0600` permissions, `SO_PEERCRED` UID verification, 4 KB message limit).
  - `v2/src/cli.rs`: Removed `local_flag` fallback. `execute_pause` and `execute_resume` return success ONLY upon explicit acknowledgment from the running daemon. Optional `--pid` is validated (>1, !=self, process name check).
  - `execute_reconcile` and resident background loops check paused state and suspend observations while paused.
- **Status**: **VERIFIED**
- **Verification Evidence**: `control_server::tests`, `v2/tests/lifecycle_e2e.rs` (Steps 8 and 9).

### DP-10 — Incomplete Git failure semantics and subprocess bounds
- **Canonical Finding**: Subprocess execution must enforce timeouts, process group termination, output caps, and non-blocking reader joins. Git failures must preserve last-known-good evidence.
- **Remediation**:
  - `v2/src/bounded_process.rs`: `run_bounded` sets process group `libc::setpgid(0, 0)`. Caps stdout/stderr at 64 KB, enforces 4s timeout, and terminates child and process group with `libc::killpg(pid, SIGKILL)` on timeout or overflow.
  - Reader thread joining handles early parent exit with descendant pipe retention by killing the process group at the deadline.
  - `v2/src/collectors/project.rs`: `merge_last_known_good_git` preserves previous Git metadata with `last_known_good_preserved: true` on transient probe failures.
- **Status**: **VERIFIED**
- **Verification Evidence**: `v2/src/bounded_process.rs` unit tests, `v2/src/scan.rs` tests.

### DP-11 — Durable project, repository and worktree identity incomplete
- **Canonical Finding**: Projects and linked git worktrees must have unambiguous durable identities, resolving `.git` file pointers and detached HEAD states.
- **Remediation**:
  - `v2/src/collectors/project.rs`: Resolves `.git` worktree pointers to common git directory, tracks detached HEADs with short commit hashes, and extracts normalized repo identifiers.
- **Status**: **VERIFIED**
- **Verification Evidence**: `tests/test_project_provenance.py`, `v2/src/targeted_observation.rs`.

### DP-12 — Benchmark conclusions contradict measured results
- **Canonical Finding**: Benchmark reporting must eliminate misleading "sub-second at 1000 projects" claims and reflect actual empirical progression.
- **Remediation**:
  - `docs/v2/BENCHMARK_REPORT.md` & `v2/tools/benchmark_scale.py`: Updated with empirical measurements: $N=10$ (~0.75s), $N=100$ (~1.77s), $N=300$ (~4.03s), $N=1000$ (~11.89s).
  - Memory consumption empirically verified steady at ~63 MB RSS across all scales (zero leaks).
- **Status**: **VERIFIED**
- **Verification Evidence**: `v2/tools/benchmark_scale.py` benchmark execution.

### DP-13 — Benchmark does not adequately exercise and qualify the complete V2 pipeline
- **Canonical Finding**: Benchmark suite must exercise full reconciliation, Bases, Canvas, category partitioning, and graph congestion metrics.
- **Remediation**:
  - `v2/tools/benchmark_scale.py` exercises full V2 pipeline including categorized dashboards, Bases generation, and Canvas creation.
  - Reports graph congestion metrics: node count, edge count, density, and maximum hub degree.
- **Status**: **VERIFIED**
- **Verification Evidence**: `docs/v2/BENCHMARK_REPORT.md`, `docs/v2/benchmark_results.json`.

### DP-14 — Graph congestion at scale
- **Canonical Finding**: Graph views must prevent hub degree explosion at scale ($N > 300$).
- **Remediation**:
  - Implemented hub degree capping in `v2/src/obsidian_semantics.rs`: for $N > 30$, dashboard omits full project lists and routes through category hub notes.
  - Empirically proven: max hub degree at $N=1000$ is 190 edges (well below the 300–500 degradation cliff), whereas naive model reaches 1,015 edges.
  - Defined explicit 3-tier operational scale envelopes (Tier 1 $\le 300$, Tier 2 $300\dots 1000$, Tier 3 $> 1000$).
- **Status**: **VERIFIED**
- **Verification Evidence**: `v2/tools/benchmark_scale.py`, `docs/v2/BENCHMARK_REPORT.md`.

### DP-15 — Vault provisioning and ownership gaps
- **Canonical Finding**: Automated vault provisioning must place user folders outside generated directories, support headless mode, and never overwrite human notes.
- **Remediation**:
  - `v2/src/vault_provision.rs`: `provision_vault` configures `Notes/` and `Attachments/` at vault root outside `Generated/`.
  - Supports `--no-obsidian` mode for non-Obsidian markdown viewers.
  - Provisions `.statememory-manifest.json` and checks file existence before writing.
  - Demo vault generation creates clean reference environment (`demo_vault/`).
- **Status**: **VERIFIED**
- **Verification Evidence**: `statememoryd vault-verify --generated-root demo_vault/Generated` (clean status, 52 files, 248 links, 0 errors).

### DP-16 — Complete lifecycle acceptance not demonstrated
- **Canonical Finding**: Operational lifecycle must be qualified through verifiable automated tests exercising all phases from install to recovery.
- **Remediation**:
  - `v2/tests/lifecycle_e2e.rs`: Dedicated 17-step lifecycle qualification suite exercising install, consent, profile configuration, observation, vault provisioning, resident daemon, reconcile, pause, resume, backup, restore, schema upgrade, daemon restart, data-preserving uninstall, reinstall, purge protection, and production isolation.
- **Status**: **VERIFIED**
- **Verification Evidence**: `cargo test --test lifecycle_e2e` (1 passed, 0 failed).

### DP-17 — Actual Obsidian visual acceptance pending
- **Canonical Finding**: Visual ergonomics, graph aesthetics, Canvas usability, and Base views require human owner inspection in Obsidian.
- **Remediation**:
  - Created `demo_vault/` inside repo root with representative project dashboards, native Bases, visual Canvas, and human note coexistence.
  - Authored `docs/v2/VISUAL_ACCEPTANCE_INSTRUCTIONS.md` guiding owner inspection.
  - Status is strictly declared as `OWNER_ACCEPTANCE_REQUIRED` until human sign-off.
- **Status**: **OWNER_ACCEPTANCE_REQUIRED**
- **Verification Evidence**: Ready for owner visual evaluation in Obsidian.
