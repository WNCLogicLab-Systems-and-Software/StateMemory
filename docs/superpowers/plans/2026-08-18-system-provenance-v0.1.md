# StateMemory System Provenance v0.1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn StateMemory into a privacy-bounded system-provenance ledger that inventories system/user/project runtimes, tracks project environment fingerprints and lifecycle removals, and renders reliable Obsidian navigation without relying on interactive-shell PATH state.

**Architecture:** Keep the existing schema-v2 `events` + `observed_states` model and extend it with collector results, normalized runtime identity, project-environment state, and coverage-aware lifecycle reconciliation. Collectors remain read-only and independent; scanner orchestration merges evidence, persists only meaningful changes, emits removals only from complete authoritative collectors, and renders generated Obsidian views through one shared wikilink formatter.

**Tech Stack:** Python 3.14 standard library, SQLite, fixed-argument subprocess calls, Git CLI metadata, Markdown/Obsidian wikilinks, user-level systemd.

**Spec:** `docs/superpowers/specs/2026-08-18-system-provenance-v0.1-design.md`

## Global Constraints

- StateMemory observes provenance; it never installs, updates, removes, activates, repairs, cleans, moves, or reconfigures runtimes, projects, packages, services, or repositories.
- Existing event history and schema-v2 production data must remain intact; no destructive database reset.
- Do not source shell startup files or invoke login/interactive shells for discovery.
- Do not read or persist arbitrary source/document contents, shell history, browser history, clipboard, messages, secrets, tokens, or credential-bearing URLs.
- Project descriptor handling is allowlist-only and stores filename, size, SHA-256, project association, and explicitly supported runtime requirement fields only.
- Collector failures are isolated. An incomplete collector may report degraded coverage but may not generate removal events for its namespace.
- PATH/session activation is volatile presentation context and must not create lifecycle events when installed provenance is otherwise unchanged.
- All generated writes stay beneath configured `generated_root`.
- Obsidian aliases inside Markdown tables must use an escaped separator (`[[target\|label]]`); aliases outside tables use normal syntax (`[[target|label]]`).
- No third-party Python dependency is introduced.
- TDD applies to every production behavior change: write the failing test, verify RED, implement minimally, verify GREEN, then run affected regressions.

---

### Task 1: Global generated Obsidian-link correctness

**Files:**
- Create: `src/statememory/obsidian.py`
- Modify: `src/statememory/renderers.py`
- Modify: `src/statememory/project_metadata_views.py`
- Modify: `tests/test_obsidian_navigation.py`
- Modify: `tests/test_project_metadata_views.py`
- Create: `tests/test_generated_markdown_safety.py`

**Interfaces:**
- Produces: `wikilink(target: str, label: str | None = None, *, table: bool = False) -> str`.
- Consumed by: all generated renderers that emit aliased wikilinks.

- [ ] **Step 1: Write failing formatter and rendered-table tests**

```python
from statememory.obsidian import wikilink


def test_wikilink_escapes_alias_separator_only_in_tables():
    assert wikilink("Generated/Daily/Today", "Today") == "[[Generated/Daily/Today|Today]]"
    assert wikilink("Generated/Daily/Today", "Today", table=True) == "[[Generated/Daily/Today\\|Today]]"
```

Update the workstation/navigation assertion to require:

```python
self.assertIn(
    "[[Generated/Systems/Runtimes/python3\\|python3]]",
    workstation_text,
)
self.assertNotIn(
    "[[Generated/Systems/Runtimes/python3|python3]]",
    workstation_text,
)
```

Add a generated-Markdown safety test that renders the Dashboard, Kubuntu Workstation, category pages, and runtime/project detail pages; for every line beginning with `|`, assert no aliased wikilink contains an unescaped `|` separator.

- [ ] **Step 2: Run the targeted tests and verify RED**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_obsidian_navigation \
  tests.test_project_metadata_views \
  tests.test_generated_markdown_safety -v
```

Expected: failure because `statememory.obsidian` does not exist and the workstation renderer still emits an unescaped alias separator in a Markdown table.

- [ ] **Step 3: Implement the single wikilink formatter**

```python
# src/statememory/obsidian.py

