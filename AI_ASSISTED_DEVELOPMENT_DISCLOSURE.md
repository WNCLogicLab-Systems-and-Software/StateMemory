# AI-Assisted Development Disclosure — StateMemory

**Status: finalized for the release-preparation candidate — branch `release-prep/developer-preview-2.0.0-alpha.0`. Publication requires independent Chief review and explicit owner approval. Nothing in this document is a finding that AI wrote any specific StateMemory code, and nothing in it is a finding that AI did not. It records only what the git history shows, what it does not show, and what the owner has confirmed.**

| Field | Value |
|---|---|
| Product | StateMemory 2.0.0-alpha.0, Developer Preview |
| Release-preparation candidate | `KurtusCobain/logiclab-statememory`, branch `release-prep/developer-preview-2.0.0-alpha.0`, from the frozen baseline `candidate/assignment-07`, commit `82fddf0920977929c65a215fd0b48b04b6ee8327`, tree `c0ef5c7ff547711288af48b0fe8753340e942b57` |
| Date | December 7, 2026 |
| Prepared by | Spark, Director of Operations & Intelligence (drafting and preparation only) |
| Authority | Owner licensing decision SM-OWNER-LICENSE-01 and release-preparation approval SM-CHIEF-RELEASE-PREP-02 (Dec 7, 2026) |
| Sources | `prep/01_Rights_Inventory_2026-12-07.md` (read-only GitHub API audit as `wnclogiclab`) |

## Evidence labels

- **Verified** — established first-hand in the rights-inventory audit (GitHub API response, or downloaded candidate tree).
- **Attested but unverified** — stated in a supplied WNC record, not independently re-proven.
- **Unverified** — checked and not established.
- **No access** — the record exists but was not reachable.

## 1. What the git history shows — Verified

The full commit history reachable from the candidate branch was enumerated read-only via the GitHub API (`list_commits`, `perPage=100`, pages 1–10, plus an empty page 11 confirming exhaustion): **955 commits, 955 unique SHAs, dated 2026-08-18T22:48:04Z to 2026-12-07T22:29:37Z**. Root commit `02388273ee92…` ("feat: establish StateMemory database foundation").

- **Single-account authorship.** 954 of the 955 commits resolve to the GitHub user **KurtusCobain** (git author names KurtusCobain / Austin / WNCLogicLab, all on the same noreply address `73853854+KurtusCobain@users.noreply.github.com`). The remaining 1 commit is `github-actions[bot]` (`915bc332…`, 2026-09-20, "chore: normalize StateMemory V2 Rust workspace") — a mechanical workspace normalization of existing first-party code, which holds no copyright interest. No commit was authored or committed by any other GitHub user. All 20 PR merge commits (PRs #1–#3, #9–#12, #14–#23, #25–#27) were authored by KurtusCobain from `KurtusCobain/*` head branches.
- **No co-authorship recorded anywhere.** Zero `Co-authored-by` trailers and zero `Signed-off-by` trailers in the 955-commit history. Zero mentions of any GitHub user other than KurtusCobain.
- **"Antigravity" appears in exactly two commit messages, as assignment labels — not as authorship:**
  - `c02e6348dea0…` (2026-12-07T03:56:33Z, author KurtusCobain) — "Assign 04-C3 (SM04-ANTIGRAVITY-03): enforce 04-F04 destination identity continuity"
  - `25509903ed92…` (2026-12-07T05:59:58Z, author KurtusCobain) — "Assign 05 (SM05-ANTIGRAVITY-01): Linux installation, setup, service control, rollback and uninstall"
- **No other AI attribution in the history.** "Claude", "GPT", "Codex", "Grok", "ChatGPT", and "AI-generated": **0 mentions** in any commit message. No commit message states that code was written by an AI agent, and no commit message states that it was not.

## 2. What the owner has confirmed

**The owner confirms StateMemory was developed with AI assistance under his direction.** (SM-CHIEF-RELEASE-PREP-02, Dec 7, 2026.)

The owner further confirms (SM-OWNER-LICENSE-01, Dec 7, 2026) that KurtusCobain is his GitHub account, that he owns the StateMemory code, and that he intends to license it through WNC LogicLab. The copyright attribution is `Copyright (c) 2026 Austin Alan Bercaw-Bond, licensed through WNC LogicLab`.

## 3. What is known — and what is NOT known

### Known (Verified)

- The code in the candidate tree traces to a single GitHub account, KurtusCobain, with the one bot normalization commit noted above.
- Two commits carry Antigravity assignment labels in their messages. The labels show that work assigned under an Antigravity assignment entered the history under the KurtusCobain identity, with no co-author trailer.
- No rights statement, license, contributor agreement, or AI-attribution statement exists anywhere in the 370-file frozen candidate tree (Verified — full-tree scan; see rights inventory §3). The license and attribution in this release candidate are the PolyForm Noncommercial 1.0.0 terms applied by the owner decision, not statements found in the frozen tree.

### NOT known (Unverified)

- **Who or what actually wrote the code in the two Antigravity-labelled commits.** The git record shows the account under which the commits were made; it does not record whether the code was typed by the account holder or produced by an AI agent operating under that account. The owner's confirmation covers AI assistance under his direction generally; it does not attribute those two specific commits to AI, and this document does not infer that it does.
- **Whether any other commit in the 955-commit history involved AI assistance, and in what scope.** The absence of AI mentions in commit messages is not evidence of absence: nothing in the record requires AI assistance to be labelled, and no commit message claims the code was written without assistance. The owner confirms AI assistance was used under his direction; the record does not map that assistance to specific commits.
- **Whether any AI agent's terms affect ownership or licensing of the code.** No agent terms have been reviewed as part of this disclosure, and no conclusion is drawn here. No legal review has been performed on this disclosure.

This is a disclosure and attribution question for the owner and the Chief of Staff — not a finding of third-party ownership, and not a finding that any specific code is or is not AI-generated.

## 4. Disclosure (finalized for the release candidate)

> **Development note.** StateMemory 2.0.0-alpha.0 was developed under a single GitHub account (KurtusCobain). The owner confirms StateMemory was developed with AI assistance under his direction. Two commits in the history carry Antigravity assignment labels (`c02e6348…`, `25509903…`, December 7, 2026); the commit record does not state whether the code in those commits was written by the account holder or by an AI agent operating under that account, and no co-authorship is recorded. The owner confirms he owns the StateMemory code and licenses it through WNC LogicLab under PolyForm Noncommercial 1.0.0, with separate commercial licensing rights reserved.

## 5. What this document does not do

- It does not claim AI wrote any specific StateMemory code. No source says so.
- It does not claim AI did not write any specific StateMemory code. No source says so either.
- It does not change the frozen candidate, its history, or any commit. The frozen candidate (`82fddf09…` / tree `c0ef5c7f…`) is not modified by this document.
- It does not authorize distribution, publication, or release. That remains a separate owner gate, requiring independent Chief review and explicit owner approval.
- It does not import attribution from another product. The AIProgram `LICENSE` naming "Austin Alan Bercaw-Bond" is a different product and does not establish StateMemory's copyright holder or its AI-assistance position; StateMemory's holder line is confirmed by the owner's own decision for StateMemory.

---

*End of disclosure. Prepared Dec 7, 2026 by Spark, Director of Operations & Intelligence. Publication requires independent Chief review and explicit owner approval.*
