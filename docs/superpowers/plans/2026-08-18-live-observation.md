# StateMemory Live Observation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add privacy-bounded live project/runtime observation, meaningful-change persistence, generated Obsidian views, and a `scan` CLI command.

**Architecture:** Collectors return plain dictionaries and never write state. `record_observation()` owns comparison and event persistence using a schema-v2 `observed_states` table. `run_scan()` composes collectors, persistence, and generated renderers while supporting a no-write dry-run path.

**Tech Stack:** Python 3 standard library, SQLite, Git CLI metadata commands, Markdown.

**Spec:** `docs/superpowers/specs/2026-08-18-live-observation.md`

## Global Constraints

- Observation-only: no package, service, Git, filesystem-organization, or configuration mutation.
- No third-party Python dependencies.
- Do not read arbitrary project source/document contents.
- Do not persist Git status filenames; only dirty/clean state.
- Automatically written files must stay under configured `Generated/`.
- Unchanged scans create no history event.

---

### Task 1: Schema-v2 current observed state

**Files:**
- Modify: `src/statememory/database.py`
- Test: `tests/test_live_observation.py`

**Interfaces:**
- Produces: `get_observed_state(...)` and `put_observed_state(...)`.

- [x] Write a migration test that constructs a schema-v1 database with one existing event, runs `initialize_database()`, then asserts schema version 2, preserved event count, and an `observed_states` table.
- [x] Run the test and verify it fails before schema-v2 support exists.
- [x] Add `observed_states(state_type, subject, observed_at, state_json, state_hash)` with primary key `(state_type, subject)` and update schema version without rewriting events.
- [x] Run the migration test and verify it passes.

### Task 2: Project and runtime collectors

**Files:**
- Create: `src/statememory/project_scan.py`
- Create: `src/statememory/runtime_scan.py`
- Test: `tests/test_live_observation.py`

**Interfaces:**
- Produces: `scan_projects(projects_root)`.
- Produces: `RuntimeSpec` and `scan_runtimes(...)`.

- [x] Write a temp Git-repository test that asserts branch/HEAD/dirty metadata, Python manifest detection, sanitized HTTPS remote, and absence of changed filenames from stored state.
- [x] Write a temp executable test that asserts logical runtime name, path, real path, version output, and scope.
- [x] Run both tests and verify the collectors are missing.
- [x] Implement fixed-argument Git metadata commands and filename-only manifest detection.
- [x] Implement PATH-instance runtime discovery and safe version commands for fixed runtime specs.
- [x] Run both tests and verify they pass.

### Task 3: Meaningful-change recorder

**Files:**
- Create: `src/statememory/observer.py`
- Test: `tests/test_live_observation.py`

**Interfaces:**
- Produces: `ObservationResult` and `record_observation(...)`.

- [x] Write a test that records one new project state, repeats the exact state, then records a new HEAD commit.
- [x] Verify the missing implementation fails.
- [x] Compare current state dictionaries, write an observed event only for new/changed state, and update `observed_states` only after a meaningful change.
- [x] Verify exactly two history events exist and the repeated scan creates none.

### Task 4: Generated views and scan orchestration

**Files:**
- Create: `src/statememory/renderers.py`
- Create: `src/statememory/scanner.py`
- Test: `tests/test_render_and_scan.py`

**Interfaces:**
- Produces: `render_generated_views(...)`.
- Produces: `ScanResult` and `run_scan(...)`.

- [x] Write an end-to-end temp-directory test with one project and one runtime, run twice, assert first scan records two changes and second records zero.
- [x] Assert only the two approved generated Markdown paths are written.
- [x] Write a dry-run test asserting no database and no generated directory are created.
- [x] Implement orchestration and atomic generated-file writes.
- [x] Verify both tests pass.

### Task 5: CLI integration and regression verification

**Files:**
- Modify: `src/statememory/cli.py`
- Modify: `README.md`
- Test: existing CLI tests plus live-observation tests

**Interfaces:**
- Produces: `python3 -m statememory.cli scan [--dry-run]`.

- [x] Add config-aware `scan` arguments for database, projects root, generated root, observed timestamp, and dry-run.
- [x] Keep `reconstruct-apt` and `history --summary` behavior intact.
- [x] Verify local regression coverage for existing reconstruction/history commands and the new scan dry-run command.
- [x] Run all live-observation tests plus Python bytecode compilation before pushing.
