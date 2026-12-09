# Known limitations

> **StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.** Source-available under PolyForm Noncommercial 1.0.0 — **not** OSI open source. Not a production release and not general availability (GA).

Every limitation below is something you may actually hit. Each entry says what happens, what it means for you, and what to do. Nothing here is a reason to silently work around a problem and keep going — if a limitation blocks your evaluation, stop and report it through the channel that supplied you this preview.

**Evidence labels:** **Verified** = checked first-hand from the candidate source or a recorded verification run. **Attested but unverified** = stated in a prior qualification record, not independently re-checked here. **Unverified** = checked and not established. **No access** = a surface that could not be reached.

## 1. Scope limits — what this preview is not

| Limit | What it means | What to do |
|---|---|---|
| **Linux only, non-root only** (Verified) | Runs on non-root Linux only. Windows and macOS are not in scope; root is explicitly refused. | Do not attempt to install elsewhere. If you are on Windows or macOS, this preview is not for you. |
| **Kubuntu/ext4 evidence only — REL-02** (Attested) | Qualification evidence is Kubuntu/ext4, non-root, limited duration. No GA or cross-distro guarantee. Other distributions, filesystems, or desktop environments are **Unverified**. | If you run another distro or filesystem, expect untested behavior and report what you find. Do not assume another setup is equivalent. |
| **No GA** (Attested) | Developer Preview only. Independent review: controlled Developer Preview ready subject to SM07-F04; **GA not ready**. | Do not use for production, for anything irreplaceable, or as a dependency of other work. Keep backups. |
| **No automatic repair** (Verified) | StateMemory is observation-only. It never repairs, never manages packages, never takes action on your behalf. | Do not expect it to fix anything. It tells you what changed; you decide what to do. |
| **No automatic diagnostic accuracy** (Verified) | Diagnostic output is evidence grouped into candidate-change groups (`project-state`, `build-dependency-inputs`, `runtime-toolchain`, `system-software-context`, `system-context`). Groups are **not rankings** — no score, probability, likelihood, severity, or preferred suspect. Every report states `causation: not-inferred`. | Treat every diagnosis as "these things changed around the failure" — never as "this change caused it." |
| **No fleet correlation** (Verified) | Single-machine observation only. | Do not expect cross-machine comparison. |
| **No universal platform / security / accuracy claims** (Verified) | None are made, anywhere. | If you see such a claim in any draft or message, it is wrong — report it. |
| **Gaming and Personal Desktop profiles** (Unverified) | The `gaming` and `personal-desktop` profiles exist in source, but whether they are qualified for Developer Preview use is **Unverified**. | Do not enable them for preview evaluation without further confirmation. Core and Developer are the preview profiles. |
| **No pricing** (Verified) | There is no price for this preview. | Do not quote one. |

## 2. SM07-F04 — Obsidian changes generated view files (owner-accepted for Developer Preview)

**What happens:** Obsidian serialization changes the raw bytes of generated `.canvas` / `.base` files. The generated-file manifest preserves the *view* (what you see in Obsidian), but structural updates to those files may stall — StateMemory may not be able to apply its next structural update to a file Obsidian has rewritten.

**Disposition (Attested):** owner-accepted temporarily for Developer Preview. A code change is deferred; the Chief of Staff will review it in future. This document (and the workaround below) is the mitigation.

**What it means for you:** your Obsidian views keep working, and your history is safe — this is a generated-view problem, not a data-loss problem. But a generated view can go stale, and if you edit a generated file in Obsidian (or Obsidian rewrites it), StateMemory may not be able to update that file structurally until you apply the workaround.

**Also note (Attested):** actual Obsidian visual acceptance (DP-17) was recorded as PASS_WITH_DOCUMENTED_LIMITATION_SM07_F04, including 4/4 and 35/35 project rows — but visual screenshots do not independently prove every owner-register interaction.

### The workaround — follow it exactly

The documented workaround:

