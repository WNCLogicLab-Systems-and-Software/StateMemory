# StateMemory

> **StateMemory 2.0.0-alpha.0 — Controlled Developer Preview (Source-Only Distribution).** Not a production release and not general availability (GA). Source-available under PolyForm Noncommercial 1.0.0 — **not** OSI-approved open source.

> *Know what changed since your project last worked.*

StateMemory is a local, observation-only development-intelligence tool from WNC LogicLab. It records bounded evidence about your computer, development environment, projects, runtimes, and toolchains, so that when a project that used to work stops working, you can see what changed around the failure. It does not repair anything, manage packages, or take any action on your behalf.

**Source-only Developer Preview — version 2.0.0-alpha.0.** This is a controlled Developer Preview distributed strictly as **source-available source code** under [PolyForm Noncommercial 1.0.0](LICENSE) — **not** OSI-approved open source. No prebuilt downloadable binary is released. Commercial use requires a separately agreed grant. The license text controls permitted purposes.

## What it is

- **Observation only.** StateMemory records bounded structural evidence — runtime/tool identity and versions, project identity and Git state, descriptor fingerprints (name, size, SHA-256 — file contents are never published), and bounded hardware/OS/service/device facts. It never infers a cause: every diagnostic report states `causation: not-inferred`.
- **Local only.** All evidence lives in a local SQLite database on your own machine (`~/.local/state/logiclab/statememory/statememory.db` by default). No remote AI account is needed for core observation, and core observation needs no network service.
- **Consent-gated.** Fresh installs default to the Core profile only, with nothing collected until you acknowledge the privacy notice. Expanding scope requires explicit consent, and producing an AI-readable context export requires a separate explicit authorization per export — observation consent is not export consent.
- **Your files stay yours.** Human-authored notes and human-modified files are preserved by generation, cleanup, and purge. Generated views under `Generated/` are rebuildable projections; deleting a generated view does not delete history.

## What it is not

- **Not a repair tool.** It never fixes anything, never manages packages, and never acts on your behalf.
- **Not a diagnostic authority.** Diagnostics group evidence into candidate-change groups; they are not rankings — no score, probability, likelihood, severity, or preferred suspect is given. Treat every diagnosis as "these things changed around the failure," never as "this change caused it." (Verified — candidate `v2/README.md`.)
- **Not production-ready.** This is version 2.0.0-alpha.0, a Developer Preview. Do not use it for production, for anything irreplaceable, or as a dependency of other work. Keep backups.
- **Not cross-platform.** Linux only, non-root only. Windows and macOS are not supported and not in scope. Running as root is explicitly refused. (Verified — candidate `v2/README.md`, `docs/v2/INSTALLATION_PROVISIONING_05_CONTRACT.md`.)
- **Not a fleet tool.** Single-machine observation only; no fleet correlation.
- **Not open source.** StateMemory is source-available under PolyForm Noncommercial 1.0.0. Do not describe it as open source, MIT, Apache-2.0, or under any OSI-approved license.

## Supported scope

| Item | Status |
|---|---|
| Operating system | Non-root Linux only (Verified) |
| User | Ordinary non-root user; root (`UID 0` / `sudo`) is refused by install, setup, service, rollback, uninstall, and the install wrapper (Verified) |
| Required tool | `git` must be present; missing `git` or a non-Linux OS is rejected cleanly by `preflight` (Verified) |
| User systemd | Optional. Full service/timer operation when user systemd is available; standalone/headless/container Linux works via direct `reconcile` / `observe`. The installer generates the units at install time (see [INSTALLATION.md](INSTALLATION.md) §6). |
| Obsidian | Optional. Works with or without Obsidian; `--no-obsidian` gives plain Markdown/`.base`/`.canvas` views without `.obsidian/` (Verified) |
| Windows / macOS | **Not supported. Not in scope.** (Verified) |
| Fleet correlation, automatic repairs | **Not in scope** (Verified) |

Qualification evidence covers Kubuntu/ext4, non-root, limited duration only. Other Linux distributions, filesystems, or desktop environments are **Unverified** — they may work, but nothing in the record establishes that they do. See [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md).

## Quickstart

