# StateMemory System Provenance v0.1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn StateMemory into a privacy-bounded system-provenance ledger that inventories system, user-managed, and project-local runtimes; fingerprints approved project environment descriptors; records trustworthy lifecycle removals; and renders correct clickable Obsidian views.

**Architecture:** Preserve the existing schema-v2 `events` + `observed_states` model. Independent read-only collectors return bounded coverage results; scanner orchestration reconciles those results into stable runtime/project identities, persists only meaningful changes, emits removals only from complete authoritative collectors, and renders all generated Markdown through shared Obsidian-link rules.

**Tech Stack:** Python 3.14 standard library, `unittest`, SQLite, fixed-argument subprocess calls, Git CLI metadata, Markdown/Obsidian wikilinks, user-level systemd.

**Spec:** `docs/superpowers/specs/2026-08-18-system-provenance-v0.1-design.md`

## Global Constraints

- Observation only: never install, update, remove, activate, repair, clean, move, or reconfigure runtimes, projects, packages, services, or repositories.
- Preserve existing schema-v2 history; no destructive reset.
- Never source `.bashrc`, `.profile`, `nvm.sh`, or any interactive/login shell for discovery.
- Never read/persist shell history, browser history, clipboard, messages, secrets, tokens, arbitrary source/document contents, or credential-bearing URLs.
- Project descriptor handling is allowlist-only: store relative filename, size, SHA-256, project association, and explicitly supported runtime requirement fields.
- Incomplete collectors never generate removal events for their namespace.
- `active_on_path` is presentation context and must not generate runtime lifecycle events by itself.
- All generated writes remain beneath configured `generated_root`.
- Inside Markdown tables use `[[target\|label]]`; outside tables use `[[target|label]]`.
- No third-party Python package is introduced.
- Every production change follows RED → GREEN TDD using the standard-library `unittest` suite.

---

### Task 1: One correct Obsidian wikilink implementation

**Files:**
- Create: `src/statememory/obsidian.py`
- Modify: `src/statememory/renderers.py`
- Modify: `src/statememory/project_metadata_views.py`
- Modify: `tests/test_obsidian_navigation.py`
- Modify: `tests/test_project_metadata_views.py`
- Create: `tests/test_generated_markdown_safety.py`

**Interfaces:**
- Produces: `wikilink(target: str, label: str | None = None, *, table: bool = False) -> str`.

- [ ] **Step 1: Write failing formatter and rendered-table tests.**

```python
import unittest

from statememory.obsidian import wikilink


class WikilinkTests(unittest.TestCase):
    def test_alias_separator_is_escaped_only_in_tables(self):
        self.assertEqual(
            wikilink("Generated/Daily/Today", "Today"),
            "[[Generated/Daily/Today|Today]]",
        )
        self.assertEqual(
            wikilink("Generated/Daily/Today", "Today", table=True),
            "[[Generated/Daily/Today\\|Today]]",
        )
```

Update workstation assertions to require `[[Generated/Systems/Runtimes/python3\|python3]]` and reject the unescaped table form. Add a safety test that renders StateMemory-generated pages and rejects an unescaped aliased wikilink on any Markdown table row.

- [ ] **Step 2: Verify RED.**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_obsidian_navigation \
  tests.test_project_metadata_views \
  tests.test_generated_markdown_safety -v
```

Expected: failure because `statememory.obsidian` is absent and workstation runtime-table aliases are currently unescaped.

- [ ] **Step 3: Implement the formatter and migrate both renderer modules.**

```python
def wikilink(target: str, label: str | None = None, *, table: bool = False) -> str:
    if label is None:
        return f"[[{target}]]"
    separator = r"\|" if table else "|"
    return f"[[{target}{separator}{label}]]"
```

Use `table=True` only for links inserted into table cells. Remove hand-built escaped/unescaped aliases from renderer code.

- [ ] **Step 4: Verify GREEN and commit.**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_obsidian_navigation \
  tests.test_project_metadata_views \
  tests.test_generated_markdown_safety -v

git add src/statememory/obsidian.py src/statememory/renderers.py \
  src/statememory/project_metadata_views.py tests/test_obsidian_navigation.py \
  tests/test_project_metadata_views.py tests/test_generated_markdown_safety.py
git commit -m "fix: centralize safe Obsidian wikilinks"
```