1. **Close Obsidian** before editing the affected generated view.
2. **Back up the affected `.canvas` or `.base` file** to an explicitly chosen safe location **outside** `Generated`. **Verify the copy** — open it and confirm it is complete.
3. **Review whether it contains intentional customizations or private content.** If it does, decide deliberately what to do with that content; do not discard it casually.
4. **Only if you want to discard that generated template**, remove **that specific file** under the correct vault's `Generated` directory.
5. Run `statememoryd reconcile` with the intended configuration.
6. **Reopen Obsidian and verify the view** — confirm the regenerated view looks right.
7. **Never remove the whole vault, `Notes/`, attachments, manifest, or database.** Those are not the problem, and removing them destroys your history and your own notes.

**Related — privacy revocation:** if privacy revocation reports a preserved human-file conflict, inspect and handle that specific file yourself; **do not claim all user-modified content is automatically removed**. Tested static templates had no private project data; that does **not** establish that arbitrary user-modified files are safe.

## 3. SM07-F01 — Live timestamp differences on reconcile (expected behavior)

**What happens (Attested):** reconciling produces live timestamp differences. A file regenerated now carries a new timestamp even if its content is unchanged.

**What it means:** this is expected freshness behavior, not corruption and not a failed reconcile. Distinguish *semantic* idempotency (the same facts) from *byte* idempotency (the identical file). A regenerated view with a new timestamp but the same content is a successful reconcile.

**What to do:** if a reconcile changes only timestamps, treat it as normal. If content changes unexpectedly, investigate — and if Obsidian is involved, see SM07-F04 (§2) before editing anything.

## 4. SM07-F03 — Historical EACCES in read-only inspection copies (closed)

**What happens (Attested):** a historical `EACCES` (permission-denied) error appeared in read-only inspection copies.

**Disposition:** closed as an inspection-copy artifact. It was an artifact of how the inspection copy was made, not a defect in StateMemory's data or behavior.

**What to do:** if you see an `EACCES` error while inspecting a *copy* of StateMemory data, check the copy's permissions first before concluding StateMemory is at fault. If you see one against the live database or live vault, report it — that is a different situation and is not covered by this closure.

## 5. REL-01 — Locally built binaries differ across builds

**What happens:**

- Real-host-qualified binary SHA-256: `4dcfafb4f23bd15e03484d7b8f8393302483fda254bc67e59122c21a69ad5ec7`
- Post-Projects.base-fix release binary SHA-256: `02d4dd5479c6de4c01221138097111b6ed048663d9366e24676d76d7e6867849`

**What it means: do not claim identical binaries.** StateMemory 2.0.0-alpha.0 is distributed as source only — no prebuilt downloadable binary is released. Any locally built qualification binary is distinct from prior qualified binaries and from the source distribution itself. Earlier real-host qualification does not automatically cover newly built binaries.

**What to do:** build `statememoryd` from source, confirm `statememoryd version` reports `2.0.0-alpha.0`, record the built binary SHA-256 you actually ran, and consult [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md) for current smoke-test status.

## 6. REL-02 — Limited host and duration evidence

Covered in §1. Qualification evidence is Kubuntu/ext4, non-root, limited duration only. There is no GA or cross-distro guarantee. Other environments are **Unverified**.

## 7. REL-03 — Restore and non-cooperating SQLite clients

**What happens (Attested):** restore exclusion of non-cooperating SQLite clients is **not established**. StateMemory cannot guarantee that another process holding the database open will be excluded or quiesced during a restore.

**What it means:** an online restore — replacing the live database while something is using it — is **not supported and not claimed to work**.

**What to do:**

1. Stop the resident observer and timer first: `statememoryd service stop`.
2. Confirm nothing else holds the database open.
3. Restore to a **separate** file first (the default restore target is a new timestamped file, not the live database — Verified, candidate `v2/src/cli.rs`), and verify it before replacing the live database.
4. Only replace the live database with `--allow-replace` / `--replace` after that verification, with the service still stopped.
5. Never restore over a live, in-use database and assume it worked.