def wikilink(target: str, label: str | None = None, *, table: bool = False) -> str:
    if label is None:
        return f"[[{target}]]"
    separator = r"\|" if table else "|"
    return f"[[{target}{separator}{label}]]"
```

Replace hand-built aliased links in `renderers.py` and `project_metadata_views.py` with this helper. Pass `table=True` only when the link is inserted into a Markdown table cell.

- [ ] **Step 4: Run targeted tests and verify GREEN**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_obsidian_navigation \
  tests.test_project_metadata_views \
  tests.test_generated_markdown_safety -v
```

Expected: all targeted link/rendering tests pass.

- [ ] **Step 5: Commit**

```bash
git add src/statememory/obsidian.py src/statememory/renderers.py \
  src/statememory/project_metadata_views.py tests/test_obsidian_navigation.py \
  tests/test_project_metadata_views.py tests/test_generated_markdown_safety.py
git commit -m "fix: centralize safe Obsidian wikilinks"
```

### Task 2: Collector contract and provenance configuration

**Files:**
- Create: `src/statememory/provenance.py`
- Modify: `src/statememory/config.py`
- Create: `tests/test_provenance_config.py`

**Interfaces:**
- Produces: `CollectorResult(collector_id: str, complete: bool, states: tuple[dict[str, object], ...], status: str | None = None)`.
- Produces: `ProvenanceConfig` with manager enable flags, optional roots, project-environment names, and descriptor enablement.
- Produces: `provenance_config_from_mapping(config: dict[str, object]) -> ProvenanceConfig`.

- [ ] **Step 1: Write failing default/override tests**

```python
from pathlib import Path
from statememory.provenance import provenance_config_from_mapping


def test_provenance_defaults_enable_bounded_collectors():
    config = provenance_config_from_mapping({})
    assert config.nvm_enabled is True
    assert config.uv_enabled is True
    assert config.rustup_enabled is True
    assert config.project_environment_names == (".venv", "venv")
    assert config.project_descriptors is True


def test_provenance_root_overrides_expand_user_paths(monkeypatch, tmp_path):
    monkeypatch.setenv("HOME", str(tmp_path))
    config = provenance_config_from_mapping({
        "provenance": {
            "runtime_managers": {
                "nvm": {"enabled": True, "root": "~/.custom-nvm"}
            }
        }
    })
    assert config.nvm_root == Path(tmp_path / ".custom-nvm")
```

- [ ] **Step 2: Run tests and verify RED**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_config -v
```

Expected: import failure because the provenance contract/config module does not exist.

- [ ] **Step 3: Implement immutable collector/config dataclasses and safe parsing**

Use standard-library dataclasses. Invalid types or blank explicit roots raise `ValueError`; missing `provenance` config uses safe defaults and leaves the existing production config valid without migration.

- [ ] **Step 4: Run tests and verify GREEN**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_config -v
```

- [ ] **Step 5: Commit**

```bash
git add src/statememory/provenance.py src/statememory/config.py tests/test_provenance_config.py
git commit -m "feat: add provenance collector contract and config"
```

### Task 3: Normalize PATH runtime evidence and stable installation identity

**Files:**
- Modify: `src/statememory/runtime_scan.py`
- Create: `src/statememory/runtime_identity.py`
- Modify: `tests/test_live_observation.py`
- Create: `tests/test_runtime_identity.py`

**Interfaces:**
- `scan_runtimes(...)` remains available for backward compatibility.
- Produces normalized runtime fields: `kind`, `manager`, `scope`, `source`, `install_root`, `executable_path`, `real_path`, `project`; retain `name` and `provenance_hint` while existing renderers are migrated.
- Produces: `runtime_identity_key(state: dict[str, object]) -> tuple[str, ...]`.
- Produces: `runtime_subject(state: dict[str, object]) -> str`.
- Produces: `reconcile_runtime_evidence(path_states, managed_results) -> list[dict[str, object]]`.

- [ ] **Step 1: Write failing tests for uv/rustup PATH detection and identity rules**

