# StateMemory 2.0.0-alpha.0 — Developer Preview release notes

> **StateMemory 2.0.0-alpha.0 — Controlled Developer Preview (Source-Only Distribution).** Source-available under PolyForm Noncommercial 1.0.0 — **not** OSI open source.

## At a glance

| Item | Detail |
|---|---|
| Version | **2.0.0-alpha.0** — Developer Preview |
| Distribution form | **Source-only, source-available** (build from source; no downloadable prebuilt binary released) |
| License | **PolyForm Noncommercial 1.0.0** (`PolyForm-Noncommercial-1.0.0`) — **not** OSI open source; commercial rights reserved (`Copyright (c) 2026 Austin Alan Bercaw-Bond, licensed through WNC LogicLab`) |
| Scope | Non-root Linux only; Windows and macOS not supported |
| Status | Controlled Developer Preview. **GA is not ready.** |

StateMemory is a local, observation-only development-intelligence tool. Its promise: *"Know what changed since your project last worked."* It records bounded evidence about your computer, development environment, projects, runtimes, and toolchains — and it never repairs anything, manages packages, or takes action on your behalf.

## What is included

- **The Rust `v2/` daemon/CLI binary `statememoryd`** — the live engine, built from source. The frozen Python `src/statememory/` + `tests/` is a regression oracle, not the live engine.
- **Core profile (default):** hardware, OS, storage, graphics devices, connected displays. Needs no remote AI account.
- **Developer profile (optional, consent-gated):** projects/Git, toolchains, descriptors, runtimes. Requires explicit consent (`--enable-developer --acknowledge-privacy`).
- **Observation workflow:** `preflight`, `install`, `setup`, `privacy`, `reconcile`, `observe`, `status`, `doctor`, `project-checkpoint`, `project-diagnose`, `history`, `computer-map`, `core-preview`, and bounded `ai-context` export (per-export `--authorize-export` required).
- **Optional Obsidian views:** Markdown, `.base`, and `.canvas` views under `Generated/`, with or without `.obsidian/` (`--no-obsidian`). Human-owned `Notes/` and `Attachments/` are preserved.
- **Optional local-AI evidence:** bounded Ollama model identity/metadata observed from the fixed loopback endpoint only (`http://127.0.0.1:11434`). Prompts, responses, conversations, credentials, and model filesystem paths are never recorded. StateMemory does not control Ollama, run inference, or orchestrate models.
- **Optional read-only integrations:** BJARKI Context projection and typed, allowlisted BEAR provenance ingestion. Missing or degraded optional evidence must not stop unrelated observation.
- **Lifecycle commands:** `backup`, `restore`, `rollback`, `uninstall`, `purge` — with fail-closed destructive confirmations and default uninstall preserving history and human notes.
- **User systemd units** (created disabled and never started automatically by the installer): `logiclab-statememory-observer.service`, `logiclab-statememory-scan.service`, `logiclab-statememory-scan.timer` (15-minute default). The installer creates these units at install time (see [INSTALLATION.md](INSTALLATION.md) §6).

## What is not included

- **No prebuilt downloadable binary.** Distribution is **source-only** (`statememoryd` must be built locally from this source tree via `cargo build --manifest-path v2/Cargo.toml --release --locked`). Do not download binaries from unverified URLs, registries, or third parties. Locally built qualification binaries are distinct from the source distribution.
- **No Windows or macOS support.** Not in scope.
- **No automatic repair, package management, fleet correlation, or live inference.** None exists in this preview.
- **No production deployment, no support SLA, no price.** There is no price for this preview.

## Known limitations (summary)

- **SM07-F04:** Obsidian serialization can change the raw bytes of generated `.canvas`/`.base` files; the manifest preserves the view, but structural updates may stall. A documented workaround exists — see [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md) §2. This is a generated-view problem, not a data-loss problem.
- **SM07-F01:** reconcile produces live timestamp differences — expected freshness behavior, not corruption.
- **SM07-F03 (closed):** historical EACCES in read-only inspection copies — an inspection-copy artifact, not a defect.
- **REL-01:** locally built qualification binaries differ from prior qualified binaries (`4dcfafb4…`, `02d4dd54…`) and from the source distribution itself; do not claim identical binaries across builds.
- **REL-02:** qualification evidence is Kubuntu/ext4, non-root, limited duration only. No GA or cross-distro guarantee.
- **REL-03:** restore exclusion of non-cooperating SQLite clients is not established; online replacement of a live database is not supported — stop/quiesce first and restore to a separate file.
- **REL-04:** public source distribution privacy screening is bounded to its documented rules and does not prove absence of all secrets.
- **REL-07:** historical Claude corrective review is available; a separate exact final-candidate Claude review is not established.

Full list with workarounds: [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md).

## License

Project-owned material is source-available under **PolyForm Noncommercial 1.0.0** (`Copyright (c) 2026 Austin Alan Bercaw-Bond, licensed through WNC LogicLab`). StateMemory is **not** OSI open source. Commercial use requires a separately agreed grant (`wnclogiclab@gmail.com`). The license text controls permitted purposes. Third-party components retain their own terms; required notices are carried in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Qualification status — read this before relying on this preview

**Engineering qualification (A01–A07) was accepted for the controlled Developer Preview scope only.** That acceptance is **not** a production certification, security audit, or comprehensive privacy certification.

- **Grok independent review:** controlled Developer Preview ready subject to SM07-F04; GA not ready. Grok reviewed supplied artifacts and did not independently re-execute tests.
- **Claude independent review:** earlier 03A-C1 correction accepted with documented limitations; no separate exact final-candidate review established.
- **Qualification boundaries (REL-01):** any locally built binary is a distinct build identity from the prior qualified binary (`4dcfafb4…`) and post-fix binary (`02d4dd54…`). See [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md) for verified and unverified scope.
- **Privacy acceptance:** `ACCEPTED_WITH_DOCUMENTED_LIMITATIONS` — a bounded corrective assignment, not a public-release, production-deployment, or comprehensive privacy certification.
- **03A-C1 checkpoint chronology — CLOSED:** the SQLite `datetime()` truncation pattern was verified absent from `checkpoints.rs`, `correlation.rs`, and `incidents.rs`, and the 03A-C1 closure is accepted. No engineering qualification is repeated here.

Full disclosures: [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md).

Final operational qualification recorded 14 passed stages and three owner-accepted limited stages. The remaining limitations concern interactive Obsidian verification, native fixed-name service management, and the excluded elevated root probe. See the qualification disclosures for the precise scope.

## Getting started

See [README.md](README.md) and [INSTALLATION.md](INSTALLATION.md). In short: build `statememoryd` from source, run `statememoryd preflight`, install core-only, review `statememoryd privacy` before consenting, enable the Developer profile only if you want it, point StateMemory at approved project folders only, and keep backups. Report security issues privately per [SECURITY.md](SECURITY.md) — the intended route is GitHub private vulnerability reporting on the public repository once enabled and verified; do not post suspected issues publicly.

*StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.*
