# StateMemory 2.0.0-alpha.0 — Developer Preview release notes

> **Release-preparation candidate — branch `release-prep/developer-preview-2.0.0-alpha.0`. Not a public release. Publication requires independent Chief review and explicit owner approval.**

## At a glance

| Item | Detail |
|---|---|
| Version | **2.0.0-alpha.0** — Developer Preview |
| Release-preparation candidate | `KurtusCobain/logiclab-statememory`, branch `release-prep/developer-preview-2.0.0-alpha.0` (from the frozen baseline `candidate/assignment-07`, commit `82fddf0920977929c65a215fd0b48b04b6ee8327`, tree `c0ef5c7ff547711288af48b0fe8753340e942b57`) |
| License | **PolyForm Noncommercial 1.0.0** — source-available, **not** OSI open source; commercial rights reserved (owner decision SM-OWNER-LICENSE-01, Dec 7, 2026) |
| Scope | Non-root Linux only; Windows and macOS not supported |
| Status | Controlled Developer Preview. **GA is not ready.** |

StateMemory is a local, observation-only development-intelligence tool. Its promise: *"Know what changed since your project last worked."* It records bounded evidence about your computer, development environment, projects, runtimes, and toolchains — and it never repairs anything, manages packages, or takes action on your behalf.

## What is included

- **The Rust `v2/` daemon/CLI binary `statememoryd`** — the live engine. The frozen Python `src/statememory/` + `tests/` is a regression oracle, not the live engine. (Verified — candidate `v2/README.md`.)
- **Core profile (default):** hardware, OS, storage, graphics devices, connected displays. Needs no remote AI account. (Verified — candidate `v2/src/profile.rs`.)
- **Developer profile (optional, consent-gated):** projects/Git, toolchains, descriptors, runtimes. Requires explicit consent (`--enable-developer --acknowledge-privacy`). (Verified.)
- **Observation workflow:** `preflight`, `install`, `setup`, `privacy`, `reconcile`, `observe`, `status`, `doctor`, `project-checkpoint`, `project-diagnose`, `history`, `computer-map`, `core-preview`, and bounded `ai-context` export (per-export `--authorize-export` required). (Verified — candidate `v2/src/cli.rs`.)
- **Optional Obsidian views:** Markdown, `.base`, and `.canvas` views under `Generated/`, with or without `.obsidian/` (`--no-obsidian`). Human-owned `Notes/` and `Attachments/` are preserved. (Verified.)
- **Optional local-AI evidence:** bounded Ollama model identity/metadata observed from the fixed loopback endpoint only (`http://127.0.0.1:11434`). Prompts, responses, conversations, credentials, and model filesystem paths are never recorded. StateMemory does not control Ollama, run inference, or orchestrate models. (Verified — candidate `docs/v2/LOCAL_AI_OLLAMA_EVIDENCE_V1_ACCEPTANCE.md`.)
- **Optional read-only integrations:** BJARKI Context projection and typed, allowlisted BEAR provenance ingestion. Missing or degraded optional evidence must not stop unrelated observation. (Verified — candidate `v2/README.md`.)
- **Lifecycle commands:** `backup`, `restore`, `rollback`, `uninstall`, `purge` — with fail-closed destructive confirmations and default uninstall preserving history and human notes. (Verified — candidate `v2/src/cli.rs`.)
- **User systemd units** (created disabled and never started automatically by the installer): `logiclab-statememory-observer.service`, `logiclab-statememory-scan.service`, `logiclab-statememory-scan.timer` (15-minute default). (Verified — candidate `v2/README.md`, `v2/src/systemd.rs`.) Note: the reference unit files under `systemd/` are **not** shipped in this preview export — they contain a workstation path and are held pending a neutral-path rewrite; the installer creates the units at install time. See [INSTALLATION.md](INSTALLATION.md) §6.

## What is not included

- **No distribution package yet.** There is currently no authorized download location, distribution package, or final-package checksum for this version (Unverified — packaging not started). Do not download StateMemory from any URL, registry, or third party.
- **No Windows or macOS support.** Not in scope. (Verified.)
- **No automatic repair, package management, fleet correlation, or live inference.** None exists in this preview. (Verified.)
- **No production deployment, no support SLA, no price.** There is no price for this preview. (Verified — transition package 08-RELEASE-ACCEPTANCE.md.)
- **No official executable binaries in a source distribution** — the preview is source-available; any binary is built from the verified candidate, and its identity must be recorded (see Qualification below).

## Known limitations (summary)

