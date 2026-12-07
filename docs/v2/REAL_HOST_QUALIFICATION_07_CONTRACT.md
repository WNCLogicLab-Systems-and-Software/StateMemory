# StateMemory V2 — Real-Host Qualification Contract & Evidence Reconciliation (Assignment 07)

**Directives:** `SM07-OWNER-EXECUTION-01`, `SM07-CHIEF-HARNESS-CORRECTION-02`, `SM07-CHIEF-REAL-HOST-RESULT-01`  
**Accepted Baseline:** `aa55fecb6919462035f4527b0639d0b364efc21f` (`tree: 5d3d0903954cb3de461a279504dfbddcd95374ea`, Assignment 06)  
**Feature Freeze:** Maintained (zero dependency, SQLite schema, IPC wire-protocol, `src/`, `tests/`, `demo_vault/`, or unapproved feature changes)

---

## 1. Preserved Baseline Identity Chain

| Checkpoint | Commit | Tree | Disposition |
| :--- | :--- | :--- | :--- |
| `03C-06-C1` / Original C1 | `3720b164f8942baeffa480b54f66f791a3c886ef` | `c20b7a88abfc9f16ed65baf7329a8058fa7e07c1` | Frozen & untouched |
| Assignment 04 | `c02e6348dea0db8b72350434801aa2f07f46dd57` | `73a0ed4b68661a6f592f95425e3290c22e6a0e92` | Frozen & untouched |
| Assignment 05-C1 | `25509903ed9266320957206985229c583751d4ef` | `769c7442d01728525c803eee1b1dfebac54a83c3` | Frozen & untouched |
| Assignment 05-C2 | `cda45ffdfbcab6b7be4b9e57900864c8ed34603f` | `ac9cf812d21dff8e572e65c39dd55b16f7b4eeaa` | Frozen & untouched |
| Assignment 06 | `aa55fecb6919462035f4527b0639d0b364efc21f` | `5d3d0903954cb3de461a279504dfbddcd95374ea` | Accepted & frozen |
| Assignment 07 Candidate | Working tree on `candidate/assignment-07` atop `aa55fec` | — | Pending `DP-17` owner acceptance prior to final freeze |

---

## 2. Decision 01 — `A05-L01` Installation Recovery Closure (`PASS`)

Authorized strictly inside `v2/src/install.rs` and `v2/tests/installation_provisioning_05.rs`:

1. Added `fail_post_publish_dir_sync: bool` to `InstallFaultHooks` in `v2/src/install.rs`.
2. Hoisted `recover_failed_transaction` above binary publication (`fs::rename(&staged_bin, &installed_bin)` + `sync_dir_nofollow(&libexec_dir)`).
3. Routed post-publish directory sync errors through `recover_failed_transaction`:
   - Fresh install (`binary_action == "installed"`): removes newly published binary cleanly (`automatic recovery complete (newly published binary removed)`).
   - Upgrade (`binary_action == "upgraded"`): runs `rollback_statememory_internal` to restore the prior binary and unit snapshot, or surfaces an explicit partial-install state if `.rollback/` was corrupted.
   - Same-binary reinstall (`binary_action == "unchanged"`): pre-existing installation and units remain untouched.
4. Verification & Review:
   - Deterministic RED (`v2/verification/07/evidence/RED-07-A05L01.log`): `26 passed; 3 failed` (`c05_l01_01`–`c05_l01_03` failed; `c05_l01_04` + 25 prior `c05_*` passed).
   - Deterministic GREEN (`v2/verification/07/evidence/GREEN-07-A05L01.log`): `29 passed; 0 failed` (`c05_l01_01`–`c05_l01_04` + all 25 prior `c05_*`).
   - Library tests (`v2/verification/07/evidence/lib-tests-07.log`): `424 passed; 0 failed`.
   - Strict Clippy (`--locked --all-targets -- -D warnings`) and `cargo fmt --check`: `PASS`.
   - Independent Scoped Code Review (`v2/verification/07/independent-review-a05l01.md`): `NO CRITICAL OR IMPORTANT FINDINGS`.
