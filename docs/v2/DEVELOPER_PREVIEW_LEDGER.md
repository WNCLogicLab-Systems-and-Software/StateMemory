# StateMemory Developer Preview Engineering Ledger

**Organization**: WNC LogicLab Systems Intelligence  
**Branch**: `develop/developer-preview`  
**Base Revision**: `48794435975139a02b562ebc324f2f649df75bfd`  
**Worktree**: `/home/dad/Projects/logiclab-statememory-dev`  
**Date Initiated**: 2026-11-26  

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

## 3. Baseline Qualification

- **Branch**: `develop/developer-preview` tracking `origin/main` at `4879443`
- `cargo test --manifest-path v2/Cargo.toml --locked`: **PASS=272, FAIL=0, IGNORE=0** (1.41s)
- `cargo fmt --manifest-path v2/Cargo.toml -- --check`: **PASS**
- `cargo clippy --manifest-path v2/Cargo.toml --locked --all-targets -- -D warnings`: **PASS (0 warnings)**

---

## 4. Engineering Findings & Roadmap

| Finding | Description | Status |
| :--- | :--- | :--- |
| **SM-01** | Non-atomic observation persistence in `observation.rs` and `v2_observation.rs` | Queued (M1) |
| **SM-02** | Git probe failure collapsing into clean/empty in `collectors/project.rs` | Queued (M1) |
| **SM-03** | Project & worktree identity; scope containment & symlink safety | Queued (M1) |
| **SM-04** | Separation of observed change, verification, and attempt freshness | Queued (M1) |
| **SM-05** | Duplication & maintainability between V1 and V2 collectors | Queued (M1/M2) |
| **SM-06** | Configuration portability, XDG conventions, operational profiles | Queued (M1/M2) |
| **SM-07** | Graphics donor branch render-node attribution & multi-GPU safety | Queued (M5) |
| **SM-08** | Computer Map scalability, pagination, and bounded AI query surface | Queued (M4) |

---

## 5. Milestone Execution Log

### M0: Baseline, Preservation and Repository Audit
- Isolated development branch and worktree initialized.
- Read-only inspection of live production installation completed.
- Production protection verified and guaranteed.
- SQLite-consistent backup created and restoration verified.
- Exact-head baseline qualified (`PASS=272, FAIL=0`).
- Implementation plan and engineering ledger established.
