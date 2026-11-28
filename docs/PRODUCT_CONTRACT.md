# StateMemory — Product Contract

## 1. Product Direction

StateMemory is an independent, local-first computer diagnostics, development intelligence, and visual knowledge application developed by **WNC LogicLab Systems Intelligence**.

Core preserved components:

- **Rust Engine (`v2/`)**: Pure-Rust, zero-network daemon and CLI (`statememoryd`) handling resident observation (`observe`), periodic reconciliation (`reconcile`), lifecycle diagnostics, and view publication.
- **Canonical SQLite Evidence**: Durable local SQLite storage (`statememory.db`) preserving V1 compatibility (`events`, `observed_states`, `collector_coverage`) and normalized V2 evidence (`v2_*` tables).
- **Frozen Python Compatibility Reference (`src/statememory/`, `tests/`)**: Maintained strictly as an automated parity and regression oracle; not live service code.
- **Configurable Observation Profiles**: First-class profile gating (`core`, `personal-desktop`, `developer`, `gaming`, `ai`) with Core-only default, zero-collection `[]` support, fail-closed validation, and first-run consent gating.
- **Automated Visual Knowledge**: Human-readable and AI-readable Markdown notes, native Obsidian Bases (`.base`), and interactive Obsidian Canvas (`Computer Map.canvas`).
- **Developer & Gaming Foundations**: Git/worktree/toolchain/descriptor provenance, known-good checkpoints, diagnostic incident correlation (`causation: not-inferred`), DRM/display health, and Steam/Proton/Wine inventory without personal data.
- **Optional BEAR & AI Integration**: Curated BEAR provenance ingestion/presentation and local-AI/Ollama evidence remain strictly optional; AI and Obsidian are optional consumers.

**Authority Boundary**: StateMemory observes, correlates, and presents bounded evidence. It never acquires autonomous system execution, package management, or repair authority.

---

## 2. Authoritative Generated-File Ownership & Data Preservation Contract

All generated vault files under `Generated/` are disposable projections backed exclusively by `.statememory-manifest.json` (`manifest_version: 1`) via `v2/src/generated_manifest.rs` (`GeneratedSession`) and `v2/src/generated_cleanup.rs`.

### 2.1 Mandatory Behavior Matrix

| Condition on Target Path | Required Behavior |
| --- | --- |
| **Missing file** | Safe atomic creation via confined manifest-registered temporary file + `sync_all` + write-ahead `pending_sha256` & `uncommitted_create` journal + race-safe `renameat2(RENAME_NOREPLACE)` / hard-link no-replace publication + directory sync. |
| **Manifest-owned & unmodified** (`disk_sha256 == manifest.sha256`) | Regeneration permitted; immediately before replacement `GeneratedSession::flush` revalidates target containment and on-disk SHA-256 against the pre-stage digest. If rendered output is unchanged (or owned frontmatter body is unchanged in stage-1 renderers), skip disk rewrite (`WriteOutcome::Unchanged`). |
| **Human-modified generated file** (`disk_sha256 != manifest.sha256`, at stage or publication time) | **Preserve** file untouched across reconciliation, semantic annotation, cleanup, and purge; report `ConflictKind::HumanModifiedGeneratedFile`. |
| **Unmanifested existing file** (not in `.statememory-manifest.json`, including newly created files appearing before publication, regardless of filename, directory, text, or YAML frontmatter) | **Preserve** file untouched; report `ConflictKind::UnmanifestedExistingFile`. |
| **Human-authored file** (`Dashboard.md`, `Start Here.md`, `Projects.base`, `Computer Map.canvas`, project/runtime/BEAR notes, or files outside `Generated/`) | **Preserve** untouched. |
| **Missing manifest** | Missing files may be created cleanly (no-replace); any pre-existing files or unknown `.statememory-tmp-*` files on disk are treated as unmanifested and preserved. |
| **Corrupt or symlinked manifest** | **Fail closed** (`GeneratedError::CorruptManifest` / `SymlinkEscape`) **before** performing any recovery mutations, temporary-file cleanup, writes, or deletions. |
| **Unsafe path or symlink escape** (`..`, outside root, symlinked root/parent/subdir, live or dangling symlink target, reserved manifest/lock/temp names) | **Reject immediately** (`UnsafePath` / `SymlinkEscape`) using component-wise `symlink_metadata`, `O_NOFOLLOW`, and canonical prefix checks. |

### 2.2 Concurrency, Containment, and Crash Consistency