### Task 2: Collector result contract and provenance config

**Files:**
- Create: `src/statememory/provenance.py`
- Modify: `src/statememory/config.py`
- Create: `tests/test_provenance_config.py`

**Interfaces:**
- Produces: `CollectorResult(collector_id, complete, states, status=None)`.
- Produces: immutable `ProvenanceConfig`.
- Produces: `provenance_config_from_mapping(config: dict[str, object]) -> ProvenanceConfig`.

- [ ] **Step 1: Write failing standard-library tests.**

```python
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from statememory.provenance import provenance_config_from_mapping


class ProvenanceConfigTests(unittest.TestCase):
    def test_defaults_enable_bounded_collectors(self):
        config = provenance_config_from_mapping({})
        self.assertTrue(config.nvm_enabled)
        self.assertTrue(config.uv_enabled)
        self.assertTrue(config.rustup_enabled)
        self.assertEqual(config.project_environment_names, (".venv", "venv"))
        self.assertTrue(config.project_descriptors)

    def test_explicit_manager_root_expands_home(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            with patch.dict(os.environ, {"HOME": temporary_directory}, clear=False):
                config = provenance_config_from_mapping({
                    "provenance": {
                        "runtime_managers": {
                            "nvm": {"enabled": True, "root": "~/.custom-nvm"}
                        }
                    }
                })
                self.assertEqual(
                    config.nvm_root,
                    Path(temporary_directory) / ".custom-nvm",
                )
```

- [ ] **Step 2: Verify RED.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_config -v
```

- [ ] **Step 3: Implement immutable dataclasses and safe parsing.** Missing `provenance` uses defaults; invalid types/blank explicit roots raise `ValueError`; existing production config remains valid.

- [ ] **Step 4: Verify GREEN and commit.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_config -v
git add src/statememory/provenance.py src/statememory/config.py tests/test_provenance_config.py
git commit -m "feat: add provenance collector contract and config"
```

### Task 3: Normalize PATH runtimes and stable installation identity

**Files:**
- Modify: `src/statememory/runtime_scan.py`
- Create: `src/statememory/runtime_identity.py`
- Modify: `tests/test_live_observation.py`
- Create: `tests/test_runtime_identity.py`

**Interfaces:**
- Keep `scan_runtimes(...)` backward compatible.
- Add `uv` and `rustup` to `DEFAULT_RUNTIME_SPECS`.
- Normalized runtime fields: `kind`, `name`, `manager`, `scope`, `source`, `install_root`, `executable_path`, `real_path`, `project`, `active_on_path`; retain `provenance_hint` while old views migrate.
- Produces: `runtime_identity_key(state)`, `runtime_subject(state)`, `reconcile_runtime_evidence(path_states, managed_results)`.

- [ ] **Step 1: Write failing identity tests.** Require `uv`/`rustup` specs, collapse `/bin` + `/usr/bin` aliases to one system installation, and keep a project `.venv` distinct from the same resolved base interpreter because manager/install-root/project differ.

```python
self.assertNotEqual(
    runtime_identity_key({
        "kind": "python", "manager": "system", "install_root": "/usr",
        "real_path": "/usr/bin/python3.14", "project": None,
    }),
    runtime_identity_key({
        "kind": "python", "manager": "venv",
        "install_root": "/home/test/Projects/demo/.venv",
        "real_path": "/usr/bin/python3.14", "project": "demo",
    }),
)
```

- [ ] **Step 2: Verify RED.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_live_observation tests.test_runtime_identity -v
```

- [ ] **Step 3: Implement normalized identity/reconciliation.** Managed evidence enriches matching PATH evidence rather than duplicating an installation. `active_on_path` is derived after reconciliation.

- [ ] **Step 4: Verify GREEN and commit.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_live_observation tests.test_runtime_identity -v
git add src/statememory/runtime_scan.py src/statememory/runtime_identity.py \
  tests/test_live_observation.py tests/test_runtime_identity.py
git commit -m "feat: normalize runtime provenance identity"
```

