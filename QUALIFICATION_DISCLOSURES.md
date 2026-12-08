# Qualification disclosures — StateMemory 2.0.0-alpha.0

> **Release-preparation candidate — branch `release-prep/developer-preview-2.0.0-alpha.0`. Not a public release. Publication requires independent Chief review and explicit owner approval.**

> Release-preparation candidate (Verified): `KurtusCobain/logiclab-statememory`, branch `release-prep/developer-preview-2.0.0-alpha.0`, from the frozen baseline `candidate/assignment-07`, commit `82fddf0920977929c65a215fd0b48b04b6ee8327`, tree `c0ef5c7ff547711288af48b0fe8753340e942b57`, version `2.0.0-alpha.0`. The exact release-candidate commit and tree are recorded in the release-readiness record.

This document states, claim by claim, what was qualified, what was not, and the evidence status of each. It exists so that no reader of the public documents mistakes engineering qualification for a release authorization, a production certification, or a security audit.

**Evidence labels:** **Verified** = checked first-hand from the candidate source via the GitHub API or a supplied verification record. **Attested but unverified** = stated in the supplied transition package, not independently re-checked here. **Unverified** = checked and not established. **No access** = a surface that could not be reached. **NOT_RUN** = a defined step not yet executed.

---

## 1. What was qualified

### 1.1 Engineering qualification A01–A07 — accepted for controlled Developer Preview scope only

**Status: Attested** (transition package 01-ENGINEERING-ACCEPTANCE.md — a consolidated disposition of prior reviews, not a new execution or blanket security certification).

| Assignment | Accepted scope | Evidence reference (Attested) |
|---|---|---|
| A01 | Developer evidence and diagnostics | Candidate history, developer promise contract |
| A02 | Privacy/authorization and attribution | Consent and privacy contracts; repeated authorization evidence |
| A03 | AI context, CLI and visual evidence | AI context, CLI presentation and visual knowledge contracts |
| A04 | Database lifecycle, integrity, backup/recovery | C3 `c02e6348dea0db8b72350434801aa2f07f46dd57`, lifecycle contract |
| A05 | Installation, provisioning, rollback | C2 `cda45ffdfbcab6b7be4b9e57900864c8ed34603f`; A05-L01 corrected in A07 |
| A06 | Performance and scalability | `aa55fecb6919462035f4527b0639d0b364efc21f`; performance contract |
| A07 | Real-host and native Obsidian qualification | `82fddf0920977929c65a215fd0b48b04b6ee8327`; sealed review and validation |

**What this acceptance means:** the engineering assignments were accepted for the **controlled Developer Preview scope**. It is **not** a release authorization, **not** a production-deployment certification, **not** a security audit, and **not** a comprehensive privacy certification. Earlier records and their individual limits are preserved; this document does not upgrade them.

### 1.2 Sealed validation runs — A07

**Status: Attested** (transition package 01-ENGINEERING-ACCEPTANCE.md, citing Evidence/StateMemory-07-validation.json).

The sealed validation report records both full verifier runs at **63 PASS / 0 FAIL / 0 SKIP**, 901 primary Rust executions each (909/908 raw minus 8/7 nested), 319 named integration regressions plus one new unit regression, Python 156 plus 5 subtests, and 40/40 authorization repetitions.

**Counts overlap; do not sum them as unique tests.** The prior Chief review independently checked archive manifests, log hashes, patch reversal, and source identities — not a native rerun.

### 1.3 Real-host qualification — A07

**Status: Attested** (transition package 01-ENGINEERING-ACCEPTANCE.md).

Real-host decisions 02/04: dedicated non-root Linux user, ext4, native user-systemd/timer, login PATH, 30-second idle, 60 cycles, termination/recovery/backup/restore/rollback/uninstall. `doctor` was degraded only for the absent optional `sqlite3` executable; embedded integrity checks were OK.

**Binary identity matters (Attested):** qualification used binary SHA-256 `4dcfafb4f23bd15e03484d7b8f8393302483fda254bc67e59122c21a69ad5ec7`. The post-Projects.base-fix release binary SHA-256 is `02d4dd5479c6de4c01221138097111b6ed048663d9366e24676d76d7e6867849`. **Do not claim identical binaries.**

### 1.4 Obsidian visual acceptance — DP-17

**Status: Attested** (transition package 01-ENGINEERING-ACCEPTANCE.md).

DP-17 owner verdict recorded **PASS_WITH_DOCUMENTED_LIMITATION_SM07_F04**, including 4/4 and 35/35 project rows. **Visual screenshots do not independently prove every owner-register interaction.** The limitation SM07-F04 is owner-accepted for Developer Preview; see [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md) §2.

