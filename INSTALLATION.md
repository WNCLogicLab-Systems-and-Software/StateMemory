# StateMemory — Installation Guide

> **StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.** Source-available under PolyForm Noncommercial 1.0.0 — **not** OSI-approved open source. Not a production release and not general availability (GA). The live engine is the Rust `v2/` daemon/CLI binary `statememoryd`, built from source; the frozen Python `src/statememory/` + `tests/` is a regression oracle, not the live engine.

**Evidence labels:** **Verified** = checked against candidate source or a recorded verification run. **Attested but unverified** = stated in a prior qualification record, not independently re-checked here. **Unverified** = checked and not established — do not act on it as fact. **No access** = a surface that could not be reached.

**Product promise:** "Know what changed since your project last worked." StateMemory is observation-only: it records bounded evidence about your computer, development environment, projects, runtimes, and toolchains. It does not repair anything, manage packages, or take actions on your behalf.

> **Important — source-only distribution:** no prebuilt downloadable binary is distributed. Build `statememoryd` locally from this source tree (see §2), distinguish locally built qualification binaries from the source distribution, and review [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md) before relying on any step. If anything below disagrees with the binary you build, stop and report it through the channel that supplied you this preview.

---

## 1. Supported scope

| Item | Status |
|---|---|
| Operating system | Non-root Linux only (Verified — candidate `v2/README.md`, `docs/v2/INSTALLATION_PROVISIONING_05_CONTRACT.md`; real-host evidence is Kubuntu/ext4, non-root) |
| User | Ordinary non-root user. Root (`UID 0` / `sudo`) is explicitly refused by `install`, `setup`, `service`, `rollback`, `uninstall`, and the install wrapper (Verified) |
| Required tool | `git` must be present; missing `git` or a non-Linux OS is rejected cleanly by `preflight` (Verified) |
| User systemd | Optional. Full service/timer operation when user systemd is available; standalone/headless/container Linux without user systemd is supported via direct `reconcile` / `observe` (Verified) |
| Obsidian | Optional. Works with or without Obsidian; `--no-obsidian` gives plain Markdown/`.base`/`.canvas` views without `.obsidian/` (Verified) |
| Windows / macOS | **Not supported. Not in scope.** Do not attempt to install there (Verified) |
| Fleet correlation, automatic repairs | **Not in scope** (Verified) |

**No universal platform, security, or automatic-diagnostic-accuracy claims are made.** StateMemory reports evidence; its diagnostic output states `causation: not-inferred` (Verified — candidate `v2/README.md`).

## 2. Prerequisites

- A non-root Linux user account.
- `git` installed.
- Rust toolchain (`rustc` / `cargo` >= 1.80) to build the `statememoryd` binary from source:

```bash
cargo build --manifest-path v2/Cargo.toml --release --locked
```

**Source-only distribution:** no downloadable prebuilt binary is distributed for StateMemory 2.0.0-alpha.0. Do not download binaries from unverified URLs, registries, or third parties. Any locally built binary (including a locally built qualification binary) is distinct from the source distribution; see [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md) for qualification status.
- Optional: Obsidian, if you want the Obsidian vault views; optional: Ollama on loopback, if you want local-AI evidence. Neither is required for core observation, and core needs no remote AI account.

## 3. Before you install — check your environment

Run preflight first. It validates paths, symlinks, and isolation, and reports a support status (`supported_linux_systemd`, `supported_linux_standalone`, `unsupported_root`, or `unsupported_environment`) (Verified — exact flags from candidate `v2/src/cli.rs` `usage()`):

```bash
statememoryd preflight [--prefix PATH] [--config PATH] [--unit-dir PATH] [--format json|text]
```

If preflight reports `unsupported_root` or `unsupported_environment`, stop — do not work around it. Fix the cause (run as a non-root user; install `git`; use Linux) and re-run preflight.

## 4. Install

The installer is the `statememoryd install` subcommand; a thin offline bootstrap wrapper `v2/tools/install_statememory.sh` delegates directly to it (Verified — wrapper source in the candidate). Exact flags, from candidate `v2/src/cli.rs` `usage()` (Verified):