## 8. REL-04 — Public source distribution privacy screening boundary

**What happens:** the intended public source distribution undergoes privacy screening over the shipped file set (`v2/tools/private_information_scan.py` and residual tree checks).

**What it means for you:** privacy scanning is bounded to its documented rules and does not by itself prove the absence of all private information. Private development history remains private and separate from the source distribution.

**What to do:** report any unexpected private information found in the source distribution or command output through the security reporting channel in [SECURITY.md](SECURITY.md).

## 9. REL-05 — Distribution license

**Resolution:** StateMemory 2.0.0-alpha.0 is distributed as **source-only, source-available software under PolyForm Noncommercial 1.0.0** (commercial rights reserved; **not** OSI open source). `v2/Cargo.toml` carries `license = "PolyForm-Noncommercial-1.0.0"` with `publish = false`, the root `LICENSE` carries the PolyForm Noncommercial 1.0.0 text (`Copyright (c) 2026 Austin Alan Bercaw-Bond, licensed through WNC LogicLab`), and `THIRD-PARTY-NOTICES.md` carries the notices for all 51 locked permissive third-party Rust dependency crates.

**What to do:** do not copy, publish, redistribute, or relicense StateMemory or its source outside the terms of the PolyForm Noncommercial 1.0.0 license.

## 10. REL-06 — Repository access

Closed for the public source distribution; no user action is required.

## 11. REL-07 — Independent review scope

**What happens (Attested):** Claude accepted the earlier 03A-C1 corrective review with documented limitations. Grok's review was received (controlled Developer Preview ready subject to SM07-F04; GA not ready; Grok reviewed supplied artifacts and did not independently re-execute tests).

**What it means:** a separate Claude review of the exact final release candidate is not established.

**What to do:** nothing for preview users. Historical corrective review does not establish independent final-package qualification.

## 12. Other known limits to keep in mind

- **Doctor degraded for missing `sqlite3` (Attested):** in real-host qualification, `doctor` was degraded only for the absent optional `sqlite3` executable; embedded integrity checks were OK. A degraded doctor for that reason alone is the known, expected result.
- **Limited final-package service qualification:** isolated user-systemd observer startup, timer firing and reconciliation passed. Native fixed-name service management, login-shell PATH behavior and interactive Obsidian rendering were not fully qualified. First activation on your machine remains a real check — verify with `statememoryd service status` and `statememoryd doctor`.
- **03A-C1 checkpoint chronology — CLOSED:** The SQLite `datetime()` truncation pattern was verified absent from `checkpoints.rs`, `correlation.rs`, and `incidents.rs`, and the 03A-C1 closure is accepted. No engineering qualification is repeated here.
- **Security reporting route: intended route not yet live until verified.** GitHub private vulnerability reporting on the public repository is the intended route, but it must not be treated as operational until enabled and verified on the public repository. Until then, report suspected security issues privately to the party who supplied you this preview, through the channel they gave you; do not post publicly. See [SECURITY.md](SECURITY.md).
- **Ollama configuration (Unverified):** no dedicated Ollama on/off config flag or endpoint setting was found in the candidate CLI surface; the adapter reads the fixed loopback endpoint (`http://127.0.0.1:11434`). Whether the `ai` profile requires separate consent beyond the ordinary profile mechanism is Unverified — check `statememoryd privacy --profile ai` output before relying on it.

## 13. What to do when you hit a limitation

1. **Stop.** Do not work around it silently and keep going.
2. **Preserve evidence:** note the exact command, the output, the binary version (`statememoryd version`), and the binary SHA-256 if you built one from source.
3. **Check the table above** — most limitations have a specific action (especially SM07-F04 §2 and REL-03 §7).
4. **Back up before destructive steps:** database, `config.json`, and vault `Notes/` — and always `--dry-run` first for purge/uninstall.
5. **Report it** through the channel that supplied you this preview. A limitation you hit during evaluation is useful evidence; an unreported one is not.

*StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.*
