# Security policy

> **Release-preparation candidate — branch `release-prep/developer-preview-2.0.0-alpha.0`. Not a public release. Publication requires independent Chief review and explicit owner approval.**

StateMemory is a source-available Developer Preview (version 2.0.0-alpha.0). It is observation-only software for non-root Linux. No production suitability, privileged execution containment, live-inference certification, or response-time SLA is promised.

## Reporting a vulnerability

**Intended route: GitHub private vulnerability reporting on the public repository.** (Approved in principle — SM-CHIEF-RELEASE-PREP-02, Dec 7, 2026.)

**This route is not yet live, and must not be treated as available until it is verified.** The public repository does not exist yet, and private vulnerability reporting can only be enabled and verified when the repository is created. Do not use a GitHub security-advisory form for StateMemory until the public repository exists and the route has been verified and recorded in the release record.

Until the route is live:

- **Do not post a suspected security issue publicly.** Do not file it in a public issue tracker, a public forum, or social media.
- **Report it to the party who supplied you this preview, through the channel they gave you.** If you received this preview under written evaluation terms, use the private channel named in those terms.
- Do not send secrets, exploit payloads, or sensitive records through ordinary email or any public channel. Do not include live unrelated workstation data, credentials, tokens, or private keys in any report.

**No other product's route applies to StateMemory** — in particular, do not use the AIProgram private-vulnerability-reporting route for StateMemory; that route was decided for a different product.

## What to include in a report

When you report a suspected issue, include:

- The affected source revision (release-preparation branch `release-prep/developer-preview-2.0.0-alpha.0`, from frozen baseline commit `82fddf0920977929c65a215fd0b48b04b6ee8327`; or the binary version and SHA-256 you actually ran, from `statememoryd version`).
- The boundary violated, if you know it (for example: evidence appearing that should never be collected, a file written outside the expected state/config/vault roots, a privileged action accepted).
- Prerequisites and a minimal synthetic reproduction. Use synthetic or scratch data only — never live production data, real credentials, or real vault content.
- Impact, as you understand it.

Never include live unrelated workstation data, credentials, tokens, private keys, or personal data in a report.

## Scope and limits of this policy

- StateMemory's privacy model excludes unrestricted source content, conversations, prompts, AI responses, terminal transcripts, logs, browser history, clipboard, message history, credentials, API keys, tokens, and device identifiers (serials, UUIDs, MAC/IP addresses, SSIDs, EDID data). If you find any of these in StateMemory output, that is a reportable finding — follow the reporting route above. (Verified — candidate top-level `README.md`, 03-ARCHITECTURE.md.)
- The privacy acceptance for the candidate was **ACCEPTED_WITH_DOCUMENTED_LIMITATIONS** — a bounded corrective assignment, not a public-release, production-deployment, or comprehensive privacy certification. Scanner success is limited to its documented scope and does not prove absence of all private information. (Attested — transition package PRIVACY_02D_ACCEPTANCE.md.)
- No security audit of the final packaged binary has been performed. The final-package smoke test is **NOT_RUN** (Attested — transition package 08-RELEASE-ACCEPTANCE.md). Do not present this document as a security audit or as evidence of zero vulnerabilities.
- Denies, revocation, and capability checks must remain fail closed: scope expansion without `--acknowledge-privacy` fails closed without modifying `config.json`; AI-context export without `--authorize-export` is denied; destructive uninstall/purge options fail closed unless their explicit confirm token is provided. (Verified — candidate `v2/src/cli.rs`, `v2/src/config.rs`; transition package INSTALLATION_PROVISIONING_05 §2/§4.)

## Out of scope

- Reports about the frozen Python V1 copy (`src/statememory/` + `tests/`) as a live engine: it is a regression oracle only, not the live engine. (Verified — candidate `v2/README.md`.)
- Reports about Windows or macOS behavior: neither is supported or in scope. (Verified.)
- Reports about automatic repair, package management, or fleet behavior: none exists in this preview. (Verified.)

*Release-preparation candidate — Dec 7, 2026. Publication requires independent Chief review and explicit owner approval.*
