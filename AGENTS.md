# StateMemory — Engineering & Agent Rules

These rules govern all engineering, audit, and documentation work in `KurtusCobain/logiclab-statememory`.

## 1. Authority & Governance

- The **human owner** retains final acceptance, release, licensing, and production deployment authority.
- **GPT-6.2** serves as Chief of Staff and independent engineering reviewer. **Grok** provides additional independent review.
- AI models, subagents, tools, and harnesses are workers. Never claim independent acceptance or declare findings closed without independent review sign-off.
- **StateMemory is strictly observation-only.** It records bounded structural evidence and renders rebuildable views; it never acquires autonomous system execution, remediation, or repair authority.

## 2. Non-Negotiable Production Protection

The operational workstation StateMemory installation must remain untouched. Never modify, stop, restart, migrate, uninstall, or replace:

- Production binary: `~/.local/libexec/logiclab-statememory/statememoryd`
- Production SQLite database & exports: `~/.local/state/logiclab/statememory/`
- Production configuration: `~/.config/logiclab/statememory/`
- Production user systemd units & timers: `logiclab-statememory-observer.service`, `logiclab-statememory-scan.service`, `logiclab-statememory-scan.timer`
- Production runtime sockets: `/run/user/$UID/logiclab/statememory/`
- Production Obsidian vault: `~/Knowledge/LogicLab`
- Existing production backups (including `/home/dad/Projects/statememory-isolated/backups/`)
- BEAR or other AIOS components
- Existing demonstration vault in this repository (`demo_vault/`) — do not regenerate or delete it

Constraints:

- Perform all development and destructive testing in `/home/dad/Projects/logiclab-statememory-dev` on branch `develop/developer-preview` using isolated temporary fixtures and `STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1`.
- Never use `sudo` or bypass sandbox restrictions.
- Never merge `main`, create tags, publish releases, change repository visibility, or select the final product license.
- Never modify global Antigravity settings or install external plugins.
- Never modify Allied Memory unless explicitly tasked and governed by Allied Memory rules.

## 3. Architecture & Single-Authority Invariants

- **Rust (`v2/`)** is the active production engine. **SQLite** (`statememory.db`) is the canonical historical truth.
- **Python (`src/statememory/`, `tests/`)** is frozen compatibility/regression reference only; do not add features there.
- **Zero runtime network calls** (`v2/Cargo.toml` has no HTTP/network clients) and zero heavy runtimes.
- **Optional dependencies remain optional**: AI, Obsidian, and BEAR integrations are optional; missing or degraded optional sources must report honest coverage without halting core observation.
- **Privacy invariants**: missing `profiles` defaults strictly to Core only (`["core"]`); explicit `[]` disables all collection; invalid profile configs fail closed; first-run disclosure/acknowledgment is required before non-core collection; disabled-profile historical rows stay in SQLite but are excluded from ordinary exports, IPC, Computer Map, and views unless historical visibility is explicitly requested.

## 4. Generated-File Ownership & Preservation

- `v2/src/generated_manifest.rs` (`GeneratedSession`, `GeneratedManifest`) and `v2/src/generated_cleanup.rs` are the **single authoritative ownership-aware writer, containment boundary, and cleanup mechanism**.
- Every production view renderer (`project_views`, `runtime_views`, `bear_views`, `daily_views`, `setup_history_views`, `system_provenance_views`, `computer_map`, `obsidian_semantics`, `vault_provision`) must publish and prune exclusively through this mechanism.
- Never infer ownership from filenames, directory names, arbitrary body text, or YAML frontmatter. Never auto-adopt legacy unmanifested files.
- Preserve human-authored and human-modified files; fail closed on missing/corrupt manifest conflicts, path traversal, or symlink escapes; skip disk rewrites when output is unchanged.

## 5. Finding & Verification Discipline

- Preserve canonical finding identifiers **`DP-01` through `DP-17`** (`docs/DEVELOPMENT_CHECKPOINT.md`, `docs/v2/REMEDIATION_LEDGER.md`). Never rename findings to fit implementation changes.
- Do not start a new remediation assignment while the current checkpoint awaits GPT-6.2 independent review.
- Keep shell command blocks self-contained with `# Directory: /home/dad/Projects/logiclab-statememory-dev`.
- Never report tests or checks as passing unless observed after the final edit without relaxed assertions.

## 6. Key References

- Product direction & ownership spec: `docs/PRODUCT_CONTRACT.md`
- Current state & DP-01..DP-17 tracking: `docs/DEVELOPMENT_CHECKPOINT.md`
- Compact repo status & branch rules: `PROJECT_STATUS.md`, `docs/BRANCH_POLICY.md`
- Local verification suite: `v2/tools/verify_local.sh`
- Workspace skills: `.agents/skills/`
