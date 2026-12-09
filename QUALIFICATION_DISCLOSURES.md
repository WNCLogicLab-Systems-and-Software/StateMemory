# Qualification disclosures — StateMemory 2.0.0-alpha.0

> **StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.** Source-available under PolyForm Noncommercial 1.0.0 — **not** OSI open source. Not a production release and not general availability (GA).

This document states, claim by claim, what was qualified, what was not, and the evidence status of each. It exists so that no reader mistakes controlled Developer Preview engineering qualification for a production certification, a security audit, or general availability.

**Evidence labels:** **Verified** = checked first-hand from the candidate source or a recorded verification run. **Attested but unverified** = stated in a prior qualification record, not independently re-checked here. **Unverified** = checked and not established. **No access** = a surface that could not be reached. **NOT_RUN** = a defined step not yet executed.

---

## 1. What was qualified

### 1.1 Engineering qualification A01–A07 — accepted for controlled Developer Preview scope only

**Status: Attested** (consolidated disposition of prior engineering reviews, not a new execution or blanket security certification).

| Assignment | Accepted scope | Evidence scope (Attested) |
|---|---|---|
| A01 | Developer evidence and diagnostics | Developer promise and evidence contracts |
| A02 | Privacy/authorization and attribution | Consent and privacy contracts; repeated authorization evidence |
| A03 | AI context, CLI and visual evidence | AI context, CLI presentation and visual knowledge contracts |
| A04 | Database lifecycle, integrity, backup/recovery | Database lifecycle contract and destination continuity checks |
| A05 | Installation, provisioning, rollback | Installation provisioning contract; A05-L01 corrected in A07 |
| A06 | Performance and scalability | Performance contract |
| A07 | Real-host and native Obsidian qualification | Real-host validation and native Obsidian DP-17 acceptance |

**What this acceptance means:** the engineering assignments were accepted for the **controlled Developer Preview scope**. It is **not** a release authorization, **not** a production-deployment certification, **not** a security audit, and **not** a comprehensive privacy certification. Earlier records and their individual limits are preserved; this document does not upgrade them.

### 1.2 Sealed validation runs — A07

**Status: Attested** (prior qualification validation records).

The sealed validation report records both full verifier runs at **63 PASS / 0 FAIL / 0 SKIP**, 901 primary Rust executions each (909/908 raw minus 8/7 nested), 319 named integration regressions plus one new unit regression, Python 156 plus 5 subtests, and 40/40 authorization repetitions.

**Counts overlap; do not sum them as unique tests.** The prior Chief review independently checked archive manifests, log hashes, patch reversal, and source identities — not a native rerun.

### 1.3 Real-host qualification — A07

**Status: Attested** (prior real-host qualification record).

Real-host decisions 02/04: dedicated non-root Linux user, ext4, native user-systemd/timer, login PATH, 30-second idle, 60 cycles, termination/recovery/backup/restore/rollback/uninstall. `doctor` was degraded only for the absent optional `sqlite3` executable; embedded integrity checks were OK.

**Binary identity matters (Attested):** qualification used binary SHA-256 `4dcfafb4f23bd15e03484d7b8f8393302483fda254bc67e59122c21a69ad5ec7`. The post-Projects.base-fix release binary SHA-256 is `02d4dd5479c6de4c01221138097111b6ed048663d9366e24676d76d7e6867849`. **Do not claim identical binaries.**

### 1.4 Obsidian visual acceptance — DP-17

**Status: Attested** (prior DP-17 visual acceptance record).

DP-17 owner verdict recorded **PASS_WITH_DOCUMENTED_LIMITATION_SM07_F04**, including 4/4 and 35/35 project rows. **Visual screenshots do not independently prove every owner-register interaction.** The limitation SM07-F04 is owner-accepted for Developer Preview; see [KNOWN_LIMITATIONS.md](KNOWN_LIMITATIONS.md) §2.

### 1.5 Independent review — Grok

**Status: Attested** (prior independent review record).

Grok's verdict: controlled Developer Preview **ready subject to SM07-F04**; GA **not ready**; no genuine release blockers for Developer Preview. Grok reviewed supplied artifacts and **did not independently re-execute tests**. Its competitor comparison is hypothesis-generating, not a fresh market audit or proof of uniqueness.

