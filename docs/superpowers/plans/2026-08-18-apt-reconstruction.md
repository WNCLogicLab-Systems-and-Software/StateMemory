# APT History Reconstruction Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reconstruct meaningful Kubuntu package-management history from APT logs and import it idempotently into StateMemory.

**Architecture:** Keep acquisition, parsing, and persistence separate. `apt_history.py` converts APT text into normalized event dictionaries; `apt_logs.py` reads explicitly supplied plain/gzip files; `importer.py` applies time filtering and durable idempotent persistence; `cli.py` exposes dry-run/import without performing package-management actions.

**Tech Stack:** Python standard library, SQLite, unittest.

**Spec:** `docs/superpowers/specs/2026-08-18-apt-reconstruction.md`

## Global Constraints

- Observation only; no package-management or system configuration writes.
- Python standard library only.
- APT files are read only when explicitly supplied.
- Reconstructed events preserve source, observation type, and confidence.
- Repeated imports must not duplicate the same event.

---

### Task 1: Parse APT package actions

**Files:**
- Create: `src/statememory/apt_history.py`
- Modify: `tests/test_apt_history.py`

**Interfaces:**
- Produces: `parse_apt_history(log_text: str, *, utc_offset: str) -> list[dict[str, Any]]`

- [ ] Add tests for install, multi-package upgrade, remove/purge, and multiple transactions.
- [ ] Run the tests and verify the missing/unsupported behavior fails.
- [ ] Implement transaction splitting, timestamp normalization, and package-action parsing.
- [ ] Run the full suite and verify all parser tests pass.

### Task 2: Make event persistence idempotent

**Files:**
- Modify: `src/statememory/database.py`
- Modify: `tests/test_database.py`
- Modify: `tests/test_events.py`

**Interfaces:**
- Produces: `make_event_key(...) -> str`
- Extends: `record_event(..., event_key: str | None = None) -> int`

- [ ] Add a failing test showing two identical event writes result in one row and the same ID.
- [ ] Add a unique `event_key` column to the initial v1 event schema.
- [ ] Generate deterministic SHA-256 keys from normalized meaningful event fields and return existing IDs on duplicates.
- [ ] Run the full suite.

### Task 3: Read rotated APT logs and import candidates

**Files:**
- Create: `src/statememory/apt_logs.py`
- Create: `src/statememory/importer.py`
- Create: `tests/test_importer.py`

**Interfaces:**
- Produces: `read_apt_history_files(paths: Iterable[Path]) -> str`
- Produces: `import_event_candidates(database_path: Path, events: Iterable[dict[str, Any]], *, recorded_at: str, history_start: str | None = None) -> ImportResult`

- [ ] Add tests for plain + gzip log reading, history-start filtering, and idempotent repeated imports.
- [ ] Verify tests fail before implementation.
- [ ] Implement standard-library file acquisition and importer behavior.
- [ ] Run the full suite.

### Task 4: Add a bounded reconstruction CLI

**Files:**
- Create: `src/statememory/cli.py`
- Create: `tests/test_cli.py`
- Modify: `README.md`

**Interfaces:**
- Produces: `main(argv: list[str] | None = None) -> int`
- Command: `reconstruct-apt --database PATH --apt-log PATH [--apt-log PATH ...] --utc-offset OFFSET [--history-start ISO] [--recorded-at ISO] [--dry-run]`

- [ ] Add tests that dry-run parses without creating a database and import mode creates an idempotent database history.
- [ ] Verify tests fail before implementation.
- [ ] Implement CLI argument parsing and summary output.
- [ ] Document the command and observation-only behavior.
- [ ] Run the full suite and `git diff --check`.
