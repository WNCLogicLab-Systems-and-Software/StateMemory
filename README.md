# LogicLab StateMemory

StateMemory is the local-first, observation-only provenance and history layer for the LogicLab workstation.

It records bounded evidence about the computer, development environment, projects, runtimes, toolchains, optional BJARKI Context, and curated BEAR provenance. It publishes durable machine-readable snapshots and rebuildable human/model-facing views without becoming execution authority.

## Current implementation

**Rust is the production implementation.**

The live user services run:

```text
~/.local/libexec/logiclab-statememory/statememoryd observe
~/.local/libexec/logiclab-statememory/statememoryd reconcile
```

The stable user-systemd unit names remain:

```text
logiclab-statememory-observer.service
logiclab-statememory-scan.service
logiclab-statememory-scan.timer
```

The historical `scan.service` name is retained for compatibility, but its accepted periodic command is now `statememoryd reconcile`.

The guarded Rust migration and later unified-reconciliation promotion were accepted on the real Kubuntu workstation. The live periodic timer has independently triggered successful reconciliations that refreshed both V1 compatibility and V2 normalized snapshots.

## Repository layout

```text
v2/                       active Rust implementation
docs/v2/                  current architecture, verification, and runbooks
config/                   initial human-owned configuration examples
src/statememory/           frozen Python V1 regression/reference copy
tests/                     frozen Python V1 regression suite
systemd/                   historical Python-era unit fixtures/reference
docs/PYTHON_V1_ARCHIVE.md exact Python archive/recovery instructions
```

New implementation work belongs in `v2/` unless an approved cleanup explicitly reorganizes the Rust workspace.

The Python files still present on the Rust line are **not live service code**. They remain only because the Rust verifier uses the former implementation as a compatibility oracle. The complete pre-Rust repository is independently preserved on archive branches described below.

## Branches

The canonical development line is **`main`**.

Historical/recovery lines:

- `archive/python-v1-final` — exact complete Python V1 repository at commit `946073e11bf55e92364f4a4ec54ab42a81d10388`.
- `archive/python-v1-pre-rust-promotion` — original archive pointer to the same checkpoint.
- `integration/stage0-statememory-v1` — frozen Stage-0 donor/history with unique commits.
- `feature/context-provenance-ingest-v0.1` — frozen Context-ingest donor with unique commits.
- `feature/obsidian-semantic-views-v1` — frozen semantic-view donor for Issue #8.

See `docs/BRANCH_POLICY.md` before deleting or merging historical branches.

## Build and verify

From the repository root:

```bash
cargo build --manifest-path v2/Cargo.toml --locked
bash v2/tools/verify_local.sh
```

For the release binary:

```bash
cargo build --manifest-path v2/Cargo.toml --release --locked
```

The verifier is intentionally broad. It covers Rust format/check/test/build/Clippy when available, protocol/privacy behavior, V1 compatibility, V2 collectors, reconciliation, systemd rendering, migration/cutover tooling, and the preserved Python V1 regression surface.

## Live status

Inspect the resident observer and periodic timer:

```bash
systemctl --user status logiclab-statememory-observer.service --no-pager -l
systemctl --user status logiclab-statememory-scan.timer --no-pager -l
```

Inspect the live periodic command:

```bash
systemctl --user cat logiclab-statememory-scan.service | grep '^ExecStart='
```

Expected command:

```text
ExecStart="/home/dad/.local/libexec/logiclab-statememory/statememoryd" reconcile
```

Persistent state:

```text
~/.local/state/logiclab/statememory/
├── statememory.db
└── export/
    ├── current-v1.json
    └── current-v2.json
```

V1 remains a compatibility surface. V2 is the normalized evidence surface for newer Core, Developer, Toolchain, Context, and future projection work.

## Authority boundaries

StateMemory remains deliberately non-authoritative for actions.

```text
Kubuntu / KDE / upstream system truth
             |
             v
      StateMemory observation
        provenance/history
             |
      +------+------+
      |             |
      v             v
 current-v1      current-v2
 compatibility   normalized evidence
      |             |
      +------+------+
             |
             v
 rebuildable human/model views
```

Related systems retain separate ownership:

- **BEAR / WorkbenchOS** — capability, permission, approval, containment, and deterministic execution authority.
- **BJARKI Context** — current Activity/machine/project/workspace context.
- **StateMemory** — durable observed provenance/history and normalized evidence.
- **Allied Memory** — learned procedures, decisions, failures/fixes, and cross-project operational knowledge.
- **Generated Obsidian / Computer Map / AI views** — presentation only; never a second source of truth.

Optional upstream evidence must remain optional. Missing/degraded BJARKI Context, BEAR provenance, or tool-manager evidence must not stop unrelated StateMemory observation.

## Privacy model

StateMemory records bounded structural evidence, not arbitrary content.

Examples of allowed evidence include:

- runtime/tool identity and bounded version information;
- project identity and Git state;
- descriptor names, sizes, and SHA-256 fingerprints;
- bounded hardware/OS/service/device facts;
- typed allowlisted provenance;
- coverage health and transitions.

It must not become a store for unrestricted source/document content, conversations, prompts/responses, terminal transcripts, logs, browser/clipboard/message history, credentials, API keys, tokens, cookies, private keys, authorization headers, or unrestricted environment values.

## Generated views

Generated pages and model-facing projections are disposable views over durable StateMemory evidence.

Deleting a generated view does not delete history. Human-owned vault content must remain untouched.

Issue #8 is the current implementation milestone: semantic Obsidian/Base and normalized AI OS projections, built from StateMemory truth rather than creating another authority.

## Python V1 archive

Python V1 is preserved exactly and remains easy to inspect without changing the active Rust checkout.

Recommended read-only worktree:

```bash
cd ~/Projects/logiclab-statememory
git fetch origin
git worktree add ../logiclab-statememory-python-v1 archive/python-v1-final
```

That worktree contains the complete Python-era repository as it existed immediately before Rust promotion.

Do not develop new production StateMemory features there. Use it for historical recovery, compatibility investigation, regression comparison, or donor inspection.

See `docs/PYTHON_V1_ARCHIVE.md`.

## Documentation

Start with:

- `PROJECT_STATUS.md` — compact current truth.
- `docs/v2/REPOSITORY_STATUS.md` — repository/branch/acceptance state.
- `docs/v2/AI_OS_INTEGRATION_ARCHITECTURE.md` — system boundaries and integration model.
- `docs/v2/UPSTREAM_SOURCE_MAP.md` — upstream-first evidence strategy.
- `docs/v2/SHADOW_PROMOTION_RUNBOOK.md` — preserved Rust/reconcile promotion evidence and rollback process.
- `docs/v2/TESTING_DEBT.md` — verification ledger.
- `docs/PYTHON_V1_ARCHIVE.md` — Python recovery/reference instructions.
- `docs/BRANCH_POLICY.md` — branch preservation and cleanup rules.