### 1.6 Privacy acceptance — 02D

**Status: Attested** (prior 02D privacy acceptance record).

The 02D privacy acceptance was **ACCEPTED_WITH_DOCUMENTED_LIMITATIONS** — a bounded corrective assignment, not a public-release, production-deployment, or comprehensive privacy certification. Scanner success is limited to its documented scope and does not prove absence of all private information. Concrete material defects that emerge later must be tracked and corrected; acceptance does not waive the product contract.

### 1.7 Repository access — REL-06 (closed)

**Status: Closed.** Access verification is handled through the release process; no user troubleshooting or action is required.

### 1.8 03A-C1 checkpoint chronology — CLOSED

**Status: Closed.** The 03A defect pattern (SQLite `datetime()` truncating fractional seconds) was verified absent from `checkpoints.rs`, `correlation.rs`, and `incidents.rs`, and the 03A-C1 closure is accepted. No engineering qualification is repeated here.

---

## 2. What was NOT qualified

### 2.1 Locally built qualification binaries vs. source-only distribution — REL-01

**Status: Completed with owner-approved qualification limitations.** StateMemory 2.0.0-alpha.0 is distributed strictly as **source only** under PolyForm Noncommercial 1.0.0; no prebuilt downloadable binary is distributed. Any locally built qualification binary (`statememoryd`) compiled from this source tree is a distinct binary identity from prior qualified binaries (`4dcfafb4…` and `02d4dd54…`) and from the source distribution itself. Final operational qualification recorded 14 passed stages and three owner-accepted limited stages. The qualified local binary SHA-256 was `462cd2fc7b05006b2191dbbb233cb17ea8df77e0f9a02e1ae88eeece41b400e0`. Subsequent documentation-only corrections require an evidence bridge rather than a new native test campaign.

**Consequence:** steps in [INSTALLATION.md](INSTALLATION.md) describe building from source and running the CLI; no claim of full native qualification for a newly built binary may be drawn automatically from earlier real-host qualification of a different binary.

### 2.2 Windows and macOS

**Status: Not in scope (Verified).** Windows and macOS were never qualified and are not supported. Do not attempt to install there.

### 2.3 Production use

**Status: Not qualified (Attested).** GA is not ready. Nothing in the record qualifies StateMemory for production use, for irreplaceable data, or as a dependency of other work. Long-duration behavior (days/weeks of observation, timer firing over time, database growth) is not established by the qualification window.

### 2.4 Cross-distro / cross-filesystem behavior — REL-02

**Status: Unverified.** Qualification evidence is Kubuntu/ext4, non-root, limited duration only. Other Linux distributions, filesystems, or desktop environments are Unverified. A different host is evidence about that host, not a cross-distro claim.

### 2.5 Real-host service activation

**Status: Partially qualified.** The final qualification binary successfully ran as a user-systemd observer and completed timer-triggered reconciliation using isolated, namespaced units with service-specific environment settings. Native fixed-name service management and login-shell PATH behavior were not fully qualified. Obsidian structural checks passed, but interactive rendering and the SM07-F04 workaround were not repeated. The elevated root execution probe was deliberately excluded.

V1 PATH coverage remained unknown in the isolated qualification environment. The vault verifier also flagged an intentionally unmanaged Markdown note without YAML frontmatter. The note was preserved, and no generated-file issue was identified.

### 2.6 Local build network behavior and exact export contents

**Status: Unverified (beyond documented observation scope).** Prior records report no remote transmission of observation data within the accepted scope, but a comprehensive network-behavior audit of every build/runtime path is not claimed. Exact `ai-context` export contents depend on the local workspace; inspect any export before sharing it.

### 2.7 Gaming and Personal Desktop profiles

**Status: Unverified.** The `gaming` and `personal-desktop` profiles exist in source, but whether they are qualified for Developer Preview use is Unverified. Do not enable them for preview evaluation without further confirmation.

### 2.8 Ollama configuration and `ai`-profile consent

