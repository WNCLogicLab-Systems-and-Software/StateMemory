# StateMemory Installation and Provisioning Contract (Assignment 05, SM05-ANTIGRAVITY-01)

## 1. Existing Capability Inventory vs. Assignment 05 Additions

### Preserved Upstream & Baseline Capabilities
- **Configuration & Consent (`v2/src/config.rs`, `v2/src/authorization.rs`):** XDG-aware default paths (`STATEMEMORY_*` overrides), Core-only default when `"profiles"` is omitted (`["core"]`), explicit zero-collection (`[]`), fail-closed `enforce_privacy_consent` requiring `first_run_notice_acknowledged` and `consented_profiles`, `privacy_disclosure_summary` / `privacy_disclosure_json`, `save_observer_config` atomic config persistence, and `assert_dev_isolation` production path protection.
- **Database Initialization & Lifecycle (`v2/src/storage.rs`, `v2/src/v2_storage.rs`, `v2/src/doctor.rs`):** Non-symlink, `O_NOFOLLOW`, `0o600`/`0o700` transactional SQLite initialization/upgrade, bounded doctor integrity checks, atomic backup/restore with destination identity continuity (`04-F01`–`04-F04`).
- **Vault Provisioning & Ownership (`v2/src/vault_provision.rs`, `v2/src/generated_manifest.rs`, `v2/src/generated_cleanup.rs`):** `statememoryd vault-init` (including `--no-obsidian`), `vault-verify`, manifest-backed non-overwriting generation under `Generated/`, human-owned `Notes/` and `Attachments/`, and `safe_purge_generated_directory`.
- **Service Control & Operations (`v2/src/control_server.rs`, `v2/src/resident_service.rs`, `v2/src/systemd.rs`):** Resident `observe` daemon, periodic `reconcile`, `pause`/`resume` IPC over `control.sock`, and non-activating user-systemd unit rendering.

### Assignment 05 Defect Remediations & Provisioning Additions
- **Confirmed Defect `05-D01` (`v2/src/systemd.rs`):** Hardened `install_user_units` / `install_user_units_with_config` and added `remove_user_units` to enforce `assert_dev_isolation`, `..` traversal rejection, symlinked ancestor/directory/leaf rejection, ownership validation, optional `--config` quoting in unit `ExecStart`, and atomic `NamedTempFile` writes that skip identical rewrites.
- **Confirmed Defect `05-D02` (`v2/src/cli.rs`):** Added `assert_dev_isolation` enforcement directly to `execute_vault_init` (`vault_root` and `vault_root/Generated`) so `--vault` / `--target` cannot bypass isolation guards.
- **Confirmed Defect `05-D03` (`v2/src/cli.rs`):** Hardened `execute_purge` to validate `validate_no_symlink_ancestors`, regular-file `symlink_metadata`, and current-user ownership across `database_path`, `-wal`, and `-shm` before unlinking any database artifact.
- **Lifecycle Engine & CLI (`v2/src/install.rs`, `v2/src/cli.rs`, `v2/src/cli_format.rs`, `v2/tools/install_statememory.sh`):**
  - Added `preflight`, `privacy`, `install`, `setup`, `service <status|enable|disable|start|stop|restart>`, `rollback`, and `uninstall` subcommands with `--format json|text`.
  - Added thin non-root offline bootstrap wrapper `v2/tools/install_statememory.sh` delegating directly to `statememoryd install`.

---

## 2. Seven-Step Developer Edition Installation Journey

1. **Install StateMemory (`statememoryd install` / `v2/tools/install_statememory.sh`):**
   - Refuses `UID 0` (root). Runs preflight path/symlink/isolation validation, cleans stale `.statememory-install-stage-*` staging directories, verifies the staged binary via `<staged> version`, installs to `<prefix>/libexec/logiclab-statememory/statememoryd` (`0o700`), creates launcher symlink `<prefix>/bin/statememoryd`, initializes private config (`0o700` dir / `0o600` file) with Core-only defaults (`["core"]`, `first_run_notice_acknowledged: false`), optionally creates user systemd units (`enabled: false`, `started: false`) and optional vault (`--vault`, `--no-obsidian`).
2. **Review Privacy Settings (`statememoryd privacy --format text`):**
   - Displays configured/default profiles (`core` hardware/OS only by default), SQLite retention behavior, export/view locations, disabled-profile hiding rules, and `unconsented_profiles`.
3. **Select Developer Edition Functionality (`statememoryd setup --enable-developer --acknowledge-privacy`):**
   - Explicitly records `"first_run_notice_acknowledged": true` and `"consented_profiles": ["core", "developer"]` atomically in `config.json`. Scope expansion without `--acknowledge-privacy` fails closed without modifying `config.json`.
4. **Select Approved Project Folders (`statememoryd setup --projects-root <DIR>`):**
   - Sets `projects_root` (and optional `--vault` with or without `--no-obsidian`) atomically without fabricating project records outside the approved folder.