- **Serialization & Stable Lock Identity**: Every generation, session recovery, and cleanup/purge session acquires an exclusive `flock(LOCK_EX)` on `.statememory-manifest.lock` with `(dev, ino)` verification. `safe_purge_generated_directory` retains the managed `Generated/` directory and `.statememory-manifest.lock` intact rather than unlinking the lockfile, preventing lock-inode split-brain under concurrent purge and generation.
- **No-Heuristic Rule**: Ownership is never inferred from filenames (`Dashboard.md`, `Start Here.md`, `Computer Map.canvas`), directories (`Views/`, `Projects/`, `Systems/`, `Daily/`, `Provenance/`), body callouts/headings, or YAML frontmatter markers (`sm_generated: true`). Foreign files whose names happen to match `.statememory-tmp-*` are never deleted.
- **Publication-Time Revalidation, Descriptor-Relative Confinement & Multi-Factor Temp Ownership**:
  1. `GeneratedSession::stage_file` validates paths and buffers payloads without leaving untracked temporary files on disk.
  2. On Unix, temporary creation, identity revalidation, no-replace publication, replacement rename, directory sync, and recovery unlinking execute descriptor-relatively via `ConfinedDir` (`openat`, `mkdirat`, `fstatat(AT_SYMLINK_NOFOLLOW)`, `openat(..., O_CREAT | O_EXCL | O_NOFOLLOW)`, `renameat2(RENAME_NOREPLACE)`, `renameat`, `unlinkat`, and `O_PATH | O_DIRECTORY | O_NOFOLLOW` anchored `(dev, ino)` dirfd verification).
  3. In Phase 1 of `GeneratedSession::flush`, `.statememory-manifest.json` records `pending_sha256`, `uncommitted_create`, and a `StagedTempPhase::Proposed` temp entry (`staging_nonce`, `expected_size`, `parent_dev`, `parent_ino`). In Phase 2, exclusively created temp files transition to `StagedTempPhase::Synced` with recorded `(dev, ino, observed_size, created_ctime)` ownership proof before Phase 3 publication; failed exclusive creation never unlinks a colliding file (`ExclusiveCreationState::NotCreated`).
  4. Immediately before each publication, `GeneratedSession::flush` revalidates parent `(dev, ino)` and temp `(dev, ino)` identity: previously absent targets publish via atomic no-replace (`renameat2(..., RENAME_NOREPLACE)` / `linkat` fallback) so newly created human files cannot be clobbered, while previously owned targets re-verify `disk_sha256 == previous_sha256` on the opened target fd before `renameat` and preserve intervening human edits.
  5. On next `GeneratedSession::open` (after strict manifest validation), registered temporary files are deleted ONLY when multi-factor ownership evidence matches (including `Created`-phase bounded partial proof or `Synced`-phase nonce + `(dev, ino)` + `(parent_dev, parent_ino)` + `expected_sha256`); interrupted `Proposed`-phase artifacts, content mismatches, and externally replaced inodes are preserved under `preserved_temp_artifacts`, logged locally with non-destructive inspection guidance, and surfaced as `ConflictKind::AmbiguousStagedTempFile`.
- **Propagated Durability Errors**: Directory synchronization (`ConfinedDir::sync` / `sync_dir`) propagates all open and fsync failures as `GeneratedError::Io` so callers never receive a false durable-publication success while keeping `.statememory-manifest.json` recoverable.
- **Residual Limitations (External Editors & Hostile Concurrent Mutators)**:
  - For previously absent targets, `renameat2(RENAME_NOREPLACE)` / `linkat` is atomic at the kernel level. For *previously manifest-owned* targets, POSIX offers no kernel syscall to atomically compare existing file contents and overwrite; `GeneratedSession::flush` narrows the window via descriptor-relative fd read and SHA-256 verification immediately before `renameat`, but a non-cooperating external process that ignores `.statememory-manifest.lock` and mutates a generated file between that digest check and `renameat` (or holds an open write descriptor across replacement) cannot be prevented at user space. Human notes should live outside `Generated/` (e.g., `Notes/`).
  - Descriptor-relative `(dev, ino)` anchoring prevents following substituted symlink parents and detects replaced temp inodes, but under an unconstrained hostile process actively mutating the same directory concurrently with same-UID write access, kernel-level atomic `renameat` over an already-owned pathname remains subject to TOCTOU outside `flock`.

### 2.3 Deliberate Legacy Adoption Strategy

StateMemory **never** automatically adopts legacy unmanifested files (even if they resemble prior StateMemory output). If an operator upgrades a legacy vault whose `Generated/` tree predates `.statememory-manifest.json`:

1. Inspect `Generated/` manually and move any human-edited notes into `Notes/` (outside `Generated/`).
2. Archive or move the unmanifested legacy `Generated/` directory aside (e.g., `mv Generated Generated.legacy-<date>`).
3. Run `statememoryd vault-init` and `statememoryd reconcile` to regenerate a clean, manifest-backed `Generated/` tree from durable SQLite evidence.

---

## 3. Documented Conflict: Python V1 Parity vs. Human Document Preservation

Python V1 (`src/statememory/renderers.py`, `src/statememory/bear_views.py`, `src/statememory/generated_cleanup.py`) did not maintain a cryptographic ownership manifest:

- Python V1 unconditionally overwrote target paths (`Dashboard.md`, `Projects/Dashboard.md`, `Projects/Details/*.md`, `Systems/Runtimes/*.md`, `Daily/*.md`, BEAR views) on every scan.
- Python V1 `prune_generated_detail_views` unlinked **every** `*.md` file in `Projects/Details/` and `Systems/Runtimes/` not in the current expected list—including human-authored notes.

**Approved Resolution**:

- Rust V2 **intentionally diverges** from Python V1 whenever a target path or stale-directory file is unmanifested or human-modified: human document preservation strictly overrides V1 overwrite/unlink behavior.
- On clean synthetic workspaces generated solely by StateMemory (`v2/tools/presentation_compare.py`, `v2/tools/shadow_compare.py`), Rust V2 preserves full normalized presentation parity with Python V1.