```python
def test_default_specs_include_uv_and_rustup():
    names = {spec.name for spec in DEFAULT_RUNTIME_SPECS}
    assert {"uv", "rustup"} <= names


def test_project_venv_identity_does_not_collapse_to_base_python():
    system = {"kind": "python", "manager": "system", "install_root": "/usr", "real_path": "/usr/bin/python3.14", "project": None}
    venv = {"kind": "python", "manager": "venv", "install_root": "/home/test/Projects/demo/.venv", "real_path": "/usr/bin/python3.14", "project": "demo"}
    assert runtime_identity_key(system) != runtime_identity_key(venv)
```

Also test that `/bin/tool` and `/usr/bin/tool` evidence resolving to one system installation produces one normalized installation.

- [ ] **Step 2: Run tests and verify RED**

```bash
PYTHONPATH=src python3 -m unittest tests.test_live_observation tests.test_runtime_identity -v
```

- [ ] **Step 3: Add normalized fields and identity/reconciliation helpers**

System/PATH evidence should collapse aliases by canonical installation; managed evidence should enrich duplicate PATH evidence instead of creating a second installation. `active_on_path` is derived only after reconciliation and is excluded later from event-bearing comparison.

- [ ] **Step 4: Run tests and verify GREEN**

```bash
PYTHONPATH=src python3 -m unittest tests.test_live_observation tests.test_runtime_identity -v
```

- [ ] **Step 5: Commit**

```bash
git add src/statememory/runtime_scan.py src/statememory/runtime_identity.py \
  tests/test_live_observation.py tests/test_runtime_identity.py
git commit -m "feat: normalize runtime provenance identity"
```

### Task 4: nvm, uv, and rustup managed-runtime collectors

**Files:**
- Create: `src/statememory/nvm_scan.py`
- Create: `src/statememory/uv_scan.py`
- Create: `src/statememory/rustup_scan.py`
- Create: `src/statememory/version_probe.py`
- Create: `tests/test_managed_runtime_collectors.py`

**Interfaces:**
- Produces: `collect_nvm(config: ProvenanceConfig) -> CollectorResult`.
- Produces: `collect_uv_pythons(config: ProvenanceConfig) -> CollectorResult`.
- Produces: `collect_rustup_toolchains(config: ProvenanceConfig) -> CollectorResult`.
- Produces: `probe_version(executable: Path, args: tuple[str, ...] = ("--version",)) -> tuple[str | None, str | None]` where the second item is a bounded status code/message, never arbitrary multi-line output.

- [ ] **Step 1: Write failing fake-filesystem collector tests**

Create temporary nvm trees with two versions:

```text
.nvm/versions/node/v22.13.0/bin/node
.nvm/versions/node/v24.1.0/bin/node
```

and executable test scripts that print version strings. Assert both are found with `manager="nvm"` while PATH contains neither.

Create two uv installation roots beneath a temporary uv Python directory and assert both are found without a `uv` executable on PATH.

Create two rustup toolchain directories with their own `bin/rustc` and `bin/cargo`; assert they are distinct from a fake `~/.cargo/bin/rustc` proxy.

- [ ] **Step 2: Run tests and verify RED**

```bash
PYTHONPATH=src python3 -m unittest tests.test_managed_runtime_collectors -v
```

- [ ] **Step 3: Implement bounded direct-directory collectors**

Do not source `nvm.sh`, `.profile`, `.bashrc`, or any shell startup file. Treat a missing standard manager root as `complete=True, states=()`. Treat an existing but unreadable root as `complete=False`; sanitize errors to short classifications such as `permission-denied`, `not-readable`, `probe-timeout`, or `probe-failed`.

- [ ] **Step 4: Run tests and verify GREEN**

```bash
PYTHONPATH=src python3 -m unittest tests.test_managed_runtime_collectors -v
```

- [ ] **Step 5: Commit**

```bash
git add src/statememory/nvm_scan.py src/statememory/uv_scan.py \
  src/statememory/rustup_scan.py src/statememory/version_probe.py \
  tests/test_managed_runtime_collectors.py
git commit -m "feat: inventory managed runtime installations"
```

### Task 5: Project-scan coverage, local Python environments, and descriptor fingerprints