```bash
statememoryd install [--binary PATH] [--prefix PATH] [--config PATH] [--database PATH] \
  [--projects-root PATH] [--vault PATH] [--generated-root PATH] [--unit-dir PATH] \
  [--interval-minutes N] [--profile LIST] [--enable-developer] [--acknowledge-privacy] \
  [--no-obsidian] [--no-systemd] [--init-db] [--dry-run] [--format json|text]
```

What `install` does:

1. Refuses root.
2. Runs preflight path/symlink/isolation validation and cleans stale `.statememory-install-stage-*` staging directories.
3. Verifies the staged binary via `<staged> version`.
4. Installs to `<prefix>/libexec/logiclab-statememory/statememoryd` (mode `0o700`) and creates the launcher symlink `<prefix>/bin/statememoryd`. Default prefix is `~/.local` (Verified — candidate `v2/src/install.rs` `default_prefix`), so the default install lands at `~/.local/libexec/logiclab-statememory/statememoryd` with a launcher at `~/.local/bin/statememoryd`.
5. Initializes private config (`0o700` directory / `0o600` file) with Core-only defaults (`["core"]`, `first_run_notice_acknowledged: false`). Default config path is `~/.config/logiclab/statememory/config.json` (or `$XDG_CONFIG_HOME/logiclab/statememory/config.json`); default database is `~/.local/state/logiclab/statememory/statememory.db` (or under `$XDG_STATE_HOME`) (Verified — candidate `v2/src/config.rs`).
6. Optionally creates user systemd units — **created disabled and not started** (`enabled: false`, `started: false`). The installer never enables or starts units automatically, and generates the units dynamically at install time; see §6.
7. Optionally provisions a vault (`--vault`, `--no-obsidian`).

Defaults you do not need to pass: `--interval-minutes` defaults to 15 (Verified — candidate `v2/src/cli.rs`); the timer uses `OnUnitInactiveSec=15min` (Verified — candidate `v2/src/systemd.rs`).

**First run — the recommended sequence** (Verified):

```bash
# 1. Install (core-only by default; nothing is collected yet — see §5)
statememoryd install

# 2. Review what would be collected before consenting
statememoryd privacy --format text

# 3. Acknowledge the privacy notice and enable the Developer profile (only if you want it)
statememoryd setup --enable-developer --acknowledge-privacy

# 4. Point StateMemory at approved project folders only
statememoryd setup --projects-root <DIR>

# 5. Start it (systemd) — or run standalone (see §6)
statememoryd service enable && statememoryd service start

# 6. After an initial reconciliation, record a known-good checkpoint
statememoryd project-checkpoint --project <NAME> --success-source build-and-tests-passed

# 7. View changes and diagnostics
statememoryd project-diagnose --project <NAME> --format text
statememoryd history --events --format text
statememoryd doctor --format text
statememoryd computer-map --format text
```

**Notes on the exact flags above (Verified from candidate `v2/src/cli.rs` `usage()`):**

- `statememoryd project-checkpoint --project NAME [--config PATH] [--profile LIST] [--database PATH] [--format json|text] (--success-source explicit-user|build-passed|tests-passed|build-and-tests-passed [--observed-at RFC3339] | --latest | --diff-latest | --list [--limit N])`
- `statememoryd project-diagnose --project NAME [--config PATH] [--profile LIST] [--database PATH] [--checkpoint-id ID] [--limit N] [--pre-failure-window-minutes N] [--format json|text]` — valid pre-failure windows are 1–10,080 minutes.
- `statememoryd history [--database PATH] [--config PATH] [--profile LIST] (--summary | --events [--since RFC3339] [--until RFC3339] [--limit N] [--project NAME] [--include-global-context]) [--format json|text]`
- `statememoryd doctor [--database PATH] [--config PATH [--profile LIST]] [--format json|text]`

**Dry run first:** `statememoryd install --dry-run` and `statememoryd service <action> --dry-run` are supported. Use them before changing anything. See [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md) for qualification scope and pending smoke-test disclosures.

## 5. First-run consent — nothing is collected until you say so

