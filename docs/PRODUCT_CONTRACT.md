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
| **Missing file** | Safe atomic creation via confined temp file + `sync_all` + write-ahead `pending_sha256` + `rename` + directory sync. |
| **Manifest-owned & unmodified** (`disk_sha256 == manifest.sha256`) | Regeneration permitted; if rendered output is unchanged (or owned frontmatter body is unchanged in stage-1 renderers), skip disk rewrite (`WriteOutcome::Unchanged`). |
| **Human-modified generated file** (`disk_sha256 != manifest.sha256`) | **Preserve** file untouched across reconciliation, semantic annotation, cleanup, and purge; report `ConflictKind::HumanModifiedGeneratedFile`. |
| **Unmanifested existing file** (not in `.statememory-manifest.json`, regardless of filename, directory, text, or YAML frontmatter) | **Preserve** file untouched; report `ConflictKind::UnmanifestedExistingFile`. |
| **Human-authored file** (`Dashboard.md`, `Start Here.md`, `Projects.base`, `Computer Map.canvas`, project/runtime/BEAR notes, or files outside `Generated/`) | **Preserve** untouched. |
| **Missing manifest** | Missing files may be created cleanly; any pre-existing files on disk are treated as unmanifested and preserved. |
| **Corrupt or symlinked manifest** | **Fail closed** (`GeneratedError::CorruptManifest` / `SymlinkEscape`); perform zero writes, zero deletions, and zero manifest overwrites. |
| **Unsafe path or symlink escape** (`..`, outside root, symlinked root/parent/subdir, live or dangling symlink target, reserved manifest/lock/temp names) | **Reject immediately** (`UnsafePath` / `SymlinkEscape`) using component-wise `symlink_metadata`, `O_NOFOLLOW`, and canonical prefix checks. |

### 2.2 Concurrency, Containment, and Crash Consistency

- **Serialization**: Every generation/cleanup session acquires an exclusive `flock(LOCK_EX)` on `.statememory-manifest.lock` with inode verification.
- **No-Heuristic Rule**: Ownership is never inferred from filenames (`Dashboard.md`, `Start Here.md`, `Computer Map.canvas`), directories (`Views/`, `Projects/`, `Systems/`, `Daily/`, `Provenance/`), body callouts/headings, or YAML frontmatter markers (`sm_generated: true`).
- **Crash Recovery**: Before renaming staged temporary files, `GeneratedSession::flush` records `pending_sha256` in `.statememory-manifest.json` and syncs. On next session open, orphaned `.statememory-tmp-*` files are swept and `pending_sha256` entries are reconciled against on-disk SHA-256 digests (`pending` landed -> promote; `old` intact -> clear pending; third hash -> preserve human edit).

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
