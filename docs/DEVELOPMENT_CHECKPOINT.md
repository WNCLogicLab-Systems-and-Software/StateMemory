# StateMemory Development Checkpoint

## Current candidate

- Branch: `develop/developer-preview`
- Assignment 01B reviewed baseline commit: `7a17f78e3966a4b007df75221251e7e5633207c0` (Assignment 01 baseline `e6e3e30e9b8666b21642153a5ad3299c979cf54b`)
- Assignment 01C candidate (`SM-A02` final temporary-file ownership closure): this local checkpoint commit on `develop/developer-preview` (proceeding to Assignment 02A–02C per combined directive)
- Previously independently reviewed candidate: `7a17f78e3966a4b007df75221251e7e5633207c0`

## Active assignment

Assignment 01C (Final Temporary-File Ownership Closure — `SM-A02`) complete through its engineering exit gate; proceeding to Assignments 02A–02C before independent GPT-6.2 / Grok review checkpoint (Assignment 03 remains unauthorized).

Resolved scope in Assignment 01C (`SM-A02`):

- **01C.1 Exclusive creation & ownership evidence**: `GeneratedSession::flush` tracks `ExclusiveCreationState` (`NotCreated`, `Created { dev, ino, parent_dev, parent_ino }`, `Disposed`); failed exclusive creation never unlinks a colliding file. `StagedTempEntry` records `StagedTempPhase` (`Proposed` -> `Created` -> `Synced`), `staging_nonce`, `expected_size`, `observed_size`, `dev`, `ino`, `parent_dev`, `parent_ino`, `created_ctime_sec`, `created_ctime_nsec`, `expected_sha256`, and optional `observed_partial_sha256` across two-phase proposal + durable ownership registration before publication.
- **01C.2 Descriptor-relative containment**: Added `ConfinedDir` (`O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC` anchored dirfd with `(dev, ino)` verification on Linux) for `openat`, `mkdirat`, `fstatat(AT_SYMLINK_NOFOLLOW)`, `openat(O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW)`, `renameat`, `renameat2(RENAME_NOREPLACE)`, `unlinkat`, and `openat(".")` + `fsync` across temp creation, manifest save, vault file creation, publication, and recovery.
- **01C.3 Interrupted partial & ambiguous temp classification**: `reconcile_interrupted_state` removes registered temps only with multi-factor proof (`Synced`: nonce + `(dev, ino)` + `(parent_dev, parent_ino)` + `expected_sha256` + `expected_size`; `Created`: nonce + `(dev, ino)` + `(parent_dev, parent_ino)` + `ctime` + `0o600` + bounded partial proof). Interrupted `Proposed`-phase files, content mismatches, and externally replaced inodes are preserved under `preserved_temp_artifacts`, surfaced as `ConflictKind::AmbiguousStagedTempFile` with non-destructive inspection guidance, and pruned when the operator removes the file.

## Last verified checkpoint (Assignment 01C exit gate, run on the implementation tree prior to this checkpoint update)

| Command | Result |
| --- | --- |
| `cargo fmt --manifest-path v2/Cargo.toml -- --check` | clean |
| `cargo clippy --manifest-path v2/Cargo.toml --locked --all-targets -- -D warnings` | clean |
| `cargo test --manifest-path v2/Cargo.toml --locked generated_manifest` | 9 passed; 0 failed (includes exclusive-create collision & failed-create cleanup) |
| `cargo test --manifest-path v2/Cargo.toml --locked --test manifest_safety` | 23 passed; 0 failed (covers all 10 01C.4 adversarial scenarios + SM-A01..SM-A04) |
| `cargo test --manifest-path v2/Cargo.toml --locked purge_subcommand` | 3 passed; 0 failed |
| `cargo test --manifest-path v2/Cargo.toml --locked` | lib 348 passed; lifecycle_e2e 1; manifest_safety 23; privacy_e2e 2; 0 failed |