**Source-only distribution — build from source.** StateMemory 2.0.0-alpha.0 is distributed as source only; no downloadable prebuilt binary is published. Do not download binaries from unverified URLs, registries, or third parties. Build `statememoryd` from this source tree using `cargo build --manifest-path v2/Cargo.toml --release --locked` (see [INSTALLATION.md](INSTALLATION.md)), distinguish any locally built qualification binary from the source distribution, and review [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md).

```bash
# Run from the source directory as a non-root user.
cargo build --manifest-path v2/Cargo.toml --release --locked
SM="$PWD/v2/target/release/statememoryd"

# Check your environment and review privacy.
"$SM" preflight
"$SM" privacy --format text

# Only after accepting Core collection:
"$SM" install --profile core --acknowledge-privacy

# Perform an initial standalone reconciliation.
"$SM" reconcile
"$SM" doctor --format text
```

### Optional Developer profile

Review the Developer privacy disclosure before enabling it.

```bash
"$SM" privacy --profile developer --format text
read -r -p "Approved projects directory: " PROJECTS_ROOT

# Run only after reviewing and accepting Developer collection.
"$SM" setup --enable-developer --acknowledge-privacy --projects-root "$PROJECTS_ROOT"
"$SM" reconcile

# After confirming that an observed project works:
read -r -p "Observed project name: " PROJECT_NAME
"$SM" project-checkpoint --project "$PROJECT_NAME" --success-source explicit-user
"$SM" project-diagnose --project "$PROJECT_NAME" --format text
"$SM" history --events --format text
"$SM" computer-map --format text
```

For optional background service activation, review the service
qualification limitations and INSTALLATION.md first.



Full instructions: [INSTALLATION.md](INSTALLATION.md).

## Documentation

- [INSTALLATION.md](INSTALLATION.md) — installation, first run, service/timer, verification, rollback, uninstall.
- [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md) — known limitations, including the Obsidian serialization limitation (SM07-F04) and its workaround.
- [SECURITY.md](SECURITY.md) — security policy and reporting route (intended route: GitHub private vulnerability reporting — not yet live; see SECURITY.md).
- [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md) — what was qualified, what was not, and the evidence status of each claim.
- [RELEASE_NOTES_2.0.0-alpha.0.md](RELEASE_NOTES_2.0.0-alpha.0.md) — release notes for this Developer Preview.
- [AI_ASSISTED_DEVELOPMENT_DISCLOSURE.md](AI_ASSISTED_DEVELOPMENT_DISCLOSURE.md) — AI-assisted development disclosure (owner-confirmed AI assistance under his direction).

Privacy details — what is collected, what is never collected, consent vs. export consent, retention, and revocation — are covered in the Installation Guide and in `statememoryd privacy`. In short: there is no automatic expiry (retained evidence stays until you explicitly remove it); disabling a profile stops future collection and hides its retained evidence from ordinary outputs, but does not delete it; and human-authored files are preserved even by authorized purge operations.

## Known limitations (summary)

- **SM07-F04:** Obsidian serialization can change the raw bytes of generated `.canvas`/`.base` files; the manifest preserves the view, but structural updates may stall. A documented workaround exists; see [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md).
- **Source-only distribution / qualification boundary:** no downloadable binary is distributed; locally built qualification binaries are distinct from the source distribution, and final qualification results remain governed by [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md).
- **Limited host evidence:** Kubuntu/ext4, non-root, limited duration only. No GA or cross-distro guarantee.
- **Restore boundary:** online replacement of a live database is not supported; stop/quiesce first and restore to a separate file.
- **No pricing.** There is no price for this preview. Do not quote one.

Full list: [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md).

## License and contact

Project-owned material is source-available under [PolyForm Noncommercial 1.0.0](LICENSE), not OSI-approved open source. The license text controls permitted purposes. Separate commercial licensing is available only by a separately agreed grant. Third-party components retain their own terms; required notices are carried in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

StateMemory is a WNC LogicLab product. `Copyright (c) 2026 Austin Alan Bercaw-Bond, licensed through WNC LogicLab`. **Commercial inquiries: wnclogiclab@gmail.com.** Report security issues privately using [SECURITY.md](SECURITY.md); do not post them publicly.

*StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.*