### 1.5 Independent review — Grok

**Status: Attested** (transition package 05-INDEPENDENT-REVIEWS-AND-MARKET.md; Grok review read in full).

Grok's verdict: controlled Developer Preview **ready subject to SM07-F04**; GA **not ready**; no genuine release blockers for Developer Preview. Grok reviewed supplied artifacts and **did not independently re-execute tests**. Its competitor comparison is hypothesis-generating, not a fresh market audit or proof of uniqueness.

### 1.6 Privacy acceptance — 02D

**Status: Attested** (transition package PRIVACY_02D_ACCEPTANCE.md).

The 02D privacy acceptance was **ACCEPTED_WITH_DOCUMENTED_LIMITATIONS** — a bounded corrective assignment, not a public-release, production-deployment, or comprehensive privacy certification. Scanner success is limited to its documented scope and does not prove absence of all private information. Concrete material defects that emerge later must be tracked and corrected; acceptance does not waive the product contract.

### 1.7 Repository access — REL-06 (resolved)

**Status: Verified.** Spark's private-repo access initially reported 404; resolved with authenticated account `wnclogiclab`, least-privilege collaborator access (pull/push/triage, no admin), and the exact candidate branch/commit/tree verified first-hand.

### 1.8 03A-C1 checkpoint chronology — CLOSED

**Status: Closed Dec 7, 2026.** Owner acceptance is recorded in `docs/DEVELOPMENT_CHECKPOINT.md` lines 113–121 at commit `ebb277c035e1c3c8656b2819f1146e007d05600d` / tree `ed6ad012b26fe377521dd3c442b586bfbc95bdb4`, and the Chief independently resolved the chronology question. The 03A defect pattern (SQLite `datetime()` truncating fractional seconds) is absent from the A07 candidate's `checkpoints.rs`, `correlation.rs`, and `incidents.rs` (**Verified** as pattern-absent). No engineering qualification is repeated here.

---

## 2. What was NOT qualified

### 2.1 Final packaged binary — REL-01

**Status: NOT_RUN (Attested).** The final-package smoke test — version, help, preflight, core-only install with no implicit activation, privacy notice/explicit Developer consent, selected project roots, standalone reconcile/status/doctor, checkpoint/diagnose, optional vault and Projects.base, user-service/timer when supported, backup/restore/rollback, and default uninstall preserving history/human notes, all against the exact packaged bytes in a disposable non-root Linux user/config/state/vault, never production — has **not run** for the final distribution package. Packaging itself has not started: no distribution package, download location, or final-package checksum exists.

**Consequence:** every install/verification step in [INSTALLATION.md](INSTALLATION.md) is verified against candidate *source*, not against shipped bytes. No claim of full native qualification for the final bytes may be drawn from earlier real-host qualification of a different binary.

### 2.2 Windows and macOS

**Status: Not in scope (Verified).** Windows and macOS were never qualified and are not supported. Do not attempt to install there.

### 2.3 Production use

**Status: Not qualified (Attested).** GA is not ready. Nothing in the record qualifies StateMemory for production use, for irreplaceable data, or as a dependency of other work. Long-duration behavior (days/weeks of observation, timer firing over time, database growth) is not established by the qualification window.

### 2.4 Cross-distro / cross-filesystem behavior — REL-02

**Status: Unverified.** Qualification evidence is Kubuntu/ext4, non-root, limited duration only. Other Linux distributions, filesystems, or desktop environments are Unverified. A different host is evidence about that host, not a cross-distro claim.

### 2.5 Real-host service activation

**Status: NOT_RUN (Attested).** `systemctl --user` activation, timer firing, login-shell PATH verification, and interactive Obsidian GUI launch were not run in the isolated qualification environment. First activation on a real machine is a real check.

### 2.6 Final packaged binary network behavior and exact export contents

**Status: Unverified / NOT_RUN (Attested).** The transition package records no remote transmission of observation data in the accepted scope, but a full network-behavior audit of the final packaged binary is part of the still-owed final-package smoke test. The exact byte-level content of an `ai-context` export from the final packaged binary is likewise unverified. Review any export yourself before handing it to any tool.

### 2.7 Gaming and Personal Desktop profiles

**Status: Unverified.** The `gaming` and `personal-desktop` profiles exist in source, but whether they are qualified for Developer Preview use is Unverified. Do not enable them for preview evaluation without further confirmation.

### 2.8 Ollama configuration and `ai`-profile consent