- Fresh installs default to the **core profile only** (`["core"]`), with `first_run_notice_acknowledged: false` (Verified).
- Observation requires acknowledgement plus consent coverage: `first_run_notice_acknowledged` and `consented_profiles` in `config.json`. Scope expansion without `--acknowledge-privacy` **fails closed without modifying `config.json`** (Verified).
- Empty collection is supported: setting `"profiles": []` halts all collection (Verified — candidate `v2/src/config.rs` disclosure text).
- Observation consent is **not** export consent. Producing bounded AI-readable context requires a separate explicit authorization per export (`statememoryd ai-context --project NAME --authorize-export`) (Verified — candidate `v2/src/cli.rs`).
- There is **no automatic expiry** of retained evidence. The database retains historical observations across profile changes and after a profile is disabled, until explicitly removed. Disabling a profile stops future collection; its retained evidence is hidden from ordinary outputs, not deleted. (Verified — candidate `v2/src/config.rs` disclosure text.)
- Human-authored and human-modified notes are **preserved** even by authorized purge operations. If privacy revocation reports a preserved human-file conflict, inspect and handle that specific file yourself.

## 6. Service and timer setup

Exact command (Verified — candidate `v2/src/cli.rs` `usage()`):

```bash
statememoryd service <status|enable|disable|start|stop|restart> \
  [--config PATH] [--unit-dir PATH] [--runtime-dir PATH] [--systemctl PATH] \
  [--dry-run] [--format json|text]
```

Unit names (Verified — candidate top-level `README.md` and `v2/src/systemd.rs`):

- `logiclab-statememory-observer.service` — resident observer; runs `statememoryd observe`.
- `logiclab-statememory-scan.service` — periodic command; its `ExecStart` invokes `statememoryd reconcile` (the historical `scan` name is retained for compatibility).
- `logiclab-statememory-scan.timer` — fires every 15 minutes by default (`OnActiveSec=1min`, `OnUnitInactiveSec=15min`).

The installer creates these units dynamically at install time (see §4, step 6). If user systemd is unavailable or you prefer standalone mode, run `statememoryd reconcile` / `observe` directly.

Check status with the tools you already know (Verified — candidate top-level `README.md`):

```bash
systemctl --user status logiclab-statememory-observer.service --no-pager -l
systemctl --user status logiclab-statememory-scan.timer --no-pager -l
systemctl --user cat logiclab-statememory-scan.service | grep '^ExecStart='
```

**Without user systemd** (standalone / headless / container Linux): run `statememoryd reconcile` for a periodic cycle and `statememoryd observe` for the resident observer directly (Verified). Reconcile is the accepted live timer target and the normal periodic composition command (Verified — candidate `v2/README.md`).

**Attested but unverified / NOT_RUN:** real-host `systemctl --user daemon-reload`, `enable`, `start`, `restart`, `stop`, and timer firing on a real host were **not run** in the isolated qualification environment; interactive login-shell `PATH` verification for `~/.local/bin/statememoryd` was also **not run**. Treat service activation on your machine as the first real-host check, and verify with `statememoryd service status` and `statememoryd doctor` afterwards (see §7).

Useful standalone checks (Verified — candidate `v2/src/cli.rs` `usage()`):

```bash
statememoryd version
statememoryd status [--config PATH] [--database PATH] [--coverage [--profile LIST]] [--format json|text]
statememoryd doctor [--database PATH] [--config PATH [--profile LIST]] [--format json|text]
statememoryd reconcile --dry-run
statememoryd core-preview
```

## 7. Verification that the install worked

After install and first start, confirm all of the following. Anything that fails is a real finding — record it and stop before relying on the install:

1. `statememoryd version` reports version `2.0.0-alpha.0` (Verified — candidate `v2/README.md`).
2. Running `statememoryd` with no arguments prints an identity line including `authority=observation-only` and `profiles=core` (Verified — candidate `v2/src/main.rs`).
3. `statememoryd privacy --format text` shows the profiles you consented to and no others (Verified).
4. `statememoryd service status` shows the observer and timer in the state you set (Verified).
5. `statememoryd doctor --format text` reports healthy. **Attested:** in real-host qualification, doctor was degraded only for the absent optional `sqlite3` executable; embedded integrity checks were OK. A degraded doctor for that reason alone is the known, expected result — anything else needs investigation.
6. `statememoryd reconcile` completes and publishes `current-v1.json` (compatibility) and `current-v2.json` (normalized evidence) under `~/.local/state/logiclab/statememory/export/` (Verified — candidate top-level `README.md`).
7. `statememoryd computer-map --format text` renders without error (Verified — candidate `v2/README.md`).

