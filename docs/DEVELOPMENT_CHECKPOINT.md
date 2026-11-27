# StateMemory Development Checkpoint

## Current candidate

- Branch: `develop/developer-preview`
- Implementation commit (Assignment 01): `437739573a0aba6177ff1cf2dfdd83232bd84dee`
- Checkpoint document commit: the commit that follows it (exact published HEAD is reported at handoff)
- Previously independently reviewed candidate: `9f46f03c64ec49bdc683acd30b316f187f0a7d65`

## Active assignment

Assignment 01 — generated-file ownership and data preservation (DP-04, DP-05), from GPT's fourth independent review. **Awaiting GPT-6.2 / Grok review.** No further remediation assignment is authorized until that review.

## Last verified checkpoint (actual results, run on the implementation tree)

| Command | Result |
| --- | --- |
| `cargo fmt --manifest-path v2/Cargo.toml -- --check` | clean |
| `cargo clippy --manifest-path v2/Cargo.toml --locked --all-targets -- -D warnings` | clean |
| `cargo test --manifest-path v2/Cargo.toml --locked` | lib 342 passed; lifecycle_e2e 1; manifest_safety 10; privacy_e2e 2; 0 failed |
| `env PYTHONPATH=src pytest tests/` | 156 passed |
| `bash v2/tools/verify_local.sh` | PASS=61 FAIL=0 SKIP=0 (artifacts `v2/verification/20261127T014615Z`, git-ignored) |

Note: `verify_local.sh` logged `head: 9f46f03…` because it ran before the commit; the tree tested is the one committed as `4377395…`.

## Open findings (canonical identifiers preserved)

| ID | Disposition |
| --- | --- |
| DP-01 – DP-03, DP-06 – DP-16 | Unchanged by this assignment; prior status stands, subject to independent review. |
| DP-04 | Remediated in Assignment 01; **pending independent review**. |
| DP-05 | Remediated in Assignment 01; **pending independent review**. |
| DP-17 | `OWNER_ACCEPTANCE_REQUIRED` (visual Obsidian inspection by owner). |

No claim of independent acceptance; not all findings are declared closed.

## Remaining safety limitations

- Containment walks every path component from `/` (or from the temp dir) and rejects any symlinked ancestor, so a vault under a symlinked home subdirectory is refused rather than followed.
- `.statememory-manifest.json` and `.statememory-manifest.lock` live inside `Generated/` and appear as non-note files to `vault-verify`.
- Locking is advisory `flock`; a non-cooperating external process can still edit files (detected afterwards as human modification via SHA-256).
- No legacy-adoption command exists; pre-manifest vaults must be archived and regenerated (see `docs/PRODUCT_CONTRACT.md` §2.3).
- Python V1 parity conflict (V1 overwrote/unlinked unmanifested notes) is deliberately resolved in favour of preservation; documented in `docs/PRODUCT_CONTRACT.md` §3.
- Interrupted-write recovery is tested by simulating on-disk states, not by killing a process mid-rename.

## Next authorized action

Stop. Await GPT-6.2 review of this checkpoint.

## Production restrictions

Do not modify the production binary, database, config, systemd units/timer, runtime sockets, `~/Knowledge/LogicLab`, backups, BEAR/AIOS, or `demo_vault/`. Development only under `/home/dad/Projects/logiclab-statememory-dev` with `STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1` and synthetic fixtures. No `sudo`, no merge to `main`, no release, no license decision. See `AGENTS.md`.

Production evidence after qualification: binary SHA-256 `861408e4…65d9` and mtime unchanged; observer service and scan timer `active`; `~/Knowledge/LogicLab` mtime unchanged; `demo_vault/` clean in git. (Production DB size/mtime advanced from the live observer's own activity.)