### Task 4: nvm, uv, and rustup collectors

**Files:**
- Create: `src/statememory/nvm_scan.py`
- Create: `src/statememory/uv_scan.py`
- Create: `src/statememory/rustup_scan.py`
- Create: `src/statememory/version_probe.py`
- Create: `tests/test_managed_runtime_collectors.py`

**Interfaces:**
- `collect_nvm(config: ProvenanceConfig) -> CollectorResult`
- `collect_uv_pythons(config: ProvenanceConfig) -> CollectorResult`
- `collect_rustup_toolchains(config: ProvenanceConfig) -> CollectorResult`
- `probe_version(executable: Path, args=("--version",)) -> tuple[str | None, str | None]`

- [ ] **Step 1: Write failing fake-filesystem tests.** Build two fake nvm Node versions, two uv Python installations, and two rustup toolchains with executable test scripts. Keep all manager executables off PATH and assert direct manager discovery still finds them. Assert rustup toolchains are distinct from a fake `~/.cargo/bin/rustc` proxy.

- [ ] **Step 2: Verify RED.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_managed_runtime_collectors -v
```

- [ ] **Step 3: Implement bounded collectors.** Missing standard manager root = `complete=True` with zero states. Existing unreadable root = `complete=False`. Version failures retain the installation with `version=None` and a bounded status such as `probe-timeout`/`probe-failed`. Never persist arbitrary command output.

- [ ] **Step 4: Verify GREEN and commit.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_managed_runtime_collectors -v
git add src/statememory/nvm_scan.py src/statememory/uv_scan.py \
  src/statememory/rustup_scan.py src/statememory/version_probe.py \
  tests/test_managed_runtime_collectors.py
git commit -m "feat: inventory managed runtime installations"
```

### Task 5: Project coverage, `.venv` inventory, and descriptor fingerprints

**Files:**
- Modify: `src/statememory/project_scan.py`
- Create: `src/statememory/project_environment_scan.py`
- Create: `src/statememory/project_descriptors.py`
- Create: `tests/test_project_provenance.py`

**Interfaces:**
- Produces: `ProjectScanResult(complete, projects, status=None)`.
- Produces: `collect_projects(projects_root) -> ProjectScanResult`; retain `scan_projects()` as a compatibility list wrapper.
- Produces: `collect_project_python_environments(projects, names=(".venv", "venv")) -> CollectorResult`.
- Produces: `fingerprint_project_environment(project) -> dict[str, object] | None`.

- [ ] **Step 1: Write failing coverage/venv tests.** Missing/unavailable project root must be incomplete, not authoritative-empty. A project `.venv` with `pyvenv.cfg` + `bin/python` remains project-owned even if its Python resolves to the system interpreter.

- [ ] **Step 2: Write failing privacy/fingerprint tests.** For a `package.json` containing `engines.node`, scripts, and arbitrary fields, store only path/size/SHA-256 plus `requirements.node`; assert scripts/arbitrary fields/content are absent from stored state.

Safe requirement parsers in v0.1:
- `package.json` → `engines.node` only
- `.nvmrc`, `.node-version` → selector
- `pyproject.toml` → `[project].requires-python` only, using standard-library `tomllib`
- `.python-version` → selector
- `rust-toolchain.toml` → `toolchain.channel` only
- `rust-toolchain` → selector
- all other approved descriptors → fingerprint only

- [ ] **Step 3: Verify RED.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_project_provenance -v
```

- [ ] **Step 4: Implement streaming SHA-256 fingerprints, bounded parsers, and project environment collection.** Never persist dependency graphs or full manifest/lockfile content.

- [ ] **Step 5: Verify GREEN and commit.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_project_provenance -v
git add src/statememory/project_scan.py src/statememory/project_environment_scan.py \
  src/statememory/project_descriptors.py tests/test_project_provenance.py
git commit -m "feat: capture project environment provenance"
```