**Status: Unverified.** No dedicated Ollama on/off config flag or endpoint setting was found in the candidate CLI surface; the adapter reads the fixed loopback endpoint. Whether the `ai` profile requires separate consent beyond the ordinary profile mechanism is Unverified.

### 2.9 Restore with non-cooperating SQLite clients — REL-03

**Status: Not established (Attested).** Restore exclusion of non-cooperating SQLite clients is not established. Online replacement of a live database is not supported and not claimed to work. The supported boundary is documented stop/quiesce with cooperating maintenance only.

### 2.10 Claude independent review — REL-07

**Status: Absent (Attested).** The Claude independent review is absent from the available record. No Claude findings exist to report, and none are fabricated here. If a Claude review arrives, it will be reconciled before release.

### 2.11 Source-export screening — REL-04

**Status: Attested, private review only.** The privacy-screened source export used for review contains 295 unmodified exact Git blob files and 20 screened historical files; its post-export privacy scan reported 0 exact findings, 88 heuristic findings (9 allowlisted), 0 unscanned artifacts — with the stated limitation that this does not prove absence of all secrets. The export is a review copy, not the authoritative checkout and not a public release. Any future public export requires its own screening, as do the full original candidate/history and the final public export.

### 2.12 Security audit and reporting route

**Status: Not performed; route intended, not yet live.** No security audit of the candidate or of the final packaged binary has been performed. The intended security reporting route is GitHub private vulnerability reporting on the public repository (approved in principle — SM-CHIEF-RELEASE-PREP-02, Dec 7, 2026), but the public repository does not exist yet and the route must be enabled and verified before it is advertised as available. Until then, report suspected issues privately to the party who supplied you this preview. Do not present any document in this package as a security audit or as evidence of zero vulnerabilities.

---

## 3. Evidence-status table

| Claim | Status |
|---|---|
| A01–A07 accepted for controlled Developer Preview scope | Attested |
| Sealed validation: 63 PASS / 0 FAIL / 0 SKIP; 901 primary Rust executions each; 319 integration regressions + 1 unit regression; Python 156 + 5 subtests; 40/40 authorization repetitions | Attested (counts overlap — do not sum) |
| Real-host qualification (non-root, ext4, user-systemd/timer, 60 cycles, lifecycle) | Attested |
| Real-host-qualified binary SHA-256 `4dcfafb4…` ≠ post-fix binary SHA-256 `02d4dd54…` | Attested |
| DP-17 Obsidian visual acceptance PASS_WITH_DOCUMENTED_LIMITATION_SM07_F04 | Attested |
| Grok: Developer Preview ready subject to SM07-F04; GA not ready; did not re-execute tests | Attested |
| Claude independent review | Absent (Attested) |
| Privacy acceptance ACCEPTED_WITH_DOCUMENTED_LIMITATIONS | Attested |
| 03A-C1 pattern absent from A07 candidate; closure accepted (owner acceptance at `ebb277c0…`; Chief independently resolved the chronology question Dec 7, 2026) | Closed |
| Repository access resolved (wnclogiclab, least privilege) | Verified |
| Final-package smoke test | NOT_RUN |
| Distribution package / download location / final checksum | Does not exist yet (Unverified — packaging not started) |
| Windows / macOS qualification | Not in scope (Verified) |
| Production qualification | Not qualified (Attested) |
| Cross-distro / cross-filesystem behavior | Unverified |
| Real-host service activation | NOT_RUN |
| Final binary network behavior / exact export contents | Unverified |
| Gaming / personal-desktop profile qualification | Unverified |
| Ollama config flag / `ai`-profile consent | Unverified |
| Restore with non-cooperating SQLite clients | Not established (Attested) |
| Security audit | Not performed |
| Security reporting route | Intended: GitHub private vulnerability reporting — not yet live (public repository does not exist yet; verify before advertising) |
| Pricing | None — no price exists (Verified) |

---

## 4. What this means for a release decision

Engineering qualification accepted for the controlled Developer Preview scope is **not** a release authorization by itself. A release decision additionally requires, at minimum: the final-package smoke test passed on the exact packaged bytes; the distribution license applied (owner decision SM-OWNER-LICENSE-01, PolyForm Noncommercial 1.0.0 — decided Dec 7, 2026; applied in this release candidate with the rights/notices audit complete and the third-party notices file carried) with the rights/notices audit stated; the Claude review reconciled or its absence explicitly decided on; and explicit owner approval of the exact candidate, license, target, and artifacts. None of those later gates is granted by this document.

*Release-preparation candidate — Dec 7, 2026. Publication requires independent Chief review and explicit owner approval.*