5. Release Binary Under Qualification: `statememoryd` (`8,123,592` bytes, SHA-256 `4dcfafb4f23bd15e03484d7b8f8393302483fda254bc67e59122c21a69ad5ec7`).

---

## 3. Real-Host Isolation & Failed-Attempt Provenance

All real-host checks executed on `<qualification-host>` under the dedicated non-privileged Linux qualification account `<qual-user>` (`UID 1001`, `GID 1001`, `XDG_RUNTIME_DIR=/run/user/1001`, persistent `ext4` filesystem on `/`, `STATEMEMORY_DEV=null`, `STATEMEMORY_ISOLATED=null`).

- **Isolation Verification:** `user@1001.service` verified `ActiveState=active`, `SubState=running`, `MainPID=1237679` (owned by UID `1001`), with `7` loaded user services on the isolated D-Bus user session. Unrelated `ydotool.service` caused system manager state `degraded` and was left untouched.
- **Preserved Prior Harness Attempts (Zero Product Defect):**
  - Attempt 1 (`v2/verification/07/evidence/failed-attempt-01/`): harness queried manager-level `systemctl --user show -p MainPID` instead of `user@1001.service`. Fixed strictly in runner (`SM07-CHIEF-HARNESS-CORRECTION-01`).
  - Attempt 2 (`v2/verification/07/evidence/failed-attempt-02/`): Decision 02 passed cleanly; Decision 04 failed at runner `doctor["sqlite_integrity"]` key lookup instead of inspecting the `checks` array. Audited all `7` CLI JSON contracts against the release binary and added fail-closed validators (`parser-contract-tests.log`: `PASS`).
- **Evidence Validation & Checksums:** `v2/verification/07/evidence/real-host-evidence-validation.json` and `v2/verification/07/evidence/REAL-HOST-EVIDENCE-SHA256SUMS` validate `14` preserved files with matching binary SHA-256 `4dcfafb4f23bd15e03484d7b8f8393302483fda254bc67e59122c21a69ad5ec7`.

---

## 4. Decision 02 Reconciliation — User-Systemd, Login-Shell `PATH`, IPC & Timer (`PASS`)

| Acceptance Criterion | Observed Real-Host Result | Status |
| :--- | :--- | :---: |
| Non-root preflight (`supported_linux_systemd`) | `preflight_support_status="supported_linux_systemd"` | `PASS` |
| Installed binary matches staged release SHA-256 | `4dcfafb4f23bd15e03484d7b8f8393302483fda254bc67e59122c21a69ad5ec7` | `PASS` |
| Interactive login-shell `PATH` (`bash -lc`) | Resolved `$HOME/.local/bin/statememoryd`; `version` JSON returned `2.0.0-alpha.0` (`v1=4`, `v2=4`) | `PASS` |
| User-systemd units enabled & started | `logiclab-statememory-observer.service` & `logiclab-statememory-scan.timer` enabled/active | `PASS` |
| Live UNIX control socket (`control.sock`) | `/run/user/1001/logiclab/statememory/control.sock`; `pause` (`paused: true`, PID `1279712`) & `resume` (`paused: false`, PID `1279712`) | `PASS` |
| Real timer-triggered reconciliation execution | `logiclab-statememory-scan.service` (`Result=success`, `ExecMainStatus=0`, `ExecMainExitTimestamp="Mon 2026-12-07 14:43:01 EST"`, `Monotonic=81059157854`, journal `overall_status: "healthy"`, `persisted: true`) | `PASS` |
| Controlled `service restart` PID rollover | Observer PID transitioned `1279712` -> `1280268` | `PASS` |
| Post-Decision cleanup to baseline state | `final_unit_state_clean="stopped_and_disabled"` | `PASS` |

---

## 5. Decision 04 Reconciliation — Persistent `ext4` Stability, Signal Interruptions & Recovery (`PASS`)