Previous Assignment 01B full suite (`verify_local.sh` `PASS=61 FAIL=0 SKIP=0`, `pytest` 156 passed) stood on `7a17f78`; full combined suite including `verify_local.sh` and `pytest` will run again at Assignment 02 completion. Note: Only this documentation file (`docs/DEVELOPMENT_CHECKPOINT.md`) was edited after the 01C exit-gate test run above.

## Open findings (canonical identifiers preserved)

| ID | Disposition |
| --- | --- |
| DP-01 | Unchanged by Assignment 01C; targeted for Assignment 02A audit & hardening. |
| DP-02 | Unchanged by Assignment 01C; targeted for Assignment 02A remediation. |
| DP-03 | Unchanged by Assignment 01C; targeted for Assignment 02B remediation. |
| DP-04 | Remediated across Assignment 01 + 01B + 01C (`SM-A01`–`SM-A04`); **pending independent review**. |
| DP-05 | Remediated across Assignment 01 + 01B + 01C (`SM-A01`–`SM-A04`); **pending independent review**. |
| DP-06 – DP-16 | Unchanged by this assignment; prior status stands, subject to independent review. |
| DP-17 | `OWNER_ACCEPTANCE_REQUIRED` (visual Obsidian inspection by owner). |

No claim of independent acceptance; not all findings are declared closed.

## Remaining safety limitations

- Containment walks every path component via `ConfinedDir` dirfds (`O_PATH | O_DIRECTORY | O_NOFOLLOW` on Linux) from `abs_root` and rejects symlinked ancestors/parents/leaves, so vaults under a symlinked home subdirectory are refused rather than followed. Under an unconstrained hostile process actively mutating the same directory concurrently with same-UID write access outside advisory `flock`, kernel-level atomic `renameat` over an already-owned pathname remains subject to TOCTOU after user-space SHA-256 revalidation (whereas `renameat2(RENAME_NOREPLACE)` / `linkat` is kernel-atomic for absent targets). Human notes should reside outside `Generated/` (e.g., `Notes/`).
- `.statememory-manifest.json` and `.statememory-manifest.lock` (retained across purges to preserve lock-inode identity) live inside `Generated/` and appear as non-note files to `vault-verify`.
- No legacy-adoption command exists; pre-manifest vaults must be archived and regenerated (see `docs/PRODUCT_CONTRACT.md` §2.3).
- Python V1 parity conflict (V1 overwrote/unlinked unmanifested notes) is deliberately resolved in favour of preservation; documented in `docs/PRODUCT_CONTRACT.md` §3.
- Interrupted-write recovery is tested via simulated on-disk states, exclusive-create collision hooks, parent substitution, and `sync_dir` failure injection (including permission-denied and thread-local sync hooks), not by sending `SIGKILL` to a running process mid-syscall; in-flight `.statememory-manifest.json` temp writes killed by `SIGKILL` before manifest rename leave a benign untracked `.statememory-tmp-manifest.json-*` file rather than deleting unmanifested files.

## Next authorized action

Proceed to **Assignment 02A** (Authoritative Collection Authorization), followed by 02B–02C, then final qualification and independent GPT-6.2 / Grok review. Do not start Assignment 03.

## Production restrictions

Do not modify the production binary, database, config, systemd units/timer, runtime sockets, `~/Knowledge/LogicLab`, backups, BEAR/AIOS, or `demo_vault/`. Development only under `/home/dad/Projects/logiclab-statememory-dev` with `STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1` and synthetic fixtures. No `sudo`, no merge to `main`, no release, no license decision. See `AGENTS.md`.

Production evidence after qualification: binary SHA-256 `861408e42f14447209709f0bc347044d9a4b393d85351c41cac2bcf045ca65d9` (`size=5223096`, `mtime=1791317427`) unchanged; observer service and scan timer `active`; `~/Knowledge/LogicLab` `mtime=1795677353` unchanged; `demo_vault/` clean in git.
