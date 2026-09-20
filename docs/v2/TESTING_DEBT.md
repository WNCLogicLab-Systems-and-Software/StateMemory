# StateMemory V2 — Offline Verification Ledger

Status: **Active while GitHub Actions capacity is unavailable**

StateMemory V2 development may continue without GitHub-hosted CI, but no unverified Rust slice is promoted silently. This ledger is the authoritative testing debt record until runner-backed CI is restored.

## Verification policy

During offline-verification mode:

1. Python V1 on `development` remains behavioral authority.
2. The Rust V2 PR remains draft.
3. New code may be implemented after static review.
4. Every substantial slice must add or extend automated tests in the repository.
5. No V2-only Core/Desktop/Gaming expansion should be treated as production-ready until the accumulated local bundle passes.
6. The active V1 user service must not be switched to Rust.
7. GitHub-hosted CI is manual-only to avoid consuming unavailable/limited Actions capacity.

## Last runner-backed green baseline

The Rust foundation previously received a real GitHub-hosted runner and passed:

- Rust formatting;
- locked dependency resolution/check;
- Rust test suite;
- `statememoryd` identity smoke.

That green baseline predates the bulk of runtime/APT/full-scan/live/resident/CLI parity work.

Everything listed below must therefore be considered **implemented but awaiting current-head verification**.

## Accumulated verification debt

### Rust compile/tooling

- [ ] `cargo fmt --check`
- [ ] `cargo check --locked`
- [ ] `cargo test --locked`
- [ ] `cargo build --locked`
- [ ] `cargo clippy --locked --all-targets -- -D warnings` when Clippy is available

### Contract and persistence

- [ ] V1 schema-v3 database initialization/migration tests pass
- [ ] deterministic event identity remains idempotent
- [ ] observed-state and coverage round trips pass
- [ ] BEAR source-event duplicate handling passes
- [ ] reused BEAR event ID with changed payload is rejected
- [ ] secret-prone BEAR fields never persist
- [ ] snapshot/live/BEAR protocol fixture tests pass
- [ ] `current-v1.json` remains bounded and V1-valid
- [ ] private filesystem permissions remain correct

### Runtime/developer collectors

- [ ] PATH runtime inventory tests pass
- [ ] runtime aliases deduplicate by resolved executable
- [ ] nvm inventory discovers multiple installed Node versions
- [ ] uv Python inventory passes
- [ ] rustup toolchain inventory passes
- [ ] failed version probes retain only sanitized status
- [ ] project-local Python environments remain distinct from base Python
- [ ] stable runtime identity/reconciliation tests pass
- [ ] PATH deactivation does not fabricate uninstall/removal history
- [ ] project descriptor fingerprint tests pass
- [ ] bounded runtime requirements extraction passes
- [ ] targeted refresh works for projects, descriptors, project venvs, nvm, uv and rustup

### APT/package history

- [ ] rotated APT log ordering passes
- [ ] plain/gzip APT history reading passes
- [ ] install/upgrade/remove/purge parser tests pass
- [ ] reconstructed import is idempotent
- [ ] history cutoff filtering passes
- [ ] dry-run creates no database
- [ ] repeated real import reports duplicate rather than adding another event

### Full scan and snapshot behavior

- [ ] one-shot `statememoryd scan` completes on a fixture project tree
- [ ] scan produces `current-v1.json`
- [ ] Python V1 protocol validator accepts the Rust-produced snapshot
- [ ] collector coverage semantics match V1
- [ ] removal reconciliation occurs only with authoritative coverage
- [ ] legacy runtime current-state migration creates no fake event
- [ ] generated revision/snapshot identity is deterministic for equivalent events

### IPC / resident service

- [ ] same-user `SO_PEERCRED` tests pass on Linux
- [ ] runtime/socket parent permissions pass
- [ ] live event server publishes complete NDJSON
- [ ] internal fields do not cross the live wire
- [ ] bounded queue drops a slow client without blocking publication
- [ ] BEAR provenance server handles persisted/duplicate/rejected ACKs
- [ ] resident observer routes inotify → debounce → targeted refresh → durable event
- [ ] project topology change rebuilds watches
- [ ] SIGINT/SIGTERM shuts observer and sockets down cleanly
- [ ] explicit runtime-directory service test leaves no stale socket

### CLI / deployment

- [ ] no-argument daemon identity smoke passes
- [ ] `statememoryd help` passes
- [ ] `statememoryd scan --dry-run` creates no database, snapshot, or generated output
- [ ] `statememoryd scan` passes
- [ ] `statememoryd reconstruct-apt --dry-run` passes
- [ ] `statememoryd history --summary` matches V1 aggregate counts
- [ ] `statememoryd observe` startup/shutdown passes
- [ ] `statememoryd systemd-install --dry-run` writes nothing
- [ ] real systemd install writes exactly the three approved user units
- [ ] installer never calls `systemctl`, `sudo`, enable or start

### V1 regression + V1↔V2 parity

- [ ] complete Python V1 pytest suite still passes
- [ ] shadow comparator can run V1 and V2 against the same project tree
- [ ] shadow comparator reports no unexpected snapshot differences
- [ ] any intentional V2 differences are documented and versioned rather than silently accepted
- [ ] representative fixture comparison covers project/Git/runtime/environment data
- [ ] representative real-workstation comparison is performed before promotion

## One-command local verification

Run from the repository root:

```bash
bash v2/tools/verify_local.sh
```

The script intentionally runs as many checks as possible instead of stopping after the first failure.

Results are written to:

```text
v2/verification/<UTC timestamp>/
├── report.txt
├── summary.tsv
├── result.json
└── per-step *.log files
```

The `v2/verification/` directory is ignored by Git.

A successful run should finish with:

```text
SUMMARY PASS=<n> FAIL=0 SKIP=<n>
```

A skip is acceptable only when the report explains an optional missing tool such as Clippy or pytest. Critical Rust build/test/parity steps must not be skipped for promotion.

## Suggested command on Austin's Kubuntu workstation

```bash
git checkout v2/rust-foundation
git pull
bash v2/tools/verify_local.sh
```

If Cargo is unavailable, install/activate the existing Rust toolchain first and rerun the same command. Do not switch the systemd service to V2 as part of this verification.

## Restoring GitHub Actions later

The V2 workflow is intentionally set to manual-only while hosted Actions capacity is constrained.

When hosted CI is available again, restore automatic PR execution by adding the `pull_request` trigger back to:

```text
.github/workflows/statememory-v2-rust.yml
```

Then trigger a run against the current V2 head and require:

1. format/check/test/build;
2. daemon smoke;
3. V1↔V2 shadow snapshot parity;
4. zero uncommitted rustfmt diff.

Only after a current-head green run plus successful local/real-workstation shadow comparison should PR #3 move out of draft.

## Promotion rule

StateMemory V2 is **not promoted because it has more features**.

It is promoted only when:

- V1 behavior is preserved where required;
- all privacy/authority boundaries remain intact;
- current-head Rust verification passes;
- V1 regression passes;
- V1↔V2 shadow differences are understood;
- V2 has been run in parallel without damaging V1 state;
- the service switch is explicit and reversible.