| Acceptance Criterion | Observed Real-Host Result | Status |
| :--- | :--- | :---: |
| Settled `30s` idle `statememoryd observe` on `ext4` | `30.003s`; `stat` CPU `0.133%`, `schedstat` CPU `0.107%`; RSS `9,780 -> 9,780 KB` (`peak_hwm=9,780 KB`); FDs `8 -> 8` | `PASS` |
| `60`-cycle real-Git commit/reconcile soak on `ext4` | `cycles_count=60`; `reconcile` median `1,636.7 ms`; RSS `9,784 -> 9,784 KB` (`growth=0 KB`, `peak_hwm=9,852 KB`); leftover temps `0`; DB `237,568 -> 409,600 B` | `PASS` |
| Graceful `SIGTERM` & abrupt `SIGKILL` interruption | `sigterm_clean_exit=0`; `sigkill_exit_signal=-9`; post-kill `reconcile` recovered cleanly | `PASS` |
| Post-`SIGKILL` `doctor` integrity validation | `doctor-post-sigkill.json`: `7` checks `"ok"` (`sqlite_integrity="ok"`: `"PRAGMA integrity_check passed"`, `0600` DB, `v1=4`, `v2=4`, `0700` runtime), zero `"error"` checks; top `status="degraded"` solely from optional `dependency_sqlite3` warning (`SQLite is embedded in statememoryd`) + three expected headless `observation_coverage.limitations` (`core-desktop-session`: `unavailable` / `environment-values-not-collected`, `core-storage`: `degraded` / `retained-hardware-evidence`, `path`: `unknown` / `coverage-not-recorded`) | `PASS` *(Non-Blocking)* |
| Verified `backup` & `restore --allow-replace` over corrupt DB | `backup` `413,696 B` (`durability_confirmed=true`); `restore --allow-replace` `status="success"`, `durability_confirmed=true`, `rollback_kind="raw_file_copy_unverified"`; exact row parity (`events: 148 -> 148`, `v2_events: 69 -> 69`) | `PASS` |
| Post-restore `doctor` integrity validation | `doctor-post-restore.json`: `7` checks `"ok"` (`sqlite_integrity="ok"`: `"PRAGMA integrity_check passed"`), zero `"error"` checks; top `status="degraded"` solely from optional `dependency_sqlite3` warning (non-blocking) | `PASS` *(Non-Blocking)* |
| Upgrade, automatic rollback & uninstall contracts | `rollback` restored exact `4dcfafb...` SHA-256; default `uninstall` preserved history (`true`); `--purge-data` preserved human note (`true`) | `PASS` |

---

## 6. Decision 03 (`DP-17`) — `SM07-F01` Resolution, Separated Clean/Negative-Control Verification & Owner Vault Preparation

Five synthetic Obsidian vaults were materialized under `<qual-user-home>/StateMemory-Qualification-07/vaults/` during real-host qualification, and an independent sanitized owner-readable snapshot (`/tmp/statememory-07-dp17-inspect/`, `134` files, `0/0/0` privacy scan) was prepared without altering `<qual-user>` (`0750`) permissions or accessing production data:

| Synthetic Vault | Profiles / Projects | Clean-Vault `vault-verify` | Negative-Control `vault-verify` | Markdown Files | Max Hub (`< 300`) | Special Assertions | Interactive Obsidian (`DP-17`) |
| :--- | :--- | :---: | :---: | :---: | :---: | :--- | :---: |
| `core-only` | `core` (`0` projects) | `clean` (`5/5` md) | — | `5` | `2`–`5` | Developer pages omitted | `OWNER_ACCEPTANCE_REQUIRED` |
| `core-developer` | `core, developer` (`4` repos) | `clean` (`19/19` md, before human negative-control note) | `errors` (`1` expected issue: missing frontmatter on unmanifested `Human-Unmanifested.md`; `0` broken wikilinks) | `20` | `19`–`34` | `human_preserved_ok=true`; `SM07-F01` resolved (no defect) | `OWNER_ACCEPTANCE_REQUIRED` |
| `ai-disabled` | `core, developer` (`2` repos) | `clean` (`17/17` md) | — | `17` | `15`–`30` | `privacy_revocation_ok=true` (AI omitted & revocation verified) | `OWNER_ACCEPTANCE_REQUIRED` |
| `empty-collection` | `[]` (`0` repos) | `clean` (`0/0` md) | — | `0` | `0` | Remains empty | `OWNER_ACCEPTANCE_REQUIRED` |
| `high-volume-35-projects` | `core, developer` (`35` repos) | `clean` (`50/50` md) | — | `50` | `11`–`57` | `exceeds_graph_cliff_300=false`, bounded volume callout + `Projects.base` verified | `OWNER_ACCEPTANCE_REQUIRED` |

- **`SM07-F01` Resolution (`SM07-CHIEF-EVIDENCE-REVIEW-02` — Resolved Without Product Changes):**
  - Empirical reproduction (`v2/verification/07/investigate-sm07-f01.py`, `v2/verification/07/evidence/sm07-f01-investigation.json`) classified all four Chief criteria: (1) generated-content idempotency defect: **NO**; (2) legitimate observation/timestamp changes: **YES**; (3) expected human preservation behavior: **YES**; (4) incorrect harness comparison/fixture separation: **YES**.
  - Under live wall-clock `reconcile` (`+1.2s`, no `--observed-at`), `22` of `28` files under `Generated/` updated solely live UTC observation/verification timestamps (`sm_observed_at`, `sm_last_verified`, `Last scan`, `Last attempt`, `last_verified_at`, `generated_at`, manifest `updated_at`) and manifest `sha256` entries (`0` non-timestamp semantic diffs); `6` files stayed byte-identical.
  - Under deterministic `--observed-at 2026-12-07T19:45:00Z` (`+1.2s`), **`27/27` content files** (including `Start Here.md` and all `19` managed `.md` notes) stayed **100% byte-identical**, and only `.statememory-manifest.json` updated its single top-level `updated_at` timestamp line.
  - Clean-vault (`status: "clean"`, `19/19` valid Markdown) and negative-control (`Human-Unmanifested.md` preserved byte-identical, single expected missing-frontmatter report, `0` broken wikilinks) evidence are recorded separately in `sm07-f01-investigation.json` and `dp17-owner-vaults-manifest.json`.
- **`SM07-F02` Resolution (`SM07-CHIEF-DP17-FINDINGS-01` — `Projects.base` Filter Syntax & Project Scope Fix):**
  - Root cause: `v2/src/vault_provision.rs` (`projects_base_content()`) emitted `- 'sm_type == "project" or sm_type == "project-dashboard"'`. Obsidian Bases expression syntax does not accept bare `or` (yielding `0` results in native Obsidian) and included `project-dashboard`.
  - Fix: changed line 106 to `- 'sm_type == "project"'`, matching `Runtimes.base` symmetry and project-only scope; added unit regression `vault_provision::tests::projects_base_uses_valid_obsidian_filter_for_projects_only` (`RED-07-SM07F02.log`: `0 passed; 1 failed` -> `GREEN-07-SM07F02.log`: `5 passed; 0 failed`, `cargo fmt --check`, strict `clippy`, `manifest_safety` `23/23`, `visual_knowledge_03c05` `29/29`).
  - Post-`SM07-F02` release binary (`target-dp17/release/statememoryd`, `8,123,528` B, SHA-256 `02d4dd5479c6de4c01221138097111b6ed048663d9366e24676d76d7e6867849`) verified `4` matching project notes in `core-developer` and `35` matching project notes in `high-volume-35-projects`; native Obsidian verification awaits owner `DP-17` retest.
