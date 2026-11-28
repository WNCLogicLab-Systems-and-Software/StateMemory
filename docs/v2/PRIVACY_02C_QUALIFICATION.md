# Assignment 02C — adversarial privacy qualification

Engineering evidence only; independent GPT/Grok review remains pending.
The distinct 01C, 02A and 02B commits and canonical DP-01–DP-17 identifiers remain.
Assignment 03 is planning only. No production migration or activation is authorized.

## Exercised coverage

| Directive cases | Executed boundary / test suite |
| --- | --- |
| 1–6 disclosure, consent, configuration, round trips | `authorization_02a`: absent/empty/invalid config, read/write/serialization, legacy intent, scope-aware consent and actual CLI refusal |
| 7–10 collection, invocation counts, disablement, shared scopes | `authorization_02a`: actual central-authorizer counters and empty reconciliation; `privacy_adversarial_02c`: actual executable project scan and disabling |
| 11–14 retained history, ambiguous attribution, filtering, stale outputs | `attribution_visibility_02b`: synthetic v3 migration, idempotence and read-only compatibility; `privacy_adversarial_02c`: all-profile canary matrix, stale startup/revocation exports |
| 15–16 Markdown, Canvas, Bases | `attribution_visibility_02b`: actual generated file inspection and human-file preservation; adversarial resident on-disk view invalidation |
| 17 CLI | actual `statememoryd` scan, inventory, computer-map, status, history, v2-history, historical-inspect, direct developer scan and preview refusal |
| 18–19 IPC/BEAR | `attribution_visibility_02b`: live Unix socket filtering; `authorization_02a`: actual resident BEAR ingestion/revocation |
| 20–21 logs/errors/counts/metadata | stdout/stderr canary searches, exact visible history counts, filtered direct-scan revisions, redacting scanner |
| 22–24 explicit history, reactivation, resident changes | executable historical states query and reactivation; invalid resident policy; configuration revoked inside an actual synthetic mise subprocess |
| 25–26 human modifications and conflicts | existing generated ownership/02B preservation-and-conflict regression; generic resident privacy-conflict notification |

Canaries cover Core, Developer, Gaming, AI, Personal Desktop, Work and unresolved
attribution. Positive evidence must appear while authorized before a negative
assertion is accepted. Fixtures use disposable database/generated/runtime roots,
explicit configuration and development isolation flags. No production service is
started, stopped, installed or changed by these tests.

## Regressions corrected

Resident reload booleans are not broadcasts. Each consumer now tracks its applied
projection revision independently of collector configuration. Startup invalidates
previous exports before IPC admission. Policy refresh uses retained evidence only,
without invoking collectors, including while paused. Write/cleanup failures
propagate instead of advancing a false successful-refresh checkpoint.

Direct V2 CLI scans defer lower-level unfiltered snapshots, recheck current policy
before publication, publish visible profiles only, and report visible revisions.
An in-flight policy change aborts ordinary output and refreshes current visibility.
Retained SQLite rows are preserved. These are narrow DP-02/DP-03 corrections found
by adversarial qualification, not new observation capabilities.

## Private-information verification

`v2/tools/private_information_scan.py` distinguishes exact local private-value
checks from heuristics for home paths, identity fields, credentials, token shapes,
and private-key headers. Reports contain only artifact hashes, line numbers and
rule categories; matched values and raw filenames are never copied into reports.
It checks private filenames, empty/unmatched scopes and traversal failures, and
fails on symlinks, non-text and oversized artifacts. Allowlists require exact
artifact/line hashes, rule and reason. Credentials/machine IDs cannot be allowlisted.
The committed allowlist covers fixed synthetic tester-home protocol examples,
deliberate negative scanner fixtures, and the owner-specified engineering
destination in the checkpoint. It never authorizes collected private evidence.

The verifier's two mandatory scanner gates fail immediately on failure. Their
explicit scope includes synthetic protocol fixtures, every changed source/tool,
the checkpoint and new qualification artifacts.
A broader audit of existing docs and the owner demo is separate; its actual FAIL
status is retained rather than hidden or converted into a passing claim.

**Distribution blocker:** the existing owner demo includes workstation-derived
paths. Older engineering documents contain local paths/historical workstation
metadata. These files remain untouched pending separate review and sanitization.
They are not qualified distribution artifacts. A scanner PASS cannot prove the
absence of every possible secret or authorize distribution.

## Remaining limits

Retained SQLite history is hidden, not erased. Human-modified files, externally
copied artifacts, backups and editor caches remain outside erasure claims.
Human privacy conflicts require local owner inspection; ordinary daemon messages
omit private resource names. Revision checks are not a kernel transaction with an
uncooperative concurrent config editor. SM-A02 same-UID filesystem race limitations
remain. Scoped permanent deletion is deferred to Assignment 04.
DP-17 remains OWNER_ACCEPTANCE_REQUIRED. No independent acceptance is claimed.

## Future Assignment 03 — not implemented

- 03A: versioned privacy-aware exports, producer/build provenance, explicit unknown
  values, freshness timestamps and compatibility fixtures.
- 03B: evidence-bound toolchain/hardware identity; static evidence first; only
  allowlisted bounded probes, no arbitrary project execution or installation.
- 03C: small deterministic diagnostic rules, freshness-aware health, optional
  AI/BJARKI/BEAR evidence and privacy-aware native visual views, no repair authority.

Stop for independent Assignment 02 review before implementing these scopes.