### Qualification scope notes (REL-01 / REL-02)

- **REL-01 — locally built binaries differ across builds:** the earlier real-host-qualified binary and post-fix release binary are distinct prior build identities. Any locally built qualification binary is distinct from the source distribution and covers only the exact recorded build identity and test scope.
- **REL-02 — limited host/duration evidence:** qualification evidence is Kubuntu/ext4, non-root, limited duration only. There is no GA or cross-distro guarantee. Other Linux distributions, filesystems, or desktop environments are **Unverified**.

## 8. Rollback

If a new install misbehaves, roll back to the previous installed binary and units. Exact command (Verified — candidate `v2/src/cli.rs` `usage()`):

```bash
statememoryd rollback [--prefix PATH] [--unit-dir PATH] [--format json|text]
```

Rollback behavior:

- Installing a new binary snapshots the previous one under `.rollback/` (previous binary, unit backups at `0o600`, SHA-256 `rollback-manifest.json` including `absent_units` / `units_tracked`).
- Rollback validates every rollback binary and unit backup **before** mutating any installed artifact.
- Re-running `install` with an identical binary digest skips rewriting the binary and identical unit files, and preserves existing `config.json` and SQLite history. On failure it never deletes pre-existing binaries, launchers, units, configuration, or database history.
- Deliberate manual privacy revocations survive subsequent manual rollbacks. Rolling back does **not** undo a privacy revocation.

## 9. Uninstall

Exact command (Verified — candidate `v2/src/cli.rs` `usage()`):

```bash
statememoryd uninstall [--prefix PATH] [--config PATH] [--database PATH] \
  [--generated-root PATH] [--unit-dir PATH] [--purge-data] [--remove-config] \
  [--confirm-destructive TOKEN] [--dry-run] [--format json|text]
```

**Default uninstall is non-destructive (Verified):**

- Removes only the installed binary, `.rollback/`, the StateMemory launcher symlink (never foreign files/symlinks), and the three StateMemory user units.
- **Strictly preserves** `statememory.db`, backups, `config.json`, `projects.json`, and `Vault/Generated/` — your history and human notes survive uninstall by default.
- Refuses while an active resident lock or operation lock is held on the database path. Stop the service first (`statememoryd service stop`), then uninstall.

**Destructive options — explicit authorization required (Verified):**

- `--purge-data` and `--remove-config` fail closed unless `--confirm-destructive uninstall-purge-statememory` is provided.
- Even when authorized, human-authored and human-modified notes are preserved; `--purge-data --dry-run` previews exactly which managed files under the generated root would be removed alongside preserved human/unmanaged entries. **Always run `--dry-run` first and read the preview.**
- A separate destructive command exists for database/generated data: `statememoryd purge --confirm-purge statememory [--database PATH] [--generated-root PATH]` (Verified — candidate `v2/src/cli.rs` `usage()`). It requires the literal token `statememory` (or `all`). **Unverified:** whether `--confirm-purge all` is a supported, intended value for end users — the source accepts it, but no user-facing guidance for it was found; treat `statememory` as the only documented value and do not use `all` without owner confirmation.

## 10. What is NOT supported

- Windows, macOS, or any non-Linux OS.
- Running as root or under `sudo` (explicitly refused).
- Installing without `git` (rejected by `preflight`).
- Automatic repair, package management, or any action on your behalf — StateMemory is observation-only.
- Automatic diagnostic accuracy: diagnostics are evidence groups with `causation: not-inferred`, never a ranked cause.
- Using the frozen Python V1 copy as the live engine — it is a regression oracle only.

## 11. Security reporting

**Intended route: GitHub private vulnerability reporting on the public repository — not yet live until enabled and verified.** Until the route is enabled and verified, report a suspected security issue privately to the party who supplied you this preview, through the channel they gave you, and do not post it publicly. See [SECURITY.md](SECURITY.md). Do not invent an unverified route.

## 12. License

StateMemory is source-available under **PolyForm Noncommercial 1.0.0** — **not** OSI open source (`license = "PolyForm-Noncommercial-1.0.0"` in `v2/Cargo.toml`, `publish = false`). Commercial use requires a separately agreed grant. The license text controls permitted purposes.

*StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.*