- **`SM07-F03` Resolution (`SM07-CHIEF-DP17-FINDINGS-01` / `SM07-CHIEF-DP17-FINAL-REVIEW-01` — Writable Inspection Copies & Historical `EACCES` Closure):**
  - Root cause: earlier v1 inspection copies (`dp17-owner-vaults-v1-readonly-manifest.json`) set `Generated/` and `Notes/` to `chmod 0444/0555`, causing `EACCES` when Obsidian persisted layout/save state to `.canvas`/`.base` files.
  - Closure: regenerated fresh writable owner-owned synthetic vaults (`0755`/`0644`, `0/0/0` privacy scan) at `/tmp/statememory-07-dp17-inspect/` while preserving `<qual-user>` (`0750`) and production data untouched; historical `EACCES` notifications were strictly inspection-copy permission artifacts with zero product-code defect.
- **`SM07-F04` Resolution (`SM07-CHIEF-DP17-FINAL-REVIEW-01` — Obsidian Serialization Compatibility, Documented Operational Limitation):**
  - Semantic investigation (`v2/verification/07/investigate-sm07-f04.py`, `sm07-f04-serialization-investigation.json`) against Obsidian `1.15.1`-modified files proved `0` semantic differences: `Computer Map.canvas` (`2,683 B -> 1,929 B`, `json.loads` equal `True`, tab-indented edges-first compact objects) and `Views/Projects.base` / `Views/StateMemory.base` (`521 B -> 503 B`, `1,885 B -> 1,821 B`, YAML structure equal `True`, outer quotes stripped).
  - Manifest ownership impact (`v2/src/generated_manifest.rs:1840-1850`): strict raw SHA-256 parity preserves Obsidian-reformatted `.canvas`/`.base` files fail-closed as `HumanModifiedGeneratedFile`, blocking automatic updates to those view templates until manually removed/reset and reconciled.
  - Privacy revocation verification (`core+developer` -> `core` post-Obsidian): all sensitive developer evidence (`Projects/Dashboard.md`, `Projects/Details/*.md`, unmodified `Views/Runtimes.base`, and `developer` JSON exports) was deleted/disabled cleanly (`overall_status="healthy"`, `persisted=true`); static query/navigation templates (`Views/Projects.base`, `Views/StateMemory.base`, `Computer Map.canvas`, containing zero private project data) remained preserved with an explicit `privacy_conflicts` entry (`disabled_profile_preserved_in_human_file`).
  - Disposition: **Documented Operational Limitation (Developer Preview)** preserving protected `v2/src/generated_manifest.rs`, accepted tests (`attribution_visibility_02b`, `obsidian_semantics`), and the dependency/feature freeze. Operator refresh workflow: remove a preserved `.canvas`/`.base` view file and re-run `statememoryd reconcile`.
- **Interactive Acceptance (`DP-17` — `PASS` on Native Obsidian `1.15.1`):** Owner verified all `5` synthetic vaults natively in Obsidian `1.15.1` (`core-developer` `4/4` projects, `high-volume-35-projects` `35/35` projects + graph, `Computer Map.canvas`, `StateMemory.base`, `Runtimes.base`, `core-only` reduced scope, `ai-disabled` developer visibility, `empty-collection` empty graph). `SM07-F02` accepted interactively; `SM07-F03` resolved; `SM07-F04` documented.
- **Final Candidate Binary Identity Reconciliation:**
  - Decisions 02 & 04 real-host binary (`target-bench/release/statememoryd`): `8,123,592` B, SHA-256 `4dcfafb4f23bd15e03484d7b8f8393302483fda254bc67e59122c21a69ad5ec7` (preserved untouched).
  - Final candidate post-`SM07-F02` binary (`target-dp17/release/statememoryd`): `8,123,528` B, SHA-256 `02d4dd5479c6de4c01221138097111b6ed048663d9366e24676d76d7e6867849` (differs strictly by the 1-line `Projects.base` filter fix + unit test in `v2/src/vault_provision.rs`, verified natively in Obsidian `1.15.1` and across exact-commit qualification).