### Task 6: Coverage-safe lifecycle removals and volatile fields

**Files:**
- Modify: `src/statememory/database.py`
- Modify: `src/statememory/observer.py`
- Create: `src/statememory/lifecycle.py`
- Create: `tests/test_provenance_lifecycle.py`

**Interfaces:**
- `list_observed_states(database_path, *, state_type) -> list[tuple[str, dict[str, object]]]`
- `delete_observed_state(database_path, *, state_type, subject) -> None`
- Extend `record_observation(..., ignored_fields: tuple[str, ...] = ())`.
- `record_removal(...) -> ObservationResult`

- [ ] **Step 1: Write failing volatile-field test.** First runtime state has `active_on_path=False`; second is identical except `True`. First creates discovery event; second updates current state but creates no lifecycle event.

- [ ] **Step 2: Write failing removal tests.** A complete authoritative disappearance creates exactly one `*_removed` event with prior state in `before_state`, `after_state=None`, deletes current state, and does not repeat. `complete=False` leaves prior state and creates no removal. Cover runtime, project, project environment, and project-owned `.venv` removal.

- [ ] **Step 3: Verify RED.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_lifecycle -v
```

- [ ] **Step 4: Implement ignored-field comparison and lifecycle reconciliation.** When only ignored presentation fields differ, update `observed_states` without an event.

- [ ] **Step 5: Verify GREEN plus schema regressions and commit.**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_provenance_lifecycle tests.test_database tests.test_events \
  tests.test_history tests.test_live_observation -v

git add src/statememory/database.py src/statememory/observer.py \
  src/statememory/lifecycle.py tests/test_provenance_lifecycle.py
git commit -m "feat: record coverage-safe provenance removals"
```

### Task 7: Integrate provenance into `statememory scan`

**Files:**
- Modify: `src/statememory/scanner.py`
- Modify: `src/statememory/cli.py`
- Create: `tests/test_provenance_scan.py`
- Modify: `tests/test_scan_cli.py`
- Modify: `tests/test_systemd_install.py` only if a regression assertion is needed; systemd production unit behavior should not change.

**Interfaces:**
- Extend `ScanResult` backward-compatibly with provenance/coverage counts.
- Existing CLI JSON keys remain: `changes`, `dry_run`, `generated_files`, `projects`, `runtimes`.
- Add bounded `coverage`/provenance counts without removing existing keys.

- [ ] **Step 1: Write failing integration tests.** Workspace: one project, one `.venv`, one descriptor, one fake nvm Node not on PATH. First real scan records states; second unchanged scan records zero changes. Then simulate incomplete nvm coverage and assert no false removal; simulate unavailable projects root and assert no mass project/environment removal.

- [ ] **Step 2: Write failing dry-run test.** Dry-run returns discovery counts/coverage but creates no DB, events, observed state, or generated directory.

- [ ] **Step 3: Verify RED.**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_scan tests.test_scan_cli -v
```

- [ ] **Step 4: Implement orchestration in this order.**

```text
load provenance config
collect projects with coverage
collect PATH runtimes
collect nvm / uv / rustup runtimes
collect project-local Python environments
fingerprint project descriptors
reconcile runtime evidence
if dry-run: return counts/coverage only
initialize database
record new/changed states
reconcile removals only for complete authoritative namespaces
query history
render generated views
return backward-compatible result
```

Do not add nvm/uv/rustup PATH settings to systemd; standard manager-root discovery belongs in collectors.

- [ ] **Step 5: Verify GREEN plus systemd regression and commit.**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_provenance_scan tests.test_scan_cli tests.test_systemd_install -v

git add src/statememory/scanner.py src/statememory/cli.py \
  tests/test_provenance_scan.py tests/test_scan_cli.py tests/test_systemd_install.py
git commit -m "feat: integrate provenance into workstation scans"
```

### Task 8: `System Provenance.md` and cross-linked details