**Files:**
- Modify: `src/statememory/project_scan.py`
- Create: `src/statememory/project_environment_scan.py`
- Create: `src/statememory/project_descriptors.py`
- Create: `tests/test_project_provenance.py`

**Interfaces:**
- Produces: `ProjectScanResult(complete: bool, projects: tuple[dict[str, object], ...], status: str | None = None)`.
- Produces: `collect_projects(projects_root: Path) -> ProjectScanResult`; retain `scan_projects()` as a compatibility wrapper returning the project list.
- Produces: `collect_project_python_environments(projects, names=(".venv", "venv")) -> CollectorResult`.
- Produces: `fingerprint_project_environment(project: dict[str, object]) -> dict[str, object] | None`.

- [ ] **Step 1: Write failing coverage and `.venv` tests**

Test that a missing/unavailable projects root yields `complete=False` rather than an authoritative empty set.

Create a project `.venv/bin/python` symlink to a fake/base Python plus `pyvenv.cfg`; assert the environment is represented with `manager="venv"`, `scope="project"`, `project="demo"`, and its own `install_root` even when `real_path` matches a base interpreter.

- [ ] **Step 2: Write failing descriptor-fingerprint/privacy tests**

Create `package.json` containing:

```json
{
  "engines": {"node": ">=22.13.0"},
  "scripts": {"secret": "do-not-store-this"},
  "privateField": "do-not-store-this-either"
}
```

Assert the stored descriptor state contains `path`, `size`, `sha256`, and `requirements.node == ">=22.13.0"`, while `secret`, `privateField`, and the full file contents do not appear in `repr(state)`.

Add safe parser tests for `.nvmrc`, `.node-version`, `.python-version`, `[project].requires-python` in `pyproject.toml`, `rust-toolchain`, and `toolchain.channel` in `rust-toolchain.toml`. All other allowlisted files are fingerprint-only.

- [ ] **Step 3: Run tests and verify RED**

```bash
PYTHONPATH=src python3 -m unittest tests.test_project_provenance -v
```

- [ ] **Step 4: Implement coverage-aware project collection, project env inventory, and allowlist fingerprints**

Use `hashlib.sha256` streaming reads for file fingerprints. Parser code may read only allowlisted descriptor files and must return only allowlisted requirement fields. No dependency graph or arbitrary manifest field is persisted.

- [ ] **Step 5: Run tests and verify GREEN**

```bash
PYTHONPATH=src python3 -m unittest tests.test_project_provenance -v
```

- [ ] **Step 6: Commit**

```bash
git add src/statememory/project_scan.py src/statememory/project_environment_scan.py \
  src/statememory/project_descriptors.py tests/test_project_provenance.py
git commit -m "feat: capture project environment provenance"
```

### Task 6: Lifecycle removals and volatile-field-safe observation

**Files:**
- Modify: `src/statememory/database.py`
- Modify: `src/statememory/observer.py`
- Create: `src/statememory/lifecycle.py`
- Create: `tests/test_provenance_lifecycle.py`

**Interfaces:**
- Produces: `list_observed_states(database_path, *, state_type: str) -> list[tuple[str, dict[str, object]]]`.
- Produces: `delete_observed_state(database_path, *, state_type: str, subject: str) -> None`.
- Extend: `record_observation(..., ignored_fields: tuple[str, ...] = ())`.
- Produces: `record_removal(...) -> ObservationResult`.
- Produces coverage-aware reconciliation helpers that receive authoritative current subjects and only remove prior subjects when the owning collector is complete.

- [ ] **Step 1: Write failing volatile-field test**

```python
def test_active_on_path_change_updates_current_state_without_history_event():
    # first state active_on_path=False, second True; all installation fields identical
    # assert first creates event, second creates no event, current state becomes True
```

- [ ] **Step 2: Write failing removal tests**

Test successful authoritative disappearance creates exactly one `runtime_removed` event with previous state in `before_state`, `after_state is None`, and removes current state. A repeated absent scan creates no second removal.

Test `complete=False` produces no removal event and leaves current state intact.

Add project and `project_environment` equivalents, including the case where a genuinely disappeared project removes its project-owned `.venv` once.

