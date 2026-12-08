# Security policy

> **StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.** Distributed as source-available software under PolyForm Noncommercial 1.0.0. Not a production release.

StateMemory is a source-only, source-available Developer Preview (version 2.0.0-alpha.0). It is observation-only software for non-root Linux. No production suitability, privileged execution containment, live-inference certification, or response-time SLA is promised.

## Reporting a vulnerability

**Intended route: GitHub private vulnerability reporting on the public repository — not yet live until enabled and verified.**

Do not use a GitHub security-advisory form for StateMemory unless the route has been explicitly enabled and verified on the public repository.

Until the route is live and verified:

- **Do not post a suspected security issue publicly.** Do not file it in a public issue tracker, a public forum, or social media.
- **Report suspected issues privately to the party who supplied you this preview, through the channel they gave you.** If you received this preview under written evaluation terms, use the private channel named in those terms.
- Do not send secrets, exploit payloads, or sensitive records through ordinary email or any public channel. Do not include live unrelated workstation data, credentials, tokens, or private keys in any report.
- Do not invent a route or use an unverified channel.

## What to include in a report

When you report a suspected issue, include:

- The affected source revision or release version (`2.0.0-alpha.0`, and the locally built binary `statememoryd` version/SHA-256 if built from source).
- The boundary violated, if you know it (for example: evidence appearing that should never be collected, a file written outside the expected state/config/vault roots, a privileged action accepted).
- Prerequisites and a minimal synthetic reproduction. Use synthetic or scratch data only — never live production data, real credentials, or real vault content.
- Impact, as you understand it.

Never include live unrelated workstation data, credentials, tokens, private keys, or personal data in a report.

## Scope and limits of this policy

- StateMemory's privacy model excludes unrestricted source content, conversations, prompts, AI responses, terminal transcripts, logs, browser history, clipboard, message history, credentials, API keys, tokens, and device identifiers (serials, UUIDs, MAC/IP addresses, SSIDs, EDID data). If you find any of these in StateMemory output, that is a reportable finding — follow the reporting route above.
- Privacy acceptance was bounded (**ACCEPTED_WITH_DOCUMENTED_LIMITATIONS**): scanner success is limited to its documented scope and does not prove absence of all private information.
- No comprehensive security audit of StateMemory has been performed, and qualification tests remain governed by [QUALIFICATION_DISCLOSURES.md](QUALIFICATION_DISCLOSURES.md). Do not present this document as a security audit or as evidence of zero vulnerabilities.
- Denies, revocation, and capability checks must remain fail closed: scope expansion without `--acknowledge-privacy` fails closed without modifying `config.json`; AI-context export without `--authorize-export` is denied; destructive uninstall/purge options fail closed unless their explicit confirm token is provided.

## Out of scope

- Reports about the frozen Python V1 copy (`src/statememory/` + `tests/`) as a live engine: it is a regression oracle only, not the live engine.
- Reports about Windows or macOS behavior: neither is supported or in scope.
- Reports about automatic repair, package management, or fleet behavior: none exists in this preview.

*StateMemory 2.0.0-alpha.0 — Source-Only Developer Preview.*
