# StateMemory Development Checkpoint

## Current candidate

- Branch: `develop/developer-preview`
- Assignment 01 baseline commit: `e6e3e30e9b8666b21642153a5ad3299c979cf54b` (implementation `437739573a0aba6177ff1cf2dfdd83232bd84dee`)
- Assignment 01B candidate (`SM-A01` – `SM-A04`): the commit created from this qualified tree (exact published `HEAD` SHA is reported at handoff)
- Previously independently reviewed candidate: `9f46f03c64ec49bdc683acd30b316f187f0a7d65`

## Active assignment

Assignment 01B — Final Generated-File Safety Corrections (`SM-A01` through `SM-A04`) following GPT's review of `e6e3e30e9b8666b21642153a5ad3299c979cf54b`. **Awaiting GPT-6.2 / Grok independent review.** No further remediation assignment is authorized until that review.

Resolved scope in Assignment 01B:

- **SM-A01 (Publication-time ownership revalidation)**: `GeneratedSession::flush` revalidates parent and leaf containment immediately before replacement, re-verifies `disk_sha256 == previous_sha256` before renaming over manifest-owned destinations (preserving intervening human edits and restoring manifest consistency), and uses atomic no-replace publication (`renameat2(..., RENAME_NOREPLACE)` on Linux with `hard_link` fallback) for previously absent targets (`uncommitted_create`).
- **SM-A02 (Temporary-file recovery ownership)**: `GeneratedSession::open` and `safe_purge_generated_root_locked` validate `.statememory-manifest.json` before any recovery mutation, failing closed with zero deletions on corrupt manifests; prefix-based temp sweeping is removed in favor of explicit `staged_temps` manifest tracking, preserving unknown `.statememory-tmp-*` files while recovering manifest-registered interrupted writes.
- **SM-A03 (Stable manifest lock ownership)**: `safe_purge_generated_root_locked` retains the managed `Generated/` directory and `.statememory-manifest.lock` across purges (removing only `.statememory-manifest.json` and syncing `Generated/` once empty of preserved entries) so concurrent purges and generators contend on the same lock-file inode.
- **SM-A04 (Durable publication error handling)**: `sync_dir` uses `O_NOFOLLOW | O_DIRECTORY` + `sync_all()` and propagates open/sync errors as `GeneratedError::Io` across manifest saves, publication directory syncs, file removal, vault creation, and purge without falsely reporting durable success.

## Last verified checkpoint (actual results, run on the implementation tree prior to this checkpoint update)

| Command | Result |
| --- | --- |
| `cargo fmt --manifest-path v2/Cargo.toml -- --check` | clean |
| `cargo clippy --manifest-path v2/Cargo.toml --locked --all-targets -- -D warnings` | clean |
| `cargo test --manifest-path v2/Cargo.toml --locked` | lib 346 passed; lifecycle_e2e 1; manifest_safety 15 (incl. multi-process lock workers); privacy_e2e 2; 0 failed |
| `env PYTHONPATH=src pytest tests/` | 156 passed |
| `bash v2/tools/verify_local.sh` | PASS=61 FAIL=0 SKIP=0 (artifacts `v2/verification/20261127T154116Z`, git-ignored) |

Note: Only this documentation file (`docs/DEVELOPMENT_CHECKPOINT.md`) was edited after running the verification suite above; all Rust and Python source/test files match the verified run verbatim.

## Open findings (canonical identifiers preserved)

| ID | Disposition |
| --- | --- |
| DP-01 – DP-03, DP-06 – DP-16 | Unchanged by this assignment; prior status stands, subject to independent review. |
| DP-04 | Remediated in Assignment 01 + Assignment 01B (`SM-A01`–`SM-A04`); **pending independent review**. |
| DP-05 | Remediated in Assignment 01 + Assignment 01B (`SM-A01`–`SM-A04`); **pending independent review**. |
| DP-17 | `OWNER_ACCEPTANCE_REQUIRED` (visual Obsidian inspection by owner). |

No claim of independent acceptance; not all findings are declared closed.

## Remaining safety limitations

- Containment walks every path component from `/` (or from the temp dir) and rejects any symlinked ancestor, so a vault under a symlinked home subdirectory is refused rather than followed.
- `.statememory-manifest.json` and `.statememory-manifest.lock` (retained across purges to preserve lock-inode identity) live inside `Generated/` and appear as non-note files to `vault-verify`.
- Locking is advisory `flock`; **non-cooperating external editors**: for previously absent targets `renameat2(RENAME_NOREPLACE)` / `link(2)` is atomic at the kernel boundary, whereas for already manifest-owned targets POSIX provides no atomic compare-existing-content-and-rename syscall — a non-cooperating external process that ignores `.statememory-manifest.lock` and mutates an owned file in the microsecond window between user-space SHA-256 revalidation and `rename(2)` (or writes via an already-open descriptor) cannot be prevented at user space. Human notes should reside outside `Generated/` (e.g., `Notes/`).
- No legacy-adoption command exists; pre-manifest vaults must be archived and regenerated (see `docs/PRODUCT_CONTRACT.md` §2.3).
- Python V1 parity conflict (V1 overwrote/unlinked unmanifested notes) is deliberately resolved in favour of preservation; documented in `docs/PRODUCT_CONTRACT.md` §3.
- Interrupted-write recovery is tested via simulated on-disk states and `sync_dir` failure injection (including permission-denied and thread-local sync hooks), not by sending `SIGKILL` to a running process mid-syscall; in-flight `.statememory-manifest.json` temp writes killed by `SIGKILL` before manifest rename leave a benign untracked `.statememory-tmp-manifest.json-*` file rather than deleting unmanifested files.

## Next authorized action

Stop. Await GPT-6.2 / Grok independent review of Assignment 01B (`SM-A01` – `SM-A04`).

## Production restrictions

Do not modify the production binary, database, config, systemd units/timer, runtime sockets, `~/Knowledge/LogicLab`, backups, BEAR/AIOS, or `demo_vault/`. Development only under `/home/dad/Projects/logiclab-statememory-dev` with `STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1` and synthetic fixtures. No `sudo`, no merge to `main`, no release, no license decision. See `AGENTS.md`.

Production evidence after qualification: binary SHA-256 `861408e42f14447209709f0bc347044d9a4b393d85351c41cac2bcf045ca65d9` (`size=5223096`, `mtime=1791317427`) unchanged; observer service and scan timer `active`; `~/Knowledge/LogicLab` `mtime=1795677353` unchanged; `demo_vault/` clean in git.
