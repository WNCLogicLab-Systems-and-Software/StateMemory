# StateMemory 03C-04 scoped diagnostic context

Owner forwarding accepts03C03/C1 with limitations at1efb657cf670e872d87a6cceb80a7f359b943507,
tree48aceb92cf910a50e475b9e964e52d649e559b4a. Historical qualification remains unchanged.
Only03C04 is authorized;03C05 remains gated.

## Design and command

`ai-context --project PROJECT --authorize-export [--config PATH] [--profile core,developer]
[--budget-bytes N] [--format json|prompt-safe]`

Default compactJSON. Minimum4096, default32768, maximum65536 bytes, including final
newline and prompt-safe framing. CLI rejects database overrides, historical mode,
implicit collection/consent acknowledgement and unknown options. Missing/malformed
configuration or consent denies before evidence acquisition with fixed messages.
Developer must be enabled and consented. Default scope is configured Core/Developer
intersection; requested profiles narrow it and cannot enable another profile.
AI observation is neither required nor sufficient. Scope cannot include AI, desktop,
gaming or Work observations. Explicit invocation-only `--authorize-export` is required
in addition to existing consent and CollectionAuthorizer. It authorizes this local
return for this project/scope only; no persistent permission, config field or shared
policy semantic changes are introduced. Existing evidence-preview has no separate
export-permission mechanism; its admission/final checks are reused, not broadened.
No provider, network, clipboard, file publication, model or automatic execution.

## Evidence and minimization

Reuse C1 header-first bounded storage readers through narrow project-only extensions,
existing checkpoint validation/comparison helpers, timeline selectors and diagnostic
coverage. Do not run the whole-computer projection or full diagnostic/runtime export.
Current project/environment and associated runtime/descriptor/request evidence precede
optional global Core OS/hardware/graphics platform context. The latter is explicitly
global with project applicability/compatibility not inferred. No unrelated project or
unassociated Developer manager inventory is included. Relevant project timelines are
bounded independently from global context; no global event can consume project slots.
Known-good comparison uses available project/environment hashes and Git HEAD only;
runtime comparison and recovery/pre-failure intervals are not performed by this
compact producer and are disclosed as limitations. No new diagnostic inference engine.
Absent checkpoint means no historical comparison; recent observations remain historical
observations rather than an invented baseline interval. Unavailable checkpoint/evidence
is distinguished from absence. Missing coverage is not healthy or observed absence.

Use explicit typed field projections. Opaque project/record/repository/worktree/runtime
identities remain stable; arbitrary subject IDs, absolute paths, URLs/remotes, environment,
source contents, opaque details, conversations, prompts, credentials and unrecognized
fields are omitted. Descriptor paths are project-relative or redacted. Individual
strings max256UTF8 bytes, arrays max8, depth max4. Known hashes/IDs are validated;
unknown user text remains explicitly untrusted. Sensitive-shaped text containing
absolute paths, URL/connection syntax or credential markers is replaced by a fixed
redaction marker before presentation. This cannot identify every possible secret.
Canonical SQLite values are never modified. Source clocks retain stored semantics;
legacy/unqualified clocks are labeled as such, not proof of current verification.

## Envelope, framing and budget

New query-only envelope version1. Trusted schema/labels and untrusted observed values
are distinct; every projected free string is inside an `untrusted` field. Project and
evidence references are scope-local opaque identities, never global prefix ordinals.
Unrelated project inserts cannot alter output references or relevant selection limits.
All observed text escapes control/ANSI, bidi, zero-width formatting and newlines;
JSON quoting preserves structural boundaries. Prompt-safe output contains a fixed
instruction preamble and one JSON envelope whose angle brackets, ampersands and
backticks in observed values are escaped as JSON Unicode sequences. Observed strings
cannot end the data envelope or create trusted headings. This is framing, not LLM
prompt-injection immunity; values are evidence, never instructions/execution authority.