- [ ] **Step 3: Run tests and verify RED**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_lifecycle -v
```

- [ ] **Step 4: Implement current-state enumeration/deletion, ignored-field comparison, and coverage-gated removal reconciliation**

`record_observation()` must compare event-bearing copies with ignored fields removed; when only ignored presentation fields differ, update `observed_states` without writing an event.

- [ ] **Step 5: Run tests and verify GREEN**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_lifecycle -v
```

- [ ] **Step 6: Run schema/event regressions**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_database tests.test_events tests.test_history tests.test_live_observation -v
```

Expected: existing schema-v2 history remains readable and unchanged by migration logic.

- [ ] **Step 7: Commit**

```bash
git add src/statememory/database.py src/statememory/observer.py \
  src/statememory/lifecycle.py tests/test_provenance_lifecycle.py
git commit -m "feat: record coverage-safe provenance removals"
```

### Task 7: Integrate provenance collectors into one scan

**Files:**
- Modify: `src/statememory/scanner.py`
- Modify: `src/statememory/cli.py`
- Create: `tests/test_provenance_scan.py`
- Modify: `tests/test_scan_cli.py`

**Interfaces:**
- Extend `ScanResult` backward-compatibly with provenance counts and a simple collector-coverage mapping.
- `run_scan(...)` accepts parsed provenance configuration and optional injected collector functions/results for deterministic tests.
- Existing JSON keys `changes`, `dry_run`, `generated_files`, `projects`, and `runtimes` remain present.

- [ ] **Step 1: Write failing integrated scan tests**

Create a temp workspace with one project, one `.venv`, one fake nvm Node installation, one descriptor, and no managed tool on PATH. Assert the real scan records the installation/environment states and the second unchanged scan records zero changes.

Create an incomplete nvm collector result after a first successful scan and assert no nvm removal event is emitted.

Create an unavailable projects-root scan result and assert no project/project-environment removals are emitted.

- [ ] **Step 2: Write failing dry-run coverage test**

`scan --dry-run` must perform collection and return project/runtime/provenance/coverage counts while leaving both database and generated root absent.

- [ ] **Step 3: Run tests and verify RED**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_scan tests.test_scan_cli -v
```

- [ ] **Step 4: Implement scanner orchestration**

Sequence:

```text
parse config
collect projects with coverage
collect PATH runtimes
collect nvm / uv / rustup
collect project-local envs
fingerprint project descriptors
reconcile runtime evidence
if dry-run: return counts/coverage only
initialize database
record new/changed project/runtime/environment state
reconcile removals only for complete authoritative namespaces
query daily/recent history
render generated views
return backward-compatible ScanResult
```

Do not add manager-specific environment lines to the systemd unit; the collectors themselves must find standard manager roots.

- [ ] **Step 5: Run tests and verify GREEN**

```bash
PYTHONPATH=src python3 -m unittest tests.test_provenance_scan tests.test_scan_cli -v
```

- [ ] **Step 6: Run systemd regression**

```bash
PYTHONPATH=src python3 -m unittest tests.test_systemd_install -v
```

Expected: the service still calls `/usr/bin/python3 -m statememory.cli scan`, uses no `sudo`, and contains no nvm/uv/rustup-specific PATH manipulation.

- [ ] **Step 7: Commit**

```bash
git add src/statememory/scanner.py src/statememory/cli.py \
  tests/test_provenance_scan.py tests/test_scan_cli.py
git commit -m "feat: integrate provenance into workstation scans"
```

### Task 8: System Provenance and linked detail views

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
- Adds generated page: `Generated/Systems/System Provenance.md`.
- Adds bounded recent lifecycle query support in `history.py` using a fixed caller-supplied event-type tuple.

- [ ] **Step 1: Write failing provenance-view tests**

Render representative states for system Python, two nvm Nodes, one uv Python, one rustup toolchain, one project `.venv`, and one project descriptor set. Assert the page contains collector coverage, manager/scope/install-root information, links to Setup History, runtime details, and project details.

Assert Kubuntu Workstation links to System Provenance and Setup History links back to System Provenance.

