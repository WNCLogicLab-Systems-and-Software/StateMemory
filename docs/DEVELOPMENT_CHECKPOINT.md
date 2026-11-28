# StateMemory Development Checkpoint

## Current candidate

- Branch: `develop/developer-preview`
- Assignment 01B reviewed baseline commit: `7a17f78e3966a4b007df75221251e7e5633207c0` (Assignment 01 baseline `e6e3e30e9b8666b21642153a5ad3299c979cf54b`)
- Assignment 01C local candidate (`SM-A02`): `af2abddab507fff62d06ba88f1d8530c6682b19f`
- Assignment 02A local candidate (`DP-02`, preserving `DP-01`): this local checkpoint commit on `develop/developer-preview` (proceeding to Assignment 02B–02C before pushing / independent review)
- Previously independently reviewed candidate: `7a17f78e3966a4b007df75221251e7e5633207c0`

## Active assignment

Assignment 02A (Authoritative Collection Authorization — `DP-02`, preserving `DP-01`) complete through its engineering exit gate; proceeding to Assignment 02B (Historical Evidence Attribution & Visibility — `DP-03`) and 02C (Adversarial Privacy Qualification & Scanner). Assignment 03 remains unauthorized.

### 02A.1 Collection entry-point & collector-to-profile inventory

| Entry point / mechanism | Collector(s) / action | Authorizing profile(s) |
| --- | --- | --- |
| `statememoryd core-preview` / `core-scan` | `CoreHardware`, `CoreOs`, `CoreStorage`, `CoreGraphics`, `CoreDisplays` (`run_core_scan`) | `core` |
| `statememoryd reconstruct-apt` | `CoreAptHistory` (APT history logs ingest) | `core` |
| `statememoryd scan` / `run_scan` / `preview_scan` | `V1CompatibilityScan` (`projects`, `runtime`, `project_environment`, PATH runtimes, `nvm`/`uv`/`rustup`) | `developer` |
| `statememoryd developer-preview` / `developer-scan` | `DeveloperDescriptorsV2` (`collect_developer_descriptors`) | `developer` |
| `statememoryd toolchain-preview` / `toolchain-scan` | `ToolchainContextV2` (`collect_toolchain_context`) | `developer` |
| `statememoryd context-preview` / `context-scan` | `PersonalDesktopContextV2` (`collect_context_snapshot`) | `personal-desktop` |
| `local_ai_scan` (`reconcile` adapter) | `LocalAiV2` (`collect_ollama`) | `ai` |
| `gaming_scan` (`reconcile` adapter) | `GamingV2` (`collect_gaming`) | `gaming` |
| `statememoryd reconcile` / `run_reconciliation` | All V1+V2 adapters (`compatibility-v1`, `core-v2`, `developer-v2`, `toolchain-v2`, `context-v2`, `local-ai-v2`, `gaming-v2`) + `bear_views` | Per-adapter profile; `bear_views` gated to `ai` (moved out of `developer`) |
| `statememoryd observe` / `resident_service` / `resident_observer` / `targeted_observation` | `LiveProjects`, `LiveProjectDescriptors`, `LiveProjectPythonEnvs`, `LiveNvm`, `LiveUv`, `LiveRustup`, `BearProvenanceIngest` (`bear-provenance.sock`) | Live targets: `developer`; BEAR socket/views: `ai` |

### Resolved scope in Assignment 02A (`DP-02`, preserving `DP-01`)

- **Configuration contract & round-trips (`v2/src/config.rs`)**: Added `ProfileSelection` (`DefaultCore` vs `Explicit(Vec<Profile>)`), `consented_profiles`, `historical_access_enabled`, `config_path`, and `policy_revision`; added `observer_config_to_json` / `save_observer_config` preserving omitted `"profiles"` vs explicit `[]` vs selected profiles; removed legacy `is_legacy` silent consent auto-bypass; rejected `null`/malformed/unknown profile and boolean fields fail-closed.
- **Scope-aware privacy disclosure & consent (`v2/src/config.rs`)**: Added `privacy_disclosure_summary` / `privacy_disclosure_json` and updated `enforce_privacy_consent` so new installations (including Core-only) and legacy configs require confirmation and any profile expansion beyond `consented_profiles` fails closed until confirmed.
- **Centralized `CollectionAuthorizer` & live `SharedPolicyState` (`v2/src/authorization.rs`)**: Added `CollectorId`, `CollectionAuthorizer` (with `authorize`, `authorize_shared` intersection bounds, `verify_policy_revision`, and invocation counters), and `SharedPolicyState` (`reload_if_changed` failing closed on invalid config).
- **Universal entry-point enforcement (`cli.rs`, `scan.rs`, `reconcile.rs`, `targeted_observation.rs`, `bear_ingest.rs`, `resident_observer.rs`, `resident_service.rs`, `v2_protocol.rs`)**: Removed silent CLI profile escalation (`--projects-root`, `--mise-executable`, `--context-snapshot`), removed `--dry-run` consent bypass, gated all direct commands (`core-*`, `developer-*`, `toolchain-*`, `context-*`, `reconstruct-apt`), removed config-error swallowing in query/admin commands, moved BEAR rendering from `Developer` to `Ai`, wired live `SharedPolicyState` into `BearProvenanceServer` + `ResidentObserver` + `render_bear_changes`, and allowed empty `"profiles": []` in `validate_v2_snapshot`.