**Status: Unverified.** No dedicated Ollama on/off config flag or endpoint setting was found in the candidate CLI surface; the adapter reads the fixed loopback endpoint. Whether the `ai` profile requires separate consent beyond the ordinary profile mechanism is Unverified.

### 2.9 Restore with non-cooperating SQLite clients — REL-03

**Status: Not established (Attested).** Restore exclusion of non-cooperating SQLite clients is not established. Online replacement of a live database is not supported and not claimed to work. The supported boundary is documented stop/quiesce with cooperating maintenance only.

### 2.10 Claude independent review — REL-07

**Status: Historical corrective review available.** Claude accepted the earlier 03A-C1 corrective assignment with documented limitations. A separate Claude review of the exact final release candidate is not established.

### 2.11 Public source distribution screening — REL-04

**Status: Bounded screening over the shipped source distribution.** The public source distribution undergoes final screening with the repository privacy scanner (`v2/tools/private_information_scan.py`) and residual tree checks across shipped source files, license artifacts, third-party notices, and documentation. The preceding screened export contained reviewed heuristic findings. The raw scanner FAIL result was preserved, and acceptance depended on manual review and matching the screened inventory. Documentation changes require renewed export screening. This does not establish the absence of all private information.

### 2.12 Security audit and reporting route

**Status: Not performed; route intended, not yet live until verified.** No comprehensive security audit of StateMemory has been performed. The intended security reporting route is GitHub private vulnerability reporting on the public repository, which must not be advertised as operational until enabled and verified. Until then, report suspected issues privately to the party who supplied you this preview. Do not present any document in this distribution as a security audit or as evidence of zero vulnerabilities.

---

## 3. Evidence-status table

| Claim | Status |
|---|---|
| A01–A07 accepted for controlled Developer Preview scope | Attested |
| Sealed validation: 63 PASS / 0 FAIL / 0 SKIP; 901 primary Rust executions each; 319 integration regressions + 1 unit regression; Python 156 + 5 subtests; 40/40 authorization repetitions | Attested (counts overlap — do not sum) |
| Real-host qualification (non-root, ext4, user-systemd/timer, 60 cycles, lifecycle) | Attested |
| Prior binary identities `4dcfafb4…` and `02d4dd54…` distinct from locally built binaries | Attested |
| DP-17 Obsidian visual acceptance PASS_WITH_DOCUMENTED_LIMITATION_SM07_F04 | Attested |
| Grok: Developer Preview ready subject to SM07-F04; GA not ready; did not re-execute tests | Attested |
| Claude independent review | Earlier 03A-C1 corrective review available; exact final-candidate review not established |
| Privacy acceptance ACCEPTED_WITH_DOCUMENTED_LIMITATIONS | Attested |
| 03A-C1 pattern absent from `checkpoints.rs`, `correlation.rs`, `incidents.rs`; closure accepted | Closed |
| Distribution model | Source-only, source-available under PolyForm Noncommercial 1.0.0 (`publish = false`, no downloadable binary) |
| Windows / macOS qualification | Not in scope (Verified) |
| Production qualification | Not qualified (Attested) |
| Cross-distro / cross-filesystem behavior | Unverified |
| Final package smoke qualification | 14 passed stages; three accepted limited stages |
| Real-host service activation | Isolated observer and timer runtime verified; native fixed-name service CLI not fully qualified |
| Final-candidate Obsidian | Structural checks passed; interactive GUI and workaround not repeated |
| Elevated root execution probe | NOT_RUN |
| Local build network audit / exact export contents | Unverified |
| Gaming / personal-desktop profile qualification | Unverified |
| Ollama config flag / `ai`-profile consent | Unverified |
| Restore with non-cooperating SQLite clients | Not established (Attested) |
| Security audit | Not performed |
| Security reporting route | Intended: GitHub private vulnerability reporting — not yet live until enabled and verified |
| Pricing | None — no price exists (Verified) |

---

## 4. What this means for evaluation

Controlled Developer Preview engineering qualification is **not** a production certification or general availability (GA) guarantee. Use this source-only distribution only for noncommercial evaluation under [LICENSE](LICENSE) (`Copyright (c) 2026 Austin Alan Bercaw-Bond, licensed through WNC LogicLab`).

*StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.*