Assert project detail pages show an Environment/Provenance section with descriptor names/digests/requirements and project-owned environments.

- [ ] **Step 2: Write failing multiple-runtime-instance navigation test**

Two Node installations of the same logical kind must get distinct generated runtime detail files and distinct clickable links without filename collision. Use a stable filename derived from human-safe identity components plus a short SHA-256 suffix when necessary.

- [ ] **Step 3: Run tests and verify RED**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_provenance_views tests.test_obsidian_navigation \
  tests.test_generated_markdown_safety -v
```

- [ ] **Step 4: Implement provenance rendering and cross-links**

Use `wikilink(..., table=True)` for every aliased table-cell link and normal `wikilink()` elsewhere. Keep Kubuntu Workstation compact; detailed manager/environment inventory belongs on System Provenance. Keep Setup History as the existing reconstructed APT view rather than duplicating package history.

- [ ] **Step 5: Run tests and verify GREEN**

```bash
PYTHONPATH=src python3 -m unittest \
  tests.test_provenance_views tests.test_obsidian_navigation \
  tests.test_generated_markdown_safety -v
```

- [ ] **Step 6: Commit**

```bash
git add src/statememory/provenance_views.py src/statememory/renderers.py \
  src/statememory/project_metadata_views.py src/statememory/history.py \
  tests/test_provenance_views.py tests/test_obsidian_navigation.py \
  tests/test_generated_markdown_safety.py
git commit -m "feat: render linked system provenance views"
```

### Task 9: Documentation, full regression, and real-Kubuntu acceptance

**Files:**
- Modify: `README.md`
- Modify: `docs/superpowers/specs/2026-08-18-system-provenance-v0.1-design.md` only if implementation discovered a clarified behavior that does not change approved scope.
- Test: complete `tests/` suite.

**Interfaces:**
- Documents optional `provenance` config, standard manager-root discovery, lifecycle semantics, privacy boundaries, and the System Provenance Obsidian page.

- [ ] **Step 1: Update README with the implemented provenance behavior**

Document that standard nvm/uv/rustup roots are discovered without shell-profile sourcing, project `.venv`/`venv` environments are tracked, allowlisted project descriptors are fingerprinted, removals require complete collector coverage, and live discovery timestamps mean “first observed,” not authoritative install time.

- [ ] **Step 2: Run Python syntax compilation**

```bash
PYTHONPATH=src python3 -m compileall -q src tests
```

Expected: exit status 0.

- [ ] **Step 3: Run the complete test suite**

```bash
PYTHONPATH=src python3 -m unittest discover -s tests -v
```

Expected: all tests pass. Do not claim a pass unless this command actually reports success on the checkout being verified.

- [ ] **Step 4: Verify dry-run remains write-free**

```bash
PYTHONPATH=src python3 -m statememory.cli scan --dry-run
```

Expected: JSON reports project/runtime/provenance counts and collector coverage; no database/history/generated-file mutation occurs.

- [ ] **Step 5: On the real Kubuntu workstation, pull and run one live scan before installing Node**

```bash
cd ~/Projects/logiclab-statememory
git pull --ff-only
PYTHONPATH=src python3 -m unittest discover -s tests -v
PYTHONPATH=src python3 -m statememory.cli scan --dry-run
PYTHONPATH=src python3 -m statememory.cli scan
```

Acceptance on the real workstation:

```text
- existing APT and observed history remains intact
- Git, GitHub CLI, and system Python remain represented
- absent nvm/uv/rustup managers report complete/not-installed rather than errors
- no false runtime/project removals appear
- Kubuntu Workstation runtime table links render as clickable labels, not raw [[...]] fragments
- Project Dashboard/category table links remain correct
- System Provenance.md exists and links to Workstation, Setup History, projects, and runtime details
- a second unchanged live scan creates zero meaningful-change events
```

- [ ] **Step 6: Commit documentation after verification**

```bash
git add README.md
git commit -m "docs: document System Provenance v0.1"
```

- [ ] **Step 7: Stop before Node/nvm installation**

Do not install nvm or Node as part of this plan. The workstation runtime installation phase begins only after the user confirms the real-Kubuntu suite and provenance scan are healthy.