## Last verified checkpoint (Assignment 02A exit gate)

| Command | Result |
| --- | --- |
| `cargo fmt --manifest-path v2/Cargo.toml -- --check` | clean |
| `cargo clippy --manifest-path v2/Cargo.toml --locked --all-targets -- -D warnings` | clean |
| `cargo test --manifest-path v2/Cargo.toml --locked` | lib 348; `authorization_02a` 5; `lifecycle_e2e` 1; `manifest_safety` 23; `privacy_e2e` 2; 0 failed |
| `bash v2/tools/verify_local.sh` | `PASS=61 FAIL=0 SKIP=0` (Artifacts: `v2/verification/20261128T004300Z`) |
| `env PYTHONPATH=src python3 -m pytest -q tests` | passed inside `verify_local.sh` (`PASS`) |

Note: Assignment 01C (`SM-A02`) remains locally committed at `af2abddab507fff62d06ba88f1d8530c6682b19f` and will be pushed alongside Assignment 02A–02C after final qualification. Only `docs/DEVELOPMENT_CHECKPOINT.md` was updated after `verify_local.sh` passed.

## Open findings (canonical identifiers preserved)

| ID | Disposition |
| --- | --- |
| DP-01 | Preserved & hardened in Assignment 02A (absent `"profiles"` defaults to Core without silent consent; explicit `[]` disables all collection; invalid config fails closed); **pending independent review**. |
| DP-02 | Remediated in Assignment 02A via centralized `CollectionAuthorizer`, scope-aware consent, entry-point gating, and resident `SharedPolicyState`; **pending independent review**. |
| DP-03 | Targeted next for Assignment 02B remediation (historical attribution, ordinary visibility filtering, stale invalidation, explicit historical access). |
| DP-04 | Remediated across Assignment 01 + 01B + 01C (`SM-A01`–`SM-A04`); **pending independent review**. |
| DP-05 | Remediated across Assignment 01 + 01B + 01C (`SM-A01`–`SM-A04`); **pending independent review**. |
| DP-06 – DP-16 | Unchanged by this assignment; prior status stands, subject to independent review. |
| DP-17 | `OWNER_ACCEPTANCE_REQUIRED` (visual Obsidian inspection by owner). |

No claim of independent acceptance; not all findings are declared closed.

## Remaining safety limitations

- Assignment 02A safety limitations: pre-existing Assignment 01C filesystem containment limitations stand. Ordinary visibility filtering, schema v4 attribution, explicit historical access, and stale export/view invalidation for previously collected data remain for Assignment 02B (`DP-03`). Destructive deletion of retained SQLite history remains deferred to Assignment 04.

## Next authorized action

Proceed to **Assignment 02B** (Historical Evidence Attribution & Visibility — `DP-03`), followed by **Assignment 02C**, then full qualification and push to `origin/develop/developer-preview` for independent GPT-6.2 / Grok review. Do not start Assignment 03.

## Production restrictions

Do not modify the production binary, database, config, systemd units/timer, runtime sockets, `~/Knowledge/LogicLab`, backups, BEAR/AIOS, or `demo_vault/`. Development only under `/home/dad/Projects/logiclab-statememory-dev` with `STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1` and synthetic fixtures. No `sudo`, no merge to `main`, no release, no license decision. See `AGENTS.md`.

Production evidence after qualification: binary SHA-256 `861408e42f14447209709f0bc347044d9a4b393d85351c41cac2bcf045ca65d9` (`size=5223096`, `mtime=1791317427`) unchanged; observer service and scan timer `active`; `~/Knowledge/LogicLab` `mtime=1795677353` unchanged; `demo_vault/` clean in git.
