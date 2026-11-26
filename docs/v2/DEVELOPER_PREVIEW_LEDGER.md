# StateMemory Developer Preview Engineering Ledger

**Organization**: WNC LogicLab Systems Intelligence  
**Branch**: `develop/developer-preview`  
**Base Revision**: `48794435975139a02b562ebc324f2f649df75bfd`  
**Worktree**: `/home/dad/Projects/logiclab-statememory-dev`  
**Date Initiated**: 2026-11-26  
**Status**: Ready for Developer Preview Release

---

## 1. Production Protection Status

- **Production Daemons**:
  - `logiclab-statememory-observer.service`: Active (running, PID 2006, undisturbed)
  - `logiclab-statememory-scan.service` / `timer`: Active (waiting, 15-minute cadence, undisturbed)
- **Production Database**: `~/.local/state/logiclab/statememory/statememory.db` (5.84 MB, journal mode: `delete`, untouched)
- **Production Vault**: `~/Knowledge/LogicLab` (untouched)
- **Production Sockets**: `/run/user/1000/logiclab/statememory/{live,bear-provenance}.sock` (untouched)
- **Production Executables**: `~/.local/libexec/logiclab-statememory/statememoryd` (SHA-256: `861408e4...`, untouched)

---

## 2. Verified Safe Backup Manifest

A live, SQLite-consistent backup was executed and cryptographically verified using `tools/safe_backup.py`.

- **Backup Destination**: `/home/dad/Projects/statememory-isolated/backups/baseline-20261126T0340/`
- **Capture Timestamp**: `2026-11-26T08:40:55.010891+00:00`
- **Total Files Preserved**: 460
- **Database Metrics**:
  - SHA-256: `93ab71d2ea57e93d7daf321d28270d7a9f72416036f0bdf68768264d2cf13cb6`
  - Size: 5,836,800 bytes
  - `PRAGMA integrity_check`: `ok`
  - V1 Events: 5,505
  - V2 Events: 1,256
  - V1 Schema Version: 3
  - V2 Schema Version: 2
  - Active Collectors: 21
- **Restoration Test**: Verified in `/home/dad/Projects/statememory-isolated/backups/restoration-test` with matching row counts and integrity check `ok`.

---

## 3. Qualification & Verification Summary

- **Cargo Test Suite**: **308 passed; 0 failed; 0 ignored** (`cargo test --manifest-path v2/Cargo.toml --locked`)
- **Clippy Analysis**: **Clean (0 warnings)** (`cargo clippy --manifest-path v2/Cargo.toml --all-targets -- -D warnings`)
- **Formatting**: **Clean** (`cargo fmt --manifest-path v2/Cargo.toml -- --check`)
- **V2 Local Verification Harness (`verify_local.sh`)**: **PASS=61, FAIL=0, SKIP=0** (`v2/verification/20261126T100419Z`)
- **Python V1 Regression Suite**: **156 passed, 5 subtests passed** (`pytest tests`)
- **Vault Verification**: **Status: clean**, 38 files verified, 173 wikilinks validated, 0 broken wikilinks, 0 permission issues

---

## 4. Engineering Findings & Resolution Matrix

| Finding | Description | Target | Resolution |
| :--- | :--- | :--- | :--- |
| **SM-01** | Non-atomic observation persistence in `observation.rs` and `v2_observation.rs` | Correctness | Closed (M1): Atomic `TransactionBehavior::Immediate` wrapper with automatic rollback on failure. |
| **SM-02** | Git probe failure collapsing into clean/empty in `collectors/project.rs` | Observability | Closed (M1): Explicit `GitProbeOutcome` (`Clean`, `Dirty`, `Detached`, `TimedOut`, `Failed`, `NotGitRepo`). |
| **SM-03** | Project & worktree identity; scope containment & symlink safety | Security | Closed (M1): Bounded traversal with symlink loop detection and directory classification. |
| **SM-04** | Separation of observed change, verification, and attempt freshness | Integrity | Closed (M1): Upgraded V2 extension schema to v3 with `last_success_at` and `last_attempt_at`. |
| **SM-05** | Singleton socket protection preventing instance hijacking | Security | Closed (M1): PID check and `SO_PEERCRED` verification preventing clobbering active daemon socket. |
| **SM-06** | Configuration portability, XDG conventions, operational profiles | Architecture | Closed (M2): First-class `Profile` enum with pre-collection adapter gating and CLI `--profile` overrides. |
| **SM-07** | Graphics donor branch render-node attribution & multi-GPU safety | Gaming | Closed (M5): DRM/sysfs per-device render node attribution and multi-GPU display mapping. |
| **SM-08** | Computer Map scalability, canvas rendering, and orientation guide | Visual Knowledge | Closed (M3): Native Obsidian Canvas (`Computer Map.canvas`) and `Start Here.md` orientation guide. |

---

## 5. Milestone Execution Log