5. **Start StateMemory (`statememoryd service enable && statememoryd service start`, or standalone `reconcile` / `observe`):**
   - Explicitly enables/starts `logiclab-statememory-observer.service` and `logiclab-statememory-scan.timer` when user systemd is available, or runs `statememoryd reconcile` / `statememoryd observe` directly in standalone/container environments. `statememoryd service status` checks both systemd unit states and resident `control.sock` state.
6. **Create First Known-Good Checkpoint (`statememoryd project-checkpoint --project <NAME> --success-source build-and-tests-passed`):**
   - Captures normalized V1+V2 known-good project baseline after initial reconciliation.
7. **View Changes and Diagnostic Information (`statememoryd project-diagnose --project <NAME> --format text`, `history --events --format text`, `doctor --format text`, `computer-map --format text`):**
   - Renders bounded chronological diagnostics (`causation: not-inferred`), change history, and administrative health reports.

---

## 3. Supported and Unsupported Environment Matrix

| Environment | Preflight `support_status` | Capabilities & Limits | Qualification Tier |
| --- | --- | --- | --- |
| **Desktop Linux (non-root) with user systemd & `git`** | `supported_linux_systemd` | Full install, CLI/Obsidian or `--no-obsidian` Markdown, `service enable/start/stop/restart/status`, upgrade/rollback, uninstall | Binary/CLI logic & mock-systemctl verified; **real-host `systemctl --user` activation remains `NOT_RUN` in isolated sandbox** |
| **Standalone / Headless / Container Linux (non-root) with `git`, without user systemd** | `supported_linux_standalone` | Full offline install (`--no-systemd` or non-activated units), `setup`, `reconcile`, `observe`, `project-checkpoint`, `project-diagnose`, `rollback`, `uninstall` | Natively qualified offline (including seccomp network-deny tests) |
| **Obsidian absent or `--no-obsidian`** | Either supported Linux status above | Full `Generated/` Markdown, `.base`, `.canvas`, `Notes/`, `Attachments/` without `.obsidian/`; passes `vault-verify` | Natively qualified offline |
| **Root user (`UID 0` / `sudo`)** | `unsupported_root` | Explicitly rejected by `install`, `setup`, `service`, `rollback`, `uninstall`, and `v2/tools/install_statememory.sh` | Natively qualified via synthetic UID 0 tests |
| **Missing `git` or non-Linux OS** | `unsupported_environment` | Rejected cleanly by `preflight` with actionable remediation steps | Natively qualified via `EnvironmentProbe` tests |

---

## 4. Safety, Upgrade/Rollback & Uninstall Boundaries

- **Idempotent Repeat, Failure Atomicity & Upgrade/Rollback:** Re-running `install` with an identical binary digest (`binary_action: "unchanged"`) skips rewriting the binary and identical unit files (`unchanged`), preserves existing `config.json` and SQLite history, and on failure never deletes preexisting binaries, launchers, units, configuration, or database history. Installing a new binary snapshots `.rollback/` using exclusive staging and `O_NOFOLLOW` (`previous-statememoryd`, `.rollback/units/` at `0o600`, and SHA-256 `rollback-manifest.json` including `absent_units` / `units_tracked`), verifies `<staged> version` pre-rename and `<installed> version` post-install, persists `config.json` only after binary, launcher, unit writes, and post-install verification succeed, and validates every rollback binary and unit backup before mutating any installed artifact during automatic or manual rollback. Failed transactions revert any newly modified configuration/units/launcher/binary within the transaction (or report truthful partial-install recovery failures if automatic rollback cannot complete) while deliberate manual privacy revocations survive subsequent manual rollbacks.
- **Non-Destructive Default Uninstall:** `statememoryd uninstall` refuses while an active `ResidentLock` or operation lock is held on `database_path`, removes only the installed binary, `.rollback/`, StateMemory launcher symlink (never foreign files/symlinks), and the 3 StateMemory user units, and strictly preserves `statememory.db`, backups, `config.json`, `projects.json`, and `Vault/Generated/`.
- **Explicit Destructive Authorization & Dry-Run Reporting:** `--purge-data` and `--remove-config` fail closed before deleting any artifact unless `--confirm-destructive uninstall-purge-statememory` is provided. Even when authorized, `safe_purge_generated_directory` strictly preserves human-authored and human-modified notes, and `--purge-data --dry-run` previews the exact managed files under `generated_root` planned for removal alongside preserved human/unmanaged entries.

---

## 5. Remaining Real-Host Qualification Requirements

Because Assignment 05 verification executed inside disposable offline synthetic roots without touching `~/.local`, `~/.config`, `~/Knowledge/LogicLab`, or the live user systemd manager, the following real-host checks remain **`NOT_RUN`** and are scheduled for Assignment 07:

1. Real Kubuntu host `systemctl --user daemon-reload`, `enable`, `start`, `restart`, `stop`, and `logiclab-statememory-scan.timer` firing against an authorized non-production user session or approved production rollout window.
2. Interactive Obsidian desktop GUI launch against a provisioned vault (`App.json`, `Graph.json`, `.base`, `Computer Map.canvas`).
3. Interactive login-shell `PATH` verification for `~/.local/bin/statememoryd`.
