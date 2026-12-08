# StateMemory

> **Release-preparation candidate — branch `release-prep/developer-preview-2.0.0-alpha.0`. Not a public release. Publication requires independent Chief review and explicit owner approval.**

> *Know what changed since your project last worked.*

StateMemory is a local, observation-only development-intelligence tool from WNC LogicLab. It records bounded evidence about your computer, development environment, projects, runtimes, and toolchains, so that when a project that used to work stops working, you can see what changed around the failure. It does not repair anything, manage packages, or take any action on your behalf.

**Source-available Developer Preview — version 2.0.0-alpha.0.** This is a controlled Developer Preview, not a production release and not general availability (GA). General availability is not ready. Project-owned material is source-available under [PolyForm Noncommercial 1.0.0](LICENSE) — **not** OSI-approved open source. Commercial use requires a separately agreed grant. The license text controls permitted purposes.

## What it is

- **Observation only.** StateMemory records bounded structural evidence — runtime/tool identity and versions, project identity and Git state, descriptor fingerprints (name, size, SHA-256 — file contents are never published), and bounded hardware/OS/service/device facts. It never infers a cause: every diagnostic report states `causation: not-inferred`. (Verified — candidate `v2/README.md`.)
- **Local only.** All evidence lives in a local SQLite database on your own machine (`~/.local/state/logiclab/statememory/statememory.db` by default). No remote AI account is needed for core observation, and core observation needs no network service. (Verified — candidate `v2/src/config.rs`; transition package 02-CAPABILITY-INVENTORY.md.)
- **Consent-gated.** Fresh installs default to the Core profile only, with nothing collected until you acknowledge the privacy notice. Expanding scope requires explicit consent, and producing an AI-readable context export requires a separate explicit authorization per export — observation consent is not export consent. (Verified — candidate `v2/src/config.rs`, `v2/src/cli.rs`.)
- **Your files stay yours.** Human-authored notes and human-modified files are preserved by generation, cleanup, and purge. Generated views under `Generated/` are rebuildable projections; deleting a generated view does not delete history. (Verified — candidate top-level `README.md`.)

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
| User systemd | Optional. Full service/timer operation when user systemd is available; standalone/headless/container Linux works via direct `reconcile` / `observe` (Verified). The installer creates the units at install time; the reference unit files are not shipped in this preview export (see INSTALLATION.md §6). |
| Obsidian | Optional. Works with or without Obsidian; `--no-obsidian` gives plain Markdown/`.base`/`.canvas` views without `.obsidian/` (Verified) |
| Windows / macOS | **Not supported. Not in scope.** (Verified) |
| Fleet correlation, automatic repairs | **Not in scope** (Verified) |

Qualification evidence covers Kubuntu/ext4, non-root, limited duration only. Other Linux distributions, filesystems, or desktop environments are **Unverified** — they may work, but nothing in the record establishes that they do. See [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md).

## Quickstart

**Status: pending — no distribution package exists yet.** There is currently no authorized download location, distribution package, or final-package checksum for StateMemory 2.0.0-alpha.0 (Unverified — packaging not started). Do not download StateMemory from any URL, registry, or third party — there is no authorized source yet. The steps below describe the intended first run once a verified package exists; they are verified against candidate *source*, not against a shipped binary, because the final-package smoke test has not run (see [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md)).

```bash
# 1. Check your environment first
statememoryd preflight

# 2. Install (core-only by default; nothing is collected yet)
statememoryd install

# 3. Review what would be collected before consenting
statememoryd privacy --format text

# 4. Acknowledge the privacy notice and enable the Developer profile (only if you want it)
statememoryd setup --enable-developer --acknowledge-privacy

# 5. Point StateMemory at approved project folders only
statememoryd setup --projects-root <DIR>

# 6. Start it (systemd) — or run standalone (see INSTALLATION.md)
statememoryd service enable && statememoryd service start

# 7. After an initial reconciliation, record a known-good checkpoint
statememoryd project-checkpoint --project <NAME> --success-source build-and-tests-passed

# 8. View changes and diagnostics
statememoryd project-diagnose --project <NAME> --format text
statememoryd history --events --format text
statememoryd doctor --format text
statememoryd computer-map --format text
```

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

- **SM07-F04 (Attested):** Obsidian serialization can change the raw bytes of generated `.canvas`/`.base` files; the manifest preserves the view, but structural updates may stall. A documented workaround exists; see [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md). Owner-accepted for Developer Preview.
- **Final-package smoke test NOT_RUN (Attested):** the binary qualified on the real host is not byte-identical to the binary that would ship. Every install/verification step is verified against candidate source, not shipped bytes, until the smoke test passes.
- **Limited host evidence (Attested):** Kubuntu/ext4, non-root, limited duration only. No GA or cross-distro guarantee.
- **Restore boundary (Attested):** online replacement of a live database is not supported; stop/quiesce first and restore to a separate file.
- **No pricing.** There is no price for this preview. Do not quote one. (Verified — transition package 08-RELEASE-ACCEPTANCE.md.)

Full list: [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md).

## License and contact

Project-owned material is source-available under [PolyForm Noncommercial 1.0.0](LICENSE), not OSI-approved open source. The license text controls permitted purposes. Separate commercial licensing is available only by a separately agreed grant. Third-party components retain their own terms; required notices are carried in the distribution's notices file.

StateMemory is a WNC LogicLab product. **Commercial inquiries: wnclogiclab@gmail.com** (confirmed — SM-CHIEF-RELEASE-PREP-02, Dec 7, 2026). Report security issues privately using [SECURITY.md](SECURITY.md); do not post them publicly.

**Candidate identity (Verified):** release-preparation branch `release-prep/developer-preview-2.0.0-alpha.0` in `KurtusCobain/logiclab-statememory`, from the frozen baseline `candidate/assignment-07`, commit `82fddf0920977929c65a215fd0b48b04b6ee8327`, tree `c0ef5c7ff547711288af48b0fe8753340e942b57`, version `2.0.0-alpha.0`. The exact release-candidate commit and tree are recorded in the release-readiness record.

*Release-preparation candidate — Dec 7, 2026. Publication requires independent Chief review and explicit owner approval.*