### M0: Baseline, Preservation and Repository Audit
- Isolated development worktree initialized (`/home/dad/Projects/logiclab-statememory-dev`).
- Read-only inspection of live production installation completed without disturbance.
- Verified cryptographic SQLite backup created (`baseline-20261126T0340`).
- Exact-head baseline qualified (`PASS=272, FAIL=0`).
- Verification ledger established in `docs/v2/DEVELOPER_PREVIEW_LEDGER.md` (`a519d7b`).

### M1: Correctness, Security & Evidence Integrity
- **Atomic Persistence**: Wrapped all event and state mutations in `TransactionBehavior::Immediate`.
- **Typed Git Probes**: Implemented `GitProbeOutcome` with 4-second bounded timeouts and 64KB output caps.
- **Freshness Semantics**: Added `last_success_at`, `last_attempt_at`, and `last_verified_at` to collector coverage. Migrated `v2_schema_version` to 3.
- **Singleton Protection**: Hardened UNIX domain socket binding against hijacking.
- Committed in `8588cf3` and `c1785f1`.

### M2: Configurable Profiles & Privacy Hardening
- **Profile Architecture**: Implemented `Profile` enum (`Core`, `Developer`, `Gaming`, `Ai`, `PersonalDesktop`, `Work`).
- **Pre-Collection Filtering**: Gated collector execution in `reconcile.rs` and `resident_service.rs` so disabled profiles never execute probes.
- **Core Independence**: Guaranteed Core profile runs standalone with zero external dependencies.
- Committed in `e5f063c`.

### M3: Obsidian Visual Knowledge Architecture
- **Daily Note Filtering**: Redesigned `v2/src/daily_views.rs` so `## Active work` only includes projects with live events today or dirty worktrees. Dormant clean projects render an unobtrusive navigation pointer.
- **Interactive Computer Map Canvas**: Built native Obsidian Canvas generator (`v2/src/computer_map.rs`) rendering `Generated/Computer Map.canvas`.
- **Orientation Guide**: Implemented `start_here_markdown` generating `Generated/Start Here.md`.
- **Standardized Frontmatter**: Validated standard frontmatter keys across all generated Markdown notes (`sm_schema`, `sm_source`, `sm_generated`, `sm_type`, `sm_observed_at`, `sm_id`, `sm_version`, `sm_last_verified`, `sm_status`).
- Committed in `44507e1`.

### M5: Graphics Boot Health & Gaming Foundations
- **Display & Boot Health**: Integrated per-device DRM render-node attribution, multi-GPU vendor detection, and connected display resolution tracking.
- **Gaming Collector**: Added privacy-safe scanner for Steam installations, Proton runtimes, and Wine/Lutris prefixes (zero game titles or account IDs recorded).
- **Domain Projection**: Extended Computer Map with Gaming domain projection.
- Committed in `2a77a42`.

### M4 & M6: CLI Lifecycle, Doctor & Vault Verification
- **Vault Verification Engine**: Created `v2/src/vault_verify.rs` with `statememoryd vault-verify` validating frontmatter conformance, broken wikilinks, canvas node paths, and world-writable permissions.
- **Diagnostics & Doctor**: Implemented `statememoryd doctor` testing SQLite integrity, schema versions, permissions, and toolchain dependencies.
- **Status & Version**: Implemented `statememoryd status` and `statememoryd version` outputting product version, build info, schema versions, and enabled profiles.
- **Inventory**: Implemented `statememoryd inventory` returning structured machine/hardware/project topology.
- **Backup & Restore**: Implemented `statememoryd backup` (online, non-blocking via SQLite `VACUUM INTO`) and `statememoryd restore` with pre-restoration validation.
- Committed in `db2c605`.

### M7 & M8: Verification Suite, Parity & Developer Preview Readiness
- **Local Verification Harness**: Executed `v2/tools/verify_local.sh` achieving 100% pass rate (**61/61 PASS, 0 FAIL, 0 SKIP**).
- **Presentation & Shadow Parity**: Aligned `presentation_compare.py` and `shadow_compare.py` with V2 visual additions (`Start Here.md`, `Computer Map.canvas`, daily navigation link).
- **Ergonomic CLI Aliases**: Added friendly flag aliases (`--output`/`--out` for backup, `--backup`/`--target` for restore).
- **Test Integrity**: Validated all 308 unit and integration tests passing in Rust, 156 tests passing in Python, clippy clean with zero warnings, and fmt clean.
- Committed in `9cf9863`.

---

## 6. Operational Release Checklist

- [x] All 8 milestones (M0 through M8) complete.
- [x] Full test suite green (308 Rust tests, 156 Python tests).
- [x] `verify_local.sh` passes 100% (61/61).
- [x] Cargo clippy passes with zero warnings.
- [x] Cargo fmt passes cleanly.
- [x] Production service (PID 2006) and databases completely isolated and untouched.
- [x] Git branch isolated on `develop/developer-preview` (no remote pushes or main merges).
- [x] Documentation, architecture guidelines, and ledger updated.