Acquisition defaults: at most2records per selected state type, selected state JSON
max128KiB each/1MiB aggregate per current-state reader (V1 and V2 separately), timeline8events per stream, checkpoint1 with128KiB raw
cap, fixed diagnostic collector coverage. Metadata enumeration/scalar JSON association
may inspect more stored text internally; no constant-time DB-work claim. Lookahead
payloads are not decoded. Oversized/unavailable selected sources are reported explicitly.
Priority: envelope/project identity and authority, checkpoint/comparison, current facts,
project changes, coverage/freshness, optional global platform, investigative questions.
Budget fitting removes optional whole records/sections deterministically and records
omissions. It never cuts JSON bytes mid-value or claims omissions do not exist. A
minimum-envelope failure returns a bounded structured error. Both formats have the
same budget and evidence admission. Final exact policy revalidation occurs after
serialization/fitting immediately before returning the local command output.

## Implementation and verification plan

1. Native CLI RED: positive export, scope/consent/flag denials, configured DB binding,
project/canonical/hidden/unselected noninterference, budget, privacy/framing, chronology,
checkpoint/retention, read-only and offline controls; preserve all171 inherited names.
2. Narrow project/context options in existing bounded V1/V2 and timeline/checkpoint
readers; preserve old wrappers/defaults. Add ai_context module and local CLI branch.
3. Focused GREEN, independent scoped security/correctness review; fix substantiated
findings. Full63-gate precommit, separate frozen commit/tree, full63-gate exactrun,
frozenPython156+5, complete authorization suites and40repetitions if shared enforcement
unchanged (120 if changed). Existing source/wire/schema/dependencies remain frozen.
4. Safe staged scanner adapter only; unknown host/machine exact values NOT_SCANNED,
23disclosed cumulative heuristics and historical105/192/13 retained, no allowlist growth.
Package exactdiff, source identities, review, RED/GREEN, screened synthetic examples,
allfailed/superseded receipts, complete verifiers, count reconciliation,171carried+new
named results, campaign, privacy, manifest and mechanically validated ZIP/JSON/SHA256.

## Export authorization matrix

| Request / policy | Result before evidence acquisition |
| --- | --- |
| Missing project or invocation export flag | Deny |
| Missing/malformed config, disclosure absent, empty/revoked Developer consent | Deny |
| AI profile alone, historical/admin mode, database override | Deny |
| Enabled/consented Developer plus explicit export flag | Project-local Developer context |
| Enabled/consented Core also requested/configured | Add labeled global platform context |
| Explicit Developer-only scope | Exclude Core; never expand configuration |
| Config changes during acquisition | Final existing authorizer check denies publication |

## Version 1 schema and limits

Root: protocol/version, authority, causation, export_authorization, scope, project,
checkpoint, facts, changes, coverage, suggested_investigations, limitations, bounds.
Facts carry opaque ref, canonical source stream/type/profile, context_scope,
applicability, evidence_kind, freshness, three qualified clocks and typed values.
Changes carry project-local ref/stream, historical_change, stored clock, untrusted
labels and at most8 allowlisted changed-field names. Coverage carries fixed collector
identity/status and qualified clocks. Checkpoint status is absent, unavailable or
known_good, with validatedpcp-24hex identity/success enum/timestamp and explicitly
partial comparison. Malformed selected checkpoint evidence reports unavailable rather
than silently falling back to an older checkpoint or claiming no checkpoint exists.
The current readers may report unavailable for an oversized selected record; they do
not decode oversized lookahead. Limits include2 per state type,8 timeline rows per
stream,8 descriptors/refs/changed-fields,256UTF8 projected string bytes and fixed12
coverage source IDs. The fixed schema limits nesting; there is no recursive arbitrary
JSON export. Bounds.omitted uses fixed producer limitation codes or whole-section
budget codes; bounds.truncated discloses every selection/string/collection/output cap.
Recognizable credential prefixes and Windows/absolute/home path shapes are redacted;
unknown secrets, hostnames and arbitrary user text cannot be identified exhaustively.
Opaque IDs are stable references, not authentication or anonymization guarantees.