**Files:**
- Create: `src/statememory/provenance_views.py`
- Modify: `src/statememory/renderers.py`
- Modify: `src/statememory/project_metadata_views.py`
- Modify: `src/statememory/history.py`
- Create: `tests/test_provenance_views.py`
- Modify: `tests/test_obsidian_navigation.py`
- Modify: `tests/test_generated_markdown_safety.py`

**Interfaces:**
- Produces: `render_system_provenance(...) -> tuple[Path, ...]`.
- New page: `Generated/Systems/System Provenance.md`.
- Runtime detail filenames must distinguish multiple installations of the same logical runtime; use human-safe identity components plus a short stable SHA-256 suffix only when needed to prevent collisions.

- [ ] **Step 1: Write failing view tests.** Render system Python, two nvm Nodes, one uv Python, one rustup toolchain, one project `.venv`, and descriptor state. Require collector coverage, manager/scope/install-root data, and clickable project/runtime links.

- [ ] **Step 2: Write failing navigation tests.** Require Workstation → System Provenance, Setup History ↔ System Provenance, System Provenance → project/runtime details, and project detail → its environment/provenance information. Two Node installations must produce distinct detail pages.

- [ ] **Step 3: Verify RED.**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_provenance_views tests.test_obsidian_navigation \
  tests.test_generated_markdown_safety -v
```

- [ ] **Step 4: Implement views.** Keep Workstation compact; detailed runtime-manager/project-environment inventory belongs on System Provenance. Setup History remains the APT reconstruction view. Every aliased table link must call `wikilink(..., table=True)`.

- [ ] **Step 5: Verify GREEN and commit.**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_provenance_views tests.test_obsidian_navigation \
  tests.test_generated_markdown_safety -v

git add src/statememory/provenance_views.py src/statememory/renderers.py \
  src/statememory/project_metadata_views.py src/statememory/history.py \
  tests/test_provenance_views.py tests/test_obsidian_navigation.py \
  tests/test_generated_markdown_safety.py
git commit -m "feat: render linked system provenance views"
```

### Task 9: Documentation and real-Kubuntu acceptance gate

**Files:**
- Modify: `README.md`
- Test: all tests under `tests/`.

- [ ] **Step 1: Document implemented provenance behavior.** Cover nvm/uv/rustup discovery without shell sourcing, `.venv` tracking, descriptor fingerprints, first-observed timing semantics, coverage-gated removals, optional root overrides, and `Generated/Systems/System Provenance.md`.

- [ ] **Step 2: Compile all Python.**

```bash
PYTHONPATH=src python3 -m compileall -q src tests
```

Expected: exit status 0.

- [ ] **Step 3: Run the complete suite.**

```bash
PYTHONPATH=src python3 -m unittest discover -s tests -v
```

Do not claim success unless this command actually passes on the verified checkout.

- [ ] **Step 4: Verify dry-run.**

```bash
PYTHONPATH=src python3 -m statememory.cli scan --dry-run
```

Expected: counts/coverage are reported with no persistent mutation.

- [ ] **Step 5: Real Kubuntu acceptance before Node installation.**

```bash
cd ~/Projects/logiclab-statememory
git pull --ff-only
PYTHONPATH=src python3 -m unittest discover -s tests -v
PYTHONPATH=src python3 -m statememory.cli scan --dry-run
PYTHONPATH=src python3 -m statememory.cli scan
```

Acceptance criteria:

```text
existing APT and live history remain intact
Git, GitHub CLI, and system Python remain represented
absent nvm/uv/rustup report complete/not-installed rather than errors
no false removals occur
Kubuntu Workstation runtime-table links render as clickable labels
Project Dashboard/category table links remain clickable
System Provenance.md exists and cross-links Workstation, Setup History, projects, and runtimes
second unchanged live scan creates zero meaningful-change events
```

- [ ] **Step 6: Commit documentation.**

```bash
git add README.md
git commit -m "docs: document System Provenance v0.1"
```

- [ ] **Step 7: Stop before installing nvm/Node.** Runtime installation begins only after the user confirms the real-Kubuntu tests and provenance scan are healthy.