- **SM07-F04 (Attested, owner-accepted for Developer Preview):** Obsidian serialization can change the raw bytes of generated `.canvas`/`.base` files; the manifest preserves the view, but structural updates may stall. A documented workaround exists — see [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md) §2. This is a generated-view problem, not a data-loss problem.
- **SM07-F01 (Attested):** reconcile produces live timestamp differences — expected freshness behavior, not corruption.
- **SM07-F03 (Attested, closed):** historical EACCES in read-only inspection copies — an inspection-copy artifact, not a defect.
- **REL-01 (Attested):** the final package binary differs from the real-host-qualified binary; the final-package smoke test is **NOT_RUN**. See Qualification below.
- **REL-02 (Attested):** qualification evidence is Kubuntu/ext4, non-root, limited duration only. No GA or cross-distro guarantee.
- **REL-03 (Attested):** restore exclusion of non-cooperating SQLite clients is not established; online replacement of a live database is not supported — stop/quiesce first and restore to a separate file.
- **REL-04 (Attested):** the privacy-screened source export is a private review copy (0 exact findings, 88 heuristic findings, 9 allowlisted — which does not prove absence of all secrets), not an authoritative checkout and not a public release.
- **REL-07 (Attested):** the Claude independent review is absent from the available record; no findings are fabricated here.

Full list with workarounds: [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md).

## License

Project-owned material is source-available under **PolyForm Noncommercial 1.0.0** (owner decision SM-OWNER-LICENSE-01, Dec 7, 2026). StateMemory is **not** OSI open source. Commercial use requires a separately agreed grant. The license text controls permitted purposes. Third-party components retain their own terms; required notices are carried in the distribution's notices file.

## Qualification status — read this before relying on this preview

**Engineering qualification (A01–A07) was accepted for the controlled Developer Preview scope only** (Attested — transition package 01-ENGINEERING-ACCEPTANCE.md). That acceptance is **not** a release authorization by itself, and it is **not** a production, security, or comprehensive privacy certification.

- **Grok independent review (Attested):** controlled Developer Preview ready subject to SM07-F04; GA not ready. Grok reviewed supplied artifacts and did not independently re-execute tests. Its competitor comparison is hypothesis-generating, not a fresh market audit or proof of uniqueness.
- **Claude independent review: pending — absent from the record (Attested).** No findings exist to report.
- **Final-package smoke test: NOT_RUN (Attested).** The real-host-qualified binary (SHA-256 `4dcfafb4f23bd15e03484d7b8f8393302483fda254bc67e59122c21a69ad5ec7`) is not byte-identical to the post-Projects.base-fix release binary (SHA-256 `02d4dd5479c6de4c01221138097111b6ed048663d9366e24676d76d7e6867849`). **Do not claim identical binaries.** Until the smoke test passes against the exact packaged bytes, every install/verification step is verified against candidate *source*, not shipped bytes.
- **Real-host service activation NOT_RUN (Attested):** `systemctl --user` activation, timer firing, login-shell PATH verification, and interactive Obsidian GUI launch were not run in the isolated qualification environment.
- **Privacy acceptance: ACCEPTED_WITH_DOCUMENTED_LIMITATIONS (Attested)** — a bounded corrective assignment, not a public-release, production-deployment, or comprehensive privacy certification. Scanner success is limited to its documented scope and does not prove absence of all private information.
- **03A-C1 checkpoint chronology — CLOSED (Dec 7, 2026):** owner acceptance is recorded in `docs/DEVELOPMENT_CHECKPOINT.md` lines 113–121 at commit `ebb277c035e1c3c8656b2819f1146e007d05600d` / tree `ed6ad012b26fe377521dd3c442b586bfbc95bdb4`, and the Chief independently resolved the chronology question. The SQLite `datetime()` truncation pattern was verified absent from the A07 candidate's `checkpoints.rs`, `correlation.rs`, and `incidents.rs`. No engineering qualification is repeated here.

Full disclosures: [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md).

## Getting started

See [README.md](README.md) and [INSTALLATION.md](INSTALLATION.md). In short: run `statememoryd preflight`, install core-only, review `statememoryd privacy` before consenting, enable the Developer profile only if you want it, point StateMemory at approved project folders only, and keep backups. Report security issues privately per [SECURITY.md](SECURITY.md) — the intended route is GitHub private vulnerability reporting on the public repository, which is not yet live (the public repository does not exist yet); do not post suspected issues publicly.

*Release-preparation candidate — Dec 7, 2026. Publication requires independent Chief review and explicit owner approval.*
