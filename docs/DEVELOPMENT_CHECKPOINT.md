# StateMemory Development Checkpoint

## Current candidate

- Assignment 03A-C1 is owner-authorized for corrective implementation and local qualification only (2026-12-01). Protected 03A baseline: `572b5fb75a666456df32094476fbe97d557484aa`, tree `553a8f81612d0b35685db6fa65a2e14c8210e339`.
- Shared chronology contract and limitations: [C1 chronology](v2/EVIDENCE_03A_C1_CHRONOLOGY.md). Exact candidate identity and fresh test/privacy evidence will be bound in the local C1 qualification package after verification. Chief of Staff review and owner acceptance remain pending; 03B remains gated.

- Owner-accepted Assignment 02D source: `d1dc7e45d6dc1ecabdd42260f624c2e9f1deb440` (2026-11-29, accepted with documented limitations). See [acceptance record](v2/PRIVACY_02D_ACCEPTANCE.md).
- Assignment 03A is authorized; any subsequent source changes are new, unqualified candidates.

- Branch: `develop/developer-preview`
- Assignment 01B reviewed baseline commit: `7a17f78e3966a4b007df75221251e7e5633207c0` (Assignment 01 baseline `e6e3e30e9b8666b21642153a5ad3299c979cf54b`)
- Assignment 01C local candidate (`SM-A02`): `af2abddab507fff62d06ba88f1d8530c6682b19f`
- Assignment 02A local candidate (`DP-02`, preserving `DP-01`): `c3da87b59dc8c8fdb9c12cd072b336a02f161c27`
- Assignment 02B candidate (`DP-03`): `31673d4fb5820784a7dbd50acddb7be4dc1e52a7`
- Assignment 02C engineering candidate: this commit on `develop/developer-preview`; exact frozen SHA is recorded in the review handoff evidence.
- Previously independently reviewed candidate: `7a17f78e3966a4b007df75221251e7e5633207c0`

## Active assignment

Assignment 03A — Evidence provenance, freshness and schema compatibility. The owner accepted 02D with documented limitations. Preserve the accepted SHA and separate documentation closure from new implementation. 03B and later work remains gated. Historical documentation and the owner demo remain distribution-blocked. The earlier 02A–02C records below are historical.

### 02A.1 Collection entry-point & collector-to-profile inventory

| Entry point / mechanism | Collector(s) / action | Authorizing profile(s) |
| --- | --- | --- |
| `statememoryd core-preview` / `core-scan` | `CoreHardware`, `CoreOs`, `CoreStorage`, `CoreGraphics`, `CoreDisplays` (`run_core_scan`) | `core` |
| `statememoryd reconstruct-apt` | `CoreAptHistory` (APT history logs ingest) | `core` |
| `statememoryd scan` / `run_scan` / `preview_scan` | `V1CompatibilityScan` (`projects`, `runtime`, `project_environment`, PATH runtimes, `nvm`/`uv`/`rustup`) | `developer` |
| `statememoryd developer-preview` / `developer-scan` | `DeveloperDescriptorsV2` (`collect_developer_descriptors`) | `developer` |
| `statememoryd toolchain-preview` / `toolchain-scan` | `ToolchainContextV2` (`collect_toolchain_context`) | `developer` |
| `statememoryd context-preview` / `context-scan` | `PersonalDesktopContextV2` (`collect_context_snapshot`) | `personal-desktop` |
| `local_ai_scan` (`reconcile` adapter) | `LocalAiV2` (`collect_ollama`) | `ai` |
| `gaming_scan` (`reconcile` adapter) | `GamingV2` (`collect_gaming`) | `gaming` |
| `statememoryd reconcile` / `run_reconciliation` | All V1+V2 adapters (`compatibility-v1`, `core-v2`, `developer-v2`, `toolchain-v2`, `context-v2`, `local-ai-v2`, `gaming-v2`) + `bear_views` | Per-adapter profile; `bear_views` gated to `ai` (moved out of `developer`) |
| `statememoryd observe` / `resident_service` / `resident_observer` / `targeted_observation` | `LiveProjects`, `LiveProjectDescriptors`, `LiveProjectPythonEnvs`, `LiveNvm`, `LiveUv`, `LiveRustup`, `BearProvenanceIngest` (`bear-provenance.sock`) | Live targets: `developer`; BEAR socket/views: `ai` |

### Resolved scope in Assignment 02A (`DP-02`, preserving `DP-01`)

- **Configuration contract & round-trips (`v2/src/config.rs`)**: Added `ProfileSelection` (`DefaultCore` vs `Explicit(Vec<Profile>)`), `consented_profiles`, `historical_access_enabled`, `config_path`, and `policy_revision`; added `observer_config_to_json` / `save_observer_config` preserving omitted `"profiles"` vs explicit `[]` vs selected profiles; removed legacy `is_legacy` silent consent auto-bypass; rejected `null`/malformed/unknown profile and boolean fields fail-closed.
- **Scope-aware privacy disclosure & consent (`v2/src/config.rs`)**: Added `privacy_disclosure_summary` / `privacy_disclosure_json` and updated `enforce_privacy_consent` so new installations (including Core-only) and legacy configs require confirmation and any profile expansion beyond `consented_profiles` fails closed until confirmed.
- **Centralized `CollectionAuthorizer` & live `SharedPolicyState` (`v2/src/authorization.rs`)**: Added `CollectorId`, `CollectionAuthorizer` (with `authorize`, `authorize_shared` intersection bounds, `verify_policy_revision`, and invocation counters), and `SharedPolicyState` (`reload_if_changed` failing closed on invalid config).
- **Universal entry-point enforcement (`cli.rs`, `scan.rs`, `reconcile.rs`, `targeted_observation.rs`, `bear_ingest.rs`, `resident_observer.rs`, `resident_service.rs`, `v2_protocol.rs`)**: Removed silent CLI profile escalation (`--projects-root`, `--mise-executable`, `--context-snapshot`), removed `--dry-run` consent bypass, gated all direct commands (`core-*`, `developer-*`, `toolchain-*`, `context-*`, `reconstruct-apt`), removed config-error swallowing in query/admin commands, moved BEAR rendering from `Developer` to `Ai`, wired live `SharedPolicyState` into `BearProvenanceServer` + `ResidentObserver` + `render_bear_changes`, and allowed empty `"profiles": []` in `validate_v2_snapshot`.

### Resolved scope in Assignment 02B (`DP-03`)

- **Attribution model & Schema v4 (`v2/src/attribution.rs`, `storage.rs`, `v2_storage.rs`, `checkpoints.rs`, `history.rs`, `v2_history.rs`)**: Bumped V1 `SCHEMA_VERSION` and V2 `V2_EXTENSION_SCHEMA_VERSION` to `4`, adding `attribution_profile` and `attribution_status` (`resolved` / `unresolved` with `unknown` profile) across `events`, `observed_states`, `collector_coverage`, `v2_events`, `v2_states`, `v2_collector_coverage`, and `v2_checkpoints`. Deterministic idempotent v3->v4 migration backfills known records to their owning profile and marks ambiguous/unclassified historical records `unknown`/`unresolved`. Read-only consumers support legacy schema v3 DBs without mutating them.
- **Ordinary visibility filtering (`snapshot.rs`, `v2_snapshot.rs`, `computer_map.rs`, `doctor.rs`, `scan.rs`, `obsidian_semantics.rs`, `vault_provision.rs`, `live_server.rs`, `resident_observer.rs`, `cli.rs`)**: Ambiguous (`unresolved`/`unknown`) and disabled-profile records never surface in ordinary views (`current-v1.json` + visible revisions, `current-v2.json` + `profiles` + visible revisions, `computer-map` including `personal-desktop` domain separation and `"artifacts"` gating, `history --summary`, `v2-history --summary`, `status` coverage counts, `inventory`, `project-*` CLI refusal without `Profile::Developer`, `AI OS Evidence.md`, `Views/StateMemory.base`, `Daily/Today.md`, and `live.sock` `publish_event_ids_with_profiles`). Fixed `--config` DB resolution in `cli.rs` query handlers so `cfg.database_path` is honored when `--database` is omitted.
- **Explicit scoped historical access (`v2/src/historical_access.rs`, `cli.rs`)**: Added read-only `inspect_historical_evidence` and `statememoryd historical-inspect` (`--scope`, `--unresolved`, `--all`, `--surface summary|v2-summary|computer-map|events|states`, optional metadata-only `--audit-log`) plus `--include-historical-disabled` policy gating on `history`, `v2-history`, and `computer-map`. All explicit historical inspection requires `historical_access_enabled = true`, triggers no collectors or vault/export mutations, and returns explicit `access_mode: "explicit_historical"`, `retained_historical_evidence: true`, and `requested_scope` labels.
- **Stale output invalidation & privacy conflicts (`generated_manifest.rs`, `generated_cleanup.rs`, `reconcile.rs`)**: Profile disablement/reconciliation prunes unmodified disabled-profile generated views (`Developer`, `Ai`, `Gaming`, and `Core` when `profiles: []`), refreshes `current-v1.json`/`current-v2.json` and shared `Daily`/`Setup History`/`Views/StateMemory.base` surfaces, and preserves human-modified or unmanifested disabled-profile files with explicit `ConflictKind::DisabledProfilePreservedInHumanFile` privacy conflict reports instead of overwriting user content.
- **Operational metadata & deferral**: Necessary operational metadata remains non-profile-identifying daemon/health/schema/checkpoint envelope state (`doctor`, `version`, policy lock/revision checks). Destructive deletion or selective erasure of retained SQLite history remains explicitly deferred to Assignment 04.

## Prior verified checkpoint (Assignment 02B exit gate)

| Command | Result |
| --- | --- |
| `cargo fmt --manifest-path v2/Cargo.toml -- --check` | clean |
| `cargo clippy --manifest-path v2/Cargo.toml --locked --all-targets -- -D warnings` | clean |
| `cargo test --manifest-path v2/Cargo.toml --locked` | lib 348; `attribution_visibility_02b` 5; `authorization_02a` 5; `lifecycle_e2e` 1; `manifest_safety` 23; `privacy_e2e` 2; 0 failed |
| `bash v2/tools/verify_local.sh` | `PASS=61 FAIL=0 SKIP=0` (Artifacts: `v2/verification/20261128T010547Z`) |
| `env PYTHONPATH=src python3 -m pytest -q tests` | passed inside `verify_local.sh` (`PASS`) |

Note: Assignment 01C (`SM-A02`) remains locally committed at `af2abddab507fff62d06ba88f1d8530c6682b19f` and Assignment 02A at `c3da87b59dc8c8fdb9c12cd072b336a02f161c27`; all Assignment 02 commits will be pushed together after Assignment 02C final qualification. Only `docs/DEVELOPMENT_CHECKPOINT.md` was updated after `verify_local.sh` passed (`PASS=61 FAIL=0 SKIP=0`).

## Assignment 02C qualification checkpoint

- Full verifier: `PASS=63 FAIL=0 SKIP=0`, artifacts `v2/verification/20261128T025458Z` after final source edits.
- Rust: 348 library tests; 5 attribution/visibility; 5 authorization; 1 lifecycle; 23 manifest safety; 10 adversarial privacy; 2 prior privacy tests. All passed (394 primary tests; subprocess cases are included in their parent suite).
- Frozen Python V1 regression: 156 passed, 5 subtests passed. Scanner contract: 7 passed.
- Formatting and strict Clippy (`--all-targets -- -D warnings`) passed inside the verifier.
- Expanded review-scope scanner: 22 files scanned, zero findings, 11 exact allowlisted synthetic examples/negative fixtures and explicit engineering-location instructions. Broader historical docs/demo audit remains FAIL/distribution-blocked; no values copied into scanner reports.
- New actual-executable regressions reproduced then corrected resident startup/revocation stale exports, direct single-profile scan disclosure of disabled AI evidence, visible revision counts, in-collector configuration revocation, dry-run no-write behavior, publication failure reporting and authorized historical navigation preservation.
- Resident refresh is projection-only and precedes startup IPC admission; it preserves SQLite rows and human-modified files. Shared dated/system views rebuild from filtered retained evidence without invoking collectors.
- The verifier now supplies disposable default paths and a synthetic config before every test. Development guards remain enabled. Serial scheduling avoids existing process-global environment mutations; internal concurrency and multiprocess adversarial cases remain enabled.
- Auxiliary source review identified and re-reviewed corrections; no introduced P1/P2 finding remained in the final review. This is not independent GPT/Grok or owner acceptance.
- Coverage inventory, privacy scanner contract, limitations and future planning-only 03A–03C scopes: `docs/v2/PRIVACY_02C_QUALIFICATION.md`.

## Open findings (canonical identifiers preserved)

| ID | Disposition |
| --- | --- |
| DP-01 | Accepted — default Core, explicit empty and fail-closed configuration contract. |
| DP-02 | Accepted scoped remediation — authoritative collection and revocation controls. |
| DP-03 | Accepted scoped remediation with documented limitations — carry residual provenance, visibility and consumer compatibility work into 03A/03C. |
| DP-04 | Accepted — conservative manifest ownership and purge safety, including 02D interrupted recovery. |
| DP-05 | Accepted — preserve human-authored and human-modified files, including ambiguous ownership recovery. |
| DP-06 – DP-16 | Unchanged by this assignment; prior status stands, subject to independent review. |
| DP-17 | `OWNER_ACCEPTANCE_REQUIRED` (visual Obsidian inspection by owner). |

The 02D acceptance above is scoped to DP-01–DP-05 and the reviewed corrections. DP-06–DP-16 are not re-adjudicated here; DP-17 still requires owner visual acceptance.

## Remaining safety limitations

- Pre-existing Assignment 01C filesystem containment limitations stand. Human-modified disabled-profile Obsidian files are preserved rather than deleted, leaving manual review responsibility with the human owner (surfaced via `privacy_conflicts`). Assignment 02C adversarial and scanner behavior gates pass for the documented review scope; existing demo and historical document distribution blockers remain. Revision checks do not establish a kernel transaction with an uncooperative config editor. Destructive deletion/erasure of retained SQLite history remains deferred to Assignment 04.

## Next authorized action

Record the documentation-only 02D closure separately. Begin Assignment 03A using the authorized evidence provenance, freshness and schema compatibility plan. Require isolated native qualification and independent review before further assignments. No deployment, public distribution, main merge, release or license decision.

## Production restrictions

Do not modify the production binary, database, config, systemd units/timer, runtime sockets, `~/Knowledge/LogicLab`, backups, BEAR/AIOS, or `demo_vault/`. Development only under `~/Projects/logiclab-statememory-dev` with `STATEMEMORY_DEV=1 STATEMEMORY_ISOLATED=1` and synthetic fixtures. No `sudo`, no merge to `main`, no release, no license decision. See `AGENTS.md`.

Production evidence after qualification: binary SHA-256 `861408e42f14447209709f0bc347044d9a4b393d85351c41cac2bcf045ca65d9` (`size=5223096`, `mtime=1791317427`) unchanged; observer service and scan timer `active`; `~/Knowledge/LogicLab` `mtime=1795677353` unchanged; `demo_vault/` clean in git.

Production protection in this continuation: production binary digest, size and mtime
and vault-root mtime match the preflight baseline; observer and scan timer remain
active. Production database mtime advanced while its existing observer stayed
active, so database byte-for-byte immutability is not claimed. No production write,
restart, migration, installation or service change was performed. Repository
privacy was checked live and remains private; `demo_vault/` has no Git changes.

## Assignment 03A-C1 accepted disposition and 03B-02 candidate

Owner direction for Assignment 03B accepts 03A with documented limitations at
commit `ebb277c035e1c3c8656b2819f1146e007d05600d`, tree
`ed6ad012b26fe377521dd3c442b586bfbc95bdb4`. The owner waived Spark's outstanding
final corrective review; the supplied disposition records GPT-6.2, Claude and
Grok acceptance. This entry records that direction and supersedes the next-action
instruction above; it does not rewrite historical review records or manufacture
an additional review.

The accepted 03B-01 discovery plan authorizes only F01, F02, F08 and F09 for
03B-02. The corrective candidate revalidates standalone preview publication and
collector dispatch, captures descriptors through bounded opened-file identities,
requires explicit authorization for linked-worktree metadata roots, admits fresh
startup policy before watches/projections, and represents desktop environment
values as unavailable through ordinary projections. Raw historical records and
provenance identities remain retained; no schema or dependency change is made.

Qualification uses isolated synthetic fixtures, original authorization assertions,
and at least 100 resident revocation repetitions plus disabled/malformed controls.
Exact post-commit results and source hashes are recorded in the separate review
package. A finite passing streak does not prove intermittent failures absent.
External policy edits and stdout are not a kernel transaction; no elimination of
that documented race is claimed. Persistent adapter internals retain their
existing dispatch/publication contracts outside the standalone-preview correction.

03B-03 and later require review and further authorization. Long-history performance
remains 06; backup/restore remains 04. External BEAR qualification, DP-17 visual
Obsidian acceptance and public distribution sanitization remain outstanding.
Historical provenance is not authenticated. This candidate does not assert owner
or independent acceptance, production qualification or public readiness. No
production access/modification, deployment, publication, main merge, licensing,
new inventory features or Allied Memory writes are authorized here.

## Assignment 03B-02 accepted disposition; 03B-03 authorization

The owner and Chief of Staff accepted 03B-02 with documented limitations at commit
`781e6aa0802f79108ff51b76cf1b823c04465403`, tree
`78227924128c1c11835f1e88be6c8650952a48c5`. Their supplied acceptance verifies
63 verifier gates, 500 Rust executions, 156 Python tests plus 5 subtests,
120 isolated authorization repetitions, 38 named corrective results,
489 package checksums and 424 screened log hashes. This append-only entry records
that disposition without changing historical qualification/review records.

03B-03 authorizes F03 safe command failure evidence, F04 bounded probes, F06
truthful supported runtime discovery and active PATH resolution, diagnostic
coverage consistency, and the specific two-literal mount fixture sanitization.
No runtime manager, schema or dependency expansion is authorized. Broader Git
subprobe-health correction remains 03B-04A; hardware coverage remains 03B-05.
03B-04A and later remain gated pending corrective review and owner acceptance.

Only local synthetic qualification is authorized. No production StateMemory,
database, vault or backup access/modification, sudo, unrestricted discovery,
public publication, deployment, main merge, force-push or licensing change.
Private remote synchronization is read-only evidence; publication requires
separate authorization. Historical provenance is not authenticated. Existing
long-history, backup/restore, external BEAR, DP-17 and public distribution gates
remain outstanding.

## Assignment 03B-03 implementation and pre-freeze qualification

F03/F04/F06 and diagnostic coverage corrections implemented locally. Shared
bounded execution retains 4-second /65,536-byte per-stream limits, static command
failure reasons, concurrent pipe reads and process-group termination/reaping.
Runtime unavailable discovery cannot authorize removal; failed probes preserve
last verified values and clocks. Ordinary retained runtime/Git payloads are
projected without rewriting historical records or provenance hashes. Git local
filters and signature helpers cannot execute through the affected metadata probes.

Pre-freeze full verifier `20261202T212916Z`:63 PASS/0 FAIL/0 SKIP,
556 Rust test executions PASS; frozen Python156 plus5 subtests PASS. Formatting,
locked compilation/build and strict Clippy PASS. The first pre-freeze verifier
54 PASS/9 FAIL was superseded: formatting corrected, and unchanged parity equality
assertions now use synthetic single-runtime PATH/HOME instead of comparing the
frozen Python active-PATH behavior against corrected native live discovery. A
second63-gate pass predates independent review corrections and is also superseded.
Worker review RED/GREEN evidence and scoped re-review dispositions accompany
the review package. Exact post-commit results and original authorization
repetitions will be bound to the committed candidate in the external qualification
record; this pre-freeze entry does not claim those future results.

Separate fixture sanitization commit `796354d87e939c2af80f3ab25a2094aa7924ff3b` replaces
exactly two mount fixture identifiers without weakening assertions or expanding
the allowlist. Additional source scans disclose17 pre-existing synthetic home-path
heuristic findings in runtime_identity.rs and snapshot.rs,0 exact private-value
findings. No additional historical cleanup authorized. The screened package
withholds those full source copies and the raw removed-literal sanitization diff,
retains hashes/line identities, and includes the exact functional patch from the
sanitized intermediate base plus byte-exact current core.rs. Full repository/demo
public distribution is not qualified.

Remaining limits: Git pinned metadata/preflight checks are not a filesystem
sandbox; configuration/object/submodule indirection and mutation races require
separate architectural authorization. Escaped process groups, synchronous spawn
and reap timing, non-Linux unsupported execution and allocator/child RSS are
outside the helper guarantee. Runtime vendor-format parsing is conservative;
existing shim identity heuristics remain. The pre-existing general snapshot
decode path remains outside the new attribution-filtered runtime lookup fix.
Finite passing authorization repetitions do not prove absence of intermittent
failures. Shared policy/authorization gates and original resident assertions are
unchanged. Chief of Staff review and owner acceptance remain pending;03B-04A and
later stay gated. Private remote synchronization remains outstanding; no push or
publication performed. All prior production, provenance and later-assignment
limitations remain in force.

## Assignment 03B-03-C1 — focused CS01 correction

Owner explicitly authorized local corrective implementation and qualification
against protected commit `2e5591d8ec7cb9876aea86213b5c54d648d16bd5`, tree
`925cb62b889729ba2d55f985ec5865536fdc0efd`. The Chief of Staff accepts the other
reviewed 03B-03 corrective areas within their documented limitations. The supplied
independent disposition verified466 package checksums,56 available source
identities,395 screened log hashes,90 named results,40 authorization logs/hashes,
556 primary Rust executions and14 reconstructed baseline source matches. This
entry appends that disposition without changing the historical review record.

High finding F-03B03-CS01: a UTF-8 BOM hid a prohibited first Git configuration
section from the local static preflight. Before the production edit, actual Rust
collector regressions executed harmless helpers in16 filter and8 include cases,
with pinned-directory positive controls. Both config and config.worktree were
covered. The four native regression functions then passed with zero actual
collector helper executions after removing one leading BOM from the same
validated captured text. Existing65536-byte capture and section predicates remain
unchanged. Ordinary BOM/comment-prefixed configuration remains usable; invalid
UTF-8 encodings and oversized captures return controlled unavailable evidence.
Focused project compatibility15 and source-capture containment3 passed with
original assertions, including linked-worktree and dirty-submodule behavior.

The only functional correction is leading-BOM normalization. No parser, sandbox,
inventory, schema, dependency, authorization policy or licensing change. Remaining
Git configuration/object/submodule indirection and post-preflight mutation limits
are not a complete filesystem sandbox; escaped descendants are not completely
contained. Existing17 historical synthetic-home source heuristic findings remain
disclosed; no extra sanitization or allowlist expansion. Complete final-source
qualification and exact candidate identities belong to the separate corrective
qualification record. Chief of Staff corrective review and owner acceptance remain
pending;03B-04A and later remain gated. No production access, deployment, remote
publication or main merge is authorized or performed.

C1 pre-freeze verifier `20261203T025206Z`:63 PASS/0 FAIL/0 SKIP,
560 primary Rust executions, frozen Python156 plus5 subtests. Formatting,
locked check/build and strict all-target Clippy passed. The full native suite
includes all6 descriptor tests (the narrow descriptor filter selected2; the other
4 containment regressions are in a separate module). Focused independent worker
review SPEC/CODEQUALITY PASS, no Critical/Important; Chief/owner acceptance
remains separate. Exact post-commit qualification is recorded externally against
the frozen corrective commit/tree; this checkpoint does not claim future results.


## Assignment 03B-04A — Git collection correctness candidate

Owner and Chief of Staff accepted03B-03 and03B-03-C1 at
`a5ef11a858f487eeb93a42fdd022c5f3af503b1e`, tree
`75f5cf4ec8307d8add90b524ea667c9e936ad728`, with documented limitations.
Accepted historical qualification:63 gates,560 primary Rust executions,
156 Python tests plus5 subtests,24 blocked configuration execution cases and
24 positive controls; focused review accepted;160 package checksums and143
screened evidence hashes independently verified. This append records that
acceptance without rewriting the earlier pending-review records.

Owner authorized03B-04A only. F05 corrective source now attributes existing Git
subprobes individually; only verified detection, branch/detached, HEAD/date or
explicit unborn, origin URL or explicit missing key, and status constitute healthy
collection. Incomplete directory discovery or Git observations degrade coverage
and cannot authorize removals. Failed fields retain prior authorized evidence;
independent successful changes still create real events. Project reconciliation
and removals use existing transactions and filter predecessor attribution before
JSON decoding. No schema, protocol version, identity or provenance change.

Existing whole-row verification time remains conservatively stale during partial
Git failure; no per-field freshness is claimed. Diagnostic-only failure/recovery
transitions do not create project-change events. Nullable Git uncertainty is
preserved in native snapshot/live output; Markdown labels unknown/unverified
observations. Healthy wire retains the original six fields. Existing Rust
validators support nullable booleans and probe_status on degraded output; frozen
Python rejects that corrected degraded shape. This is an explicit native
correctness difference, not a claim of degraded interoperability with frozen V1.
Frozen Python and the original controlled parity equality assertions are unchanged.

RED evidence includes5 collector failures,3 persistence failures,3 projection
failures, incomplete-discovery failure, an intermediate removal-lock failure and
independently reproduced negative-evidence failure/recovery events. Intermediate
verifier20261203T160127Z returned55 PASS/8 FAIL due the extra healthy wire field;
that source was superseded. A projection harness function-name compilation error
is retained separately from genuine RED assertion evidence. Independent scoped
review found no Critical and2 Important findings (negative predecessor retention;
healthy wire compatibility). Both received narrow corrections with RED-to-GREEN
checks; Chief review of the corrected candidate remains pending. No independent
passing disposition for unreviewed final corrections is claimed.

Changed-source scanning includes6 pre-existing synthetic-home heuristic lines:
3 in snapshot and3 in newly scoped project_views. Cumulative scope includes the
17 carried-forward findings plus those3 newly scoped pre-existing lines,20 total.
All20 match accepted-baseline lines;0 newly introduced,0 exact findings,
0 allowlisting and0 unscanned artifacts. No further sanitization or allowlist
expansion. Source exclusions and exact identities accompany screened review
artifacts. A clean package does not establish public-distribution readiness.

Exact final commit/tree, full pre/postcommit verifier logs and individual test
counts,40 original-assertion authorization repetitions, source hashes, focused
review/corrective dispositions, scans, archive manifest and separate final
validation receipt are bound externally after freeze; no future result is claimed
here. Shared authorization source remains unchanged, so120-run escalation is not
triggered. A finite passing streak cannot exclude intermittent authorization faults.

All accepted bounded-process/config/descriptor/privacy/chronology protections
remain. Static preflight and bounded execution are not a complete filesystem
sandbox or complete containment of escaped descendants. Long history06, backup04,
external BEAR, DP17 visual qualification, public sanitization and unauthenticated
historical provenance limitations remain. No upstream/identity/inventory feature,
production access, network Git operation, deployment, remote publication, main
merge, licensing or dependency change. Remote synchronization is reported from
cached/previously observed refs only.03B-04B remains gated pending Chief review
and owner acceptance.

## Assignment 03B-04A-C1 corrective qualification

- Owner-forwarded C1 authorizes only the narrow Git evidence applicability correction and local qualification. Protected parent `f417f118f8efec98abfeb16e791e9aef9bf583a4`, tree `d248d528066c8faf73562f7acc9fd5efe2912f53`; branch `develop/developer-preview`.
- A verified negative predecessor remains available during failed repository detection. Newly positive repository detection now excludes the negative predecessor's repository-specific placeholders and metadata. Failed subprobes remain unknown; successful observations and genuine creation events survive. Preservation reporting requires non-null retained evidence.
- Native persistence RED: three expected assertion failures (negative dirty/detached inheritance and inaccurate preservation marker). GREEN: 8 persistence tests, including six failed-subprobe cases, 10 collector tests, and 9 F05 reconciliation/projection tests. Original assertions preserved. Auxiliary independent corrective source review: no actionable severity findings; not Chief or owner acceptance.
- Pre-freeze full verifier `v2/verification/20261203T162213Z`: `PASS=63 FAIL=0 SKIP=0`; 581 primary Rust executions, 156 Python tests plus 5 subtests; strict Clippy and formatting passed. Exact frozen corrective commit/tree and repeated full verification are bound in the separate C1 review package and validation receipt to avoid a self-referential commit identity.
- Changed-source privacy preliminary scan: zero findings; cumulative scan: exactly 20 historical heuristics, zero exact private-value findings, zero allowlist use, zero unscanned artifacts. Repeat scans and original 20 disclosures are required in the final package. No allowlist expansion.
- No shared authorization, identities, schemas, protocol versions, dependencies, production resources, demo vault, remote push, main merge, deployment, publication, license selection or 03B-04B changes. Sandbox user-systemd bus was unavailable: service status is unverified; production binary baseline is unchanged. All prior limitations and DP-01 through DP-17 dispositions remain as recorded above.
- Local corrective qualification is separate from Chief of Staff review and final owner acceptance, which remain pending.

## Accepted 03B-04A / C1 baseline and authorized 03B-04B

- Owner-forwarded Assignment 03B-04B records Chief/owner acceptance of 03B-04A and C1 within their documented limitations. Accepted commit `3579791bad2a018ccecb4199cbda1b441df5ba8d`, tree `770a3892b9046429cd114069b701f52e33ec7678`; accepted63 gates/581 primary Rust/156 Python+5subtests. Historical qualification entries above are retained unchanged.
- 03B-04B implements optional repository/worktree incarnation references and local upstream comparisons, within the existing one-level explicitly configured projects root. Identity/upstream semantics and limitations: [relationship contract](v2/REPOSITORY_RELATIONSHIPS_04B.md). Existing project/checkpoint/event identities and stored history are not rewritten.
- Optional collection requires `provenance.repository_relationships=true` and existing Developer consent/root admission. Missing/false preserves exact legacy Python/Rust presentation and six-field Git parity. Invalid option values fail closed. Counts concern local references only; failed/missing/shallow comparisons never become zero. Available current evidence and marked applicable retention remain distinct under the conservative whole-row clock.
- Auxiliary independent review identified and verified corrections for recovery events, independent shallow probes, directory-form common metadata, authoritative absence and relative-root alias compatibility. No remaining actionable source finding is reported; Chief review and owner acceptance of this new candidate remain pending.
- Complete native run `v2/verification/20261203T183418Z` passed601 primary Rust tests and156 Python+5subtests, but its full gate was62PASS/1FAIL (strict Clippy on a test-only clone). That clone was replaced with a borrowed slice; this failed run is preserved. The earlier53PASS/10FAIL compatibility iteration and interrupted incomplete run are also preserved. Final precommit and exact-commit qualification identities/counts are bound by the separate03B-04B review archive and validation receipt.
- The optional collection choice participates in policy revision. The original resident authorization assertions remain unchanged; the escalated120-run campaign (100resident/10disabled/10malformed) is required for this candidate and its receipts will be included in the final package.
- Changed/cumulative source scans preserve six/twenty historical heuristics respectively, with zero new/exact/allowlisted/unscanned findings. Full historical fixture-bearing snapshot/project-view sources remain identity-only in the narrow review package; exact additive/corrective diffs are included. No allowlist expansion or public-distribution readiness claim.
- No production access, including read-only inspections; no network Git, observed-repository mutation outside disposable synthetic fixture setup, push, merge, deployment, publication, license/dependency/schema/protocol changes, additional roots, recursion or03B-05. Cached tracking refs only. Existing DP-01 through DP-17 dispositions and accepted limitations remain intact.

- Final complete precommit verifier after the Clippy correction: `v2/verification/20261203T183638Z`, `PASS=63 FAIL=0 SKIP=0`;601 primary Rust executions and156 Python+5subtests. Full exact-commit verification,120-run receipts and candidate identity are bound in the final review package.

## Assignment 03B-04B-C1 — local qualification, independent acceptance pending

Owner-forwarded correction F-03B04B-CS01 starts from protected candidate
`a26f4df4589fb9edbb196793d6bc36e37595c911`, tree
`d3da7d48225d4d29c71c9a56fddaf7aee917eab1`. Previously reviewed 04B functionality
remains satisfactory subject to this correction and its documented limits.

Actual Rust collector RED reproduced synthetic promisor helper invocation for
an unavailable tracking commit object. Positive control executed the harmless
local marker helper. GREEN collector and transport-only controls leave the
marker absent and repository bytes unchanged. Missing-object counts stay null;
compatible prior comparison counts remain explicitly retained with current
failed/unavailable status. Local present objects and shallow behavior pass.

Shared bounded Git dispatch now sets --no-lazy-fetch, GIT_NO_LAZY_FETCH=1,
protocol.allow=never, empty GIT_ALLOW_PROTOCOL and GIT_PROTOCOL_FROM_USER=0.
Unsupported global option fails before collector command execution. Installed
Git 2.53.0 is locally qualified; other real builds require qualification.
Descriptor pinning, config/BOM/filter/include preflight and bounded subprocess
execution are unchanged. No complete subprocess/filesystem sandbox is claimed.
Existing concurrent metadata/config/ref limitations remain.

Collection option documentation distinguishes disabled collection, retained
relationship evidence and ordinary visibility, and existing Developer-profile
revocation. No shared policy/authorization or historical-retention behavior
changed; the assignment therefore does not require another120-run campaign.
Prior120 receipts remain prior04B evidence and are not rebound to this candidate.

Focused native collector tests: five corrective tests PASS; shared collector
unit controls15PASS; existing BOM/filter/include4PASS, bounded-process18PASS,
Git reliability10PASS, relationship14PASS in focused execution. One initial
test compile error and one invalid unsupported-Git metadata-identity expectation
were corrected and preserved as superseded development evidence. Filesystem
identity observation remains independent of unavailable Git execution.

Fresh read-only corrective source review identified the same unsupported-test
expectation issue; final reviewed source has no remaining actionable findings.
This auxiliary source review did not independently execute tests or establish
Chief/owner acceptance. Reviewed implementation/test hashes are packaged.

Prefreeze full native verifier `v2/verification/20261204T004303Z`:
63PASS/0FAIL/0SKIP,606primary Rust executions,156Python tests+5subtests.
Raw Rust result-line sum614 excludes8nested receipts already counted in parent
suites. All existing20named04B regressions pass. Strict Clippy, frozen Python
parity, BOM/filter/include, containment and dirty-submodule controls pass.
Only this checkpoint documentation was appended after that prefreeze run;
complete exact-commit qualification and candidate identities travel in the
separate final validation receipt and focused corrective review archive.

No production access, real network operation, push, merge, deployment,
publication, dependency/schema/license change or03B-05 work. No finding or
DP-01..DP-17 disposition is independently closed here. Chief review and final
owner acceptance remain separate gates;03B-05 remains gated.

## 03B-04B/C1 accepted disposition; 03B-05 owner authorization

The forwarded owner/Chief assignment accepts03B-04B and03B-04B-C1 with documented
limitations at88c5599cb54e722be649ac62714de9c534e32806,
treeb4941d74d150369b1d7f1de116ca650668410f80. Supplied acceptance confirms
63verifier gates,606primary Rust executions,156Python tests+5subtests,
157corrective package checksums,136screened evidence hashes and25new/carried
named regressions. Strictly local Git correction and independent corrective
source review are accepted. This append-only record preserves all historical
qualification records and limitations.03B-05 hardware intelligence and F07
correction only are authorized;03B-06 and later remain gated. No production
access or live owner hardware inspection is authorized.

## 03B-05 hardware intelligence candidate — local synthetic qualification

F07 reproduced with synthetic sources: readable empty CPU/DMI falsely passed
completeness; failed memory observation dropped known capacity. Narrow hardware
extensions preserve the original three Core collector IDs and historical
subjects, existing schema/protocol, frozen Python and policy architecture.
Bounded fixed proc/sys metadata now supplies explicit source/absence/error
states, CPU topology/capability facts, OS-visible memory, non-unique platform
fields, graphics/driver/conditional dedicated VRAM and storage/partition roles.
Conservative opaque location/namespace references do not claim physical identity.
Applicable last-good fields and whole-row verification clocks survive failures;
independent confirmed changes remain detectable. Scoped existing interfaces and
manifest-owned Hardware Markdown/JSON views expose status and retained evidence.
See docs/v2/HARDWARE_05_CONTRACT.md for source limits and unsupported capabilities.

Independent scoped source review found and resolved enumeration replacement,
shared-anchor references, retained-field coverage, unresolved render mapping,
namespace loss and device-anchor loss/partition relationship defects. Final
source-only review has no remaining actionable findings; it did not run tests
or establish Chief/owner acceptance. Native anchor RED reproduced two false
change events; GREEN failure and recovery produce none. All32hardware integration
and2bounded-inventory unit regressions pass. All30required scenario groups map
to named tests or an explicit unsupported capability; integrated/discrete GPU
classification is unsupported and is never inferred.

Prefreeze full verifier v2/verification/20261204T031555Z:
63PASS/0FAIL/0SKIP,640primary Rust executions,156Python tests+5subtests.
Raw result-line sum648 includes8nested child receipts already counted in parent
suites. All25prior04B/C1 named regressions pass. Original resident30+disabled5+
malformed5 isolated authorization repetitions:40PASS/0FAIL. Shared authorization,
consent/profile source and original assertions remain unchanged. No120escalation
required. Final source hashes bind repetitions to the frozen candidate.

Two failed full verifiers are retained:030133Z(60PASS/3FAIL) and030550Z(62PASS/
1FAIL), corrected through separate hardware projection metrics/empty rendering,
formatting and read-only legacy metadata-before-decode compatibility. Original
assertions were preserved. Earlier focused compile/sandbox failures, a protected
default CLI refusal before collection, RED/GREEN and superseded40run evidence
remain audit evidence. The verifier now directs all default Core collection to
disposable synthetic sources under both original isolation guards; no live owner
hardware is used for qualification.

Privacy disposition:20previously disclosed historical heuristics plus3newly
scoped pre-existing fixture lines in generated_cleanup.rs;0newly introduced,
0exact,0unscanned. No sanitization or allowlist expansion. Changed-source FAIL3
and cumulative FAIL23 are distinct from screened review-package readiness.
Historical full checkpoint/generated_cleanup copies are excluded with exact
Git identities and narrow diff. Public distribution remains unauthorized.

This is local synthetic qualification only. Final exact-commit qualification,
commit/tree identities, source review hashes, package manifest and separate
archive validation receipt accompany StateMemory-03B-05-review.zip. No production
access, live hardware inventory, device actions, privileges, Git network, push,
merge, installation, publication, licensing, dependency/schema/protocol changes
or03B-06 work. Chief review and owner acceptance remain pending;03B-06 gated.


## 03B-05 owner acceptance with limitations and 03B-06 authority

Assignment03B-06 accepts03B-05 with its stated limitations at
40819cb4debc5ddb8bfb687ff3ef1b3222dbf6de, tree
a8c4918b362b4d33a58ab34b3a2091326ebb36cb. The accepted local evidence is
63gates,640primary Rust executions,156Python tests+5subtests,40authorization
repetitions,396manifest checksums,364screened hashes,14included source identities
and59prior named regressions. This append preserves historical pending labels;
it records supplied acceptance rather than rewriting the earlier evidence.
Only03B-06 runtime/development relationships are newly authorized.

## 03B-06 runtime relationships candidate — local synthetic qualification

Existing V1 runtime identities and six V2 toolchain types are retained. Bounded
existing manager/PATH inventory feeds conservative runtime/project relationships,
opaque references, scoped exact-release comparisons and manifest-owned Markdown/
JSON views. Unknown/ranged/partial selectors remain unsupported; observed process
PATH is not project activation or causation. Production project environments use
bounded metadata and previously admitted base facts without executing project
interpreters. Only environment aliases contained in approved project roots are
admitted. Last-good values and whole-row verification clocks survive failed
observations without synthetic change events. Existing checkpoint source,
identity/provenance hashes, frozen Python, schema/protocol and dependencies are
unchanged. See docs/v2/RUNTIME_06_CONTRACT.md for supported boundaries.

Independent scoped source review resolved coverage/missing-state handling, raw
entry bounds, targeted script execution, cargo target escape, environment bin
escape and exact-reference sibling continuity. Final source-only review reports
no remaining actionable findings. All35new integration regressions and1targeted
unit regression pass; all28required scenario groups map to passing tests or
explicit supported boundaries. Two legacy fixture tests preserve all11original
assertions using cfg(test)-only scoped transport absent from production. Those
qualify legacy persistence, separately from production no-execution tests.

Prefreeze verifier v2/verification/20261204T172921Z:63PASS/0FAIL/0SKIP,
676primary Rust executions,156Python tests+5subtests. Raw Rust result-line sum684
includes8nested receipts already counted by parent suites. All59prior hardware/
04B/C1 named regressions pass. Original resident30+disabled5+malformed5 isolated
authorization repetitions:40PASS/0FAIL, source-bound to this candidate. Shared
authorization behavior and original authorization assertions are unchanged;
120escalation is not required. Earlier failed setup verifiers172353Z and172616Z,
interrupted shared-target authorization campaign and focused RED/GREEN evidence
are retained and excluded from final counts. Final qualification uses consistent
build backends, separate targets and disposable HOME/manager roots.

One setup scope incident is disclosed: current PATH was printed in a tool result,
exposing owner local paths. Raw PATH was not persisted into source/evidence/archive
or used as a fixture. No private environment directory inventory was read. Narrow
required build-tool lookup/cache access was build setup, not runtime inventory.
No zero-policy-incident claim; Chief/owner assessment remains separate.

Changed-source privacy FAIL17previously disclosed heuristics; cumulative FAIL23
previously disclosed,0new/newly scoped,0exact,0unscanned. No sanitization or
allowlist expansion. Full historical checkpoint/generated_cleanup/runtime_identity
copies are excluded from the screened review archive; exact Git identities and
narrow diff remain. Archive readiness is distinct from public distribution.

Final exact-commit qualification, commit/tree, source-review hashes, archive
manifest and separate validation receipt accompany StateMemory-03B-06-review.zip.
This remains local synthetic evidence. No production access, live owner hardware
or private environment inventory, privileged/device actions, network/install,
push/merge/deploy/publication/license or03B-07 work. Chief review and final owner
acceptance of03B-06 remain pending;03B-07 stays gated.


## 03B-06-C1 CS01 corrective candidate — local synthetic qualification

Forwarded03B-06-C1 protects afd47539772659510968092dac52c3044af273d3,
tree d39c5d97c4054cc75c50ac505fe31abdfdf4ae05. Chief independently verified
387checksums,355screened evidence hashes,13included source identities,95named
regressions,40authorization receipts and both63PASSverifiers/676primaryRust/
156Python+5subtests. Previously reviewed06functionality is satisfactory within
its limitations except F-03B06-CS01. This records that supplied disposition
without rewriting earlier qualification or claiming final06acceptance.

CS01 native RED through actual rooted collector reproduced false healthy coverage
for malformed text with matching base and unsupported missing-runtime evidence
without an alias. A small bounded flat-record recognizer now requires one nonempty
home assignment, leaving CPython/uv optional fields optional. Empty, malformed,
unsupported and unavailable captures have fixed reasons and produce incomplete
observations, no new association/missing authority. Existing scoped retention
preserves prior values and old clocks; valid recovery creates no false event.
Metadata values are not published, followed or treated as version authority.
See docs/v2/RUNTIME_06_CONTRACT.md for exact grammar/limits and upstream references.

Focused qualification:9new rooted controls plus35existing runtime integration
regressions PASS;11targeted tests PASS, including new actual persistence/clock/
recovery control. All70original assertions across18targeted tests are unchanged.
One existing fixture lacked pyvenv.cfg and now supplies valid synthetic metadata;
its four assertions are unchanged. No new fixture execution override. Original
legacy test-only transport and its11assertions remain preserved and separately
qualified from production no-execution tests. Failed/superseded RED/GREEN/helper
attempts remain in the focused package; none inflate final counts.

Independent focused corrective source review has no actionable findings; tests/
builds were NOT_RUN by reviewer. Prefreeze verifier20261204T174952Z:
63PASS/0FAIL/0SKIP;686primary Rust executions,694raw with8nested receipts excluded;
156Python tests+5subtests. All10corrective and95carried named tests pass;13required
controls mapped. Shared authorization behavior and assertions unchanged; additional
repetition campaign explicitly not required by03B-06-C1 and not counted.

Changed-source privacy PASS0; cumulative FAIL23previously disclosed historical
heuristics,0new/newlyscoped,0exact,0unscanned. No sanitization/allowlist expansion.
Prior PATH exposure remains an engineering-process scope incident; raw value never
reproduced or included in artifacts. No zero-incident/exposure claim. Required
build locations/cache used only for isolated offline qualification. Upstream public
metadata documentation consulted read-only; no dependency or Git network resolution.

Separate corrective commit, exact-commit verifier, source identities/review hashes,
focused manifest and final archive receipt accompany StateMemory-03B-06-C1-review.zip.
No production access, live owner environment inventory, raw environment dump,
project script execution, sudo/device action, schema/protocol/dependency changes,
push/merge/deploy/publication/license or03B-07 work. Chief review and final owner
acceptance remain separate;03B-07 gated.

## 03B-07 Developer Promise Integration & Final Qualification

Delegated Chief of Staff acceptance of 03B-06 and 03B-06-C1 protects commit
`931da4c0ed673c8e17826c07b166907235884f32`, tree `99b117d56b6f60ce133a430485f35d911ae96932`
(F-03B06-CS01 closed). Engineering ownership of 03B-07 transferred from Codex
(which reached its usage allocation after establishing `v2/tests/developer_promise_07.rs`,
reproducing the hidden malformed V1 row defect, and initiating scoped reader filtering
in `storage.rs`, `computer_map.rs`, and `snapshot.rs`) to Antigravity.

Antigravity preserved all Codex changes and investigation evidence, reproduced and
resolved additional in-scope defects (`classify_v1_*` mismatch filtering and
attribution-checked `get_collector_coverage` in `storage.rs`, `snapshot.rs`,
`collectors/developer.rs`; `list_developer_observed_states` scoping in
`collectors/developer.rs`; `v2_storage.rs::scoped_v2_coverage` counts in
`doctor.rs::get_status`; scoped V2 projection reads in `obsidian_semantics.rs`;
pre-`LIMIT` multi-project separation in `correlation.rs`), and expanded
`v2/tests/developer_promise_07.rs` to 13 offline seccomp-isolated (`deny_network()`)
acceptance tests covering the full Stage A–E journey, genuine `pyvenv.cfg` descriptor
changes, exact chronology/boundaries, privacy/revocation/historical matrix, hidden
malformed/misattributed row noninterference, generated-view reconstruction/preservation,
and standalone CLI operation.

Integrated contract, complete 03B capability traceability matrix, and 03B closure report
are recorded in `docs/v2/DEVELOPER_EDITION_07_CONTRACT.md`. Prior 03B-06 raw PATH
tool-result exposure remains disclosed without reproducing raw values. Changed-source
privacy scan retains 3 previously disclosed historical heuristic findings in
`v2/src/snapshot.rs` (lines 555, 560, 561 (previously 558, 563, 564)); cumulative scan retains 23 previously
disclosed historical heuristics, 0 newly scoped, 0 newly introduced, 0 exact, 0 unscanned.
Full precommit/exact-commit 63-gate verifiers, 40-run isolated authorization campaign,
independent scoped source review, and `StateMemory-03B-07-review.zip` validation
receipt bind the frozen candidate commit. Chief review, owner acceptance, DP-17 visual
Obsidian acceptance, external BEAR qualification, public distribution, remote push,
production deployment, and 03C remain gated.


## 03B-SYNC Final 03B Owner Acceptance & Private Synchronization

Owner forwarding of Assignment `03B-SYNC` records final owner acceptance and Chief of
Staff (`GPT-6.2`) `ACCEPT_WITH_DOCUMENTED_LIMITATIONS` disposition for `03B-07` and closes
the `03B` engineering track on accepted candidate commit
`e5bebc569a45dc7fcba1fe47977e9467df226532`, tree `76094b8a86d8c37476c4f66bda824c2ed283519a`
(child of `931da4c0ed673c8e17826c07b166907235884f32`). Both full 63-gate native verifiers
passed (`63 PASS / 0 FAIL / 0 SKIP`, `699` primary Rust tests / `707` raw with `8` nested
receipts excluded, `156` Python tests + `5` subtests, `118` named regressions), the isolated
authorization campaign passed `40/40`, Round 2 independent scoped source review reported
`No actionable findings`, and `StateMemory-03B-07-review.zip` plus its validation receipt
passed archive integrity and `0`-finding privacy scans.

Before private synchronization to `KurtusCobain/logiclab-statememory` (`PRIVATE`, branch
`develop/developer-preview`), all 15 unpublished commits ahead of remote `572b5fb75a666456df32094476fbe97d557484aa`
were audited: `0` commit-message or added-line privacy findings, `0` unintended binary/build
artifacts, and only the `23` previously disclosed historical heuristic findings retained without
reproduction or weakening. `DP-17` visual Obsidian acceptance, external BEAR qualification,
public distribution, `main` merge, production deployment, and `03C` remain gated.

## 03C-02A consent and evidence-access corrective candidate

Owner forwarding authorizes only Assignment 03C-02A from protected synchronized
commit `e9f4c265a530974421eb219490c88ccbc2300f6b`, tree
`df0f3f467f11ab43ce33e83342abfff9b2499d68`. Complete 03C-01 discovery archive
identity and its 32 manifest checksums were verified before implementation.
The command-by-command disposition and corrective plan are recorded in
`docs/v2/CONSENT_03C02A_ACCESS_MATRIX.md`.

Native baseline RED confirms F-03C-05 on Computer Map and Inventory retained
branch content, History/V2 History retained counts, Status coverage counts,
ignored narrower historical profile options and intervening-policy publication.
Regenerated persistent baseline receipts show 1 PASS / 9 FAIL. A separate native
RED confirms invalid-profile config values echoed in denial messages. These
receipts supersede lost volatile logs after an environment restart; the original
interrupted verifier `v2/verification/20261204T230620Z` remains preserved and is
not counted as successful qualification.

The correction reuses CollectionAuthorizer and scoped readers for ordinary reads,
requires existing ordinary policy, and revalidates source bytes before return.
Status preserves administrative metadata and explicitly withholds unauthorized
coverage as null counts with an access status. Historical access retains its
separate policy/defaults and explicit intent; contradictory all-history/profile
options are rejected. Reviewed config denials and ordinary read failures use fixed
messages. No schema, protocol, frozen Python, collector, renderer or generated-file
ownership change is introduced. Historical data remains retained.

Twelve new actual-executable regressions pass in controlled synthetic fixtures.
An independent scoped worker source review found the invalid-profile denial issue;
its follow-up reports no residual actionable findings after correction. Reviewer
runtime checks are NOT_RUN; source review is not Chief or owner acceptance.

Full precommit/exact-commit qualification, native-count reconciliation, all 118
carried regression results, 120 authorization receipts, changed/cumulative privacy
scans, exact candidate/tree and archive validation belong to the separate
`StateMemory-03C-02A-review.zip` and validation receipt. Their final disposition is
reported there, not inferred from focused GREEN. No push, main merge, production
access, deployment, public distribution or 03C-02B is authorized. Existing
historical privacy disclosures and legacy schemas 1–3 limitations remain retained.

The first complete verifier attempt `v2/verification/20261204T234120Z` reports
62 PASS / 1 FAIL / 0 SKIP: the old V1-only V2 History unit fixture supplied `{}`
and thus lacked ordinary consent. It now supplies explicit synthetic Core consent;
the existing total-zero assertion is preserved and an explicit no-V2-table
assertion strengthens its original schema nonmutation purpose. The failed receipt
is retained; later full qualification must establish the final result.

## 03C-02B Owner Acceptance (Baseline for 03C-03)

- **Accepted commit:** `2754c924cfb96418a631729554bb97b65cef4304`
- **Accepted tree:** `c08b7c02700428f877d03172cb5784feeacb3199`
- **Disposition:** Accepted with documented limitations (authorization via owner forwarding of Assignment `03C-03`; 63 PASS, 0 FAIL, 0 SKIP across both full verifiers, 731 primary Rust executions, 156 Python tests + 5 subtests, 150 named regressions, 40 authorization repetitions, 353 archive checksums, 331 packaged evidence hashes verified; historical qualification records remain unmodified).

## 03C-03 — Human-Readable Standalone CLI and Bounded Evidence Queries

Implemented and natively verified the authorized 03C-03 standalone developer-usability scope:

- Added opt-in `--format json|text` across `project-diagnose`, `project-incidents`, `doctor`, `status`, `computer-map`, `inventory`, `project-checkpoint`, `history`, and `v2-history`, preserving existing default JSON outputs unchanged and rendering text strictly after admission and TOCTOU policy revalidation (`CommandOutput::rendered_text` + `v2/src/cli_format.rs`).
- Added terminal-safe escaping (`sanitize_terminal_text`) across C0/DEL/C1, bidi overrides/isolates, and Unicode line/paragraph separators without mutating SQLite rows or JSON payloads, alongside non-causal (`causation: not-inferred`) diagnostic framing and `Suggested Next Inspections`.
- Implemented bounded ordinary timelines (`history --events` / `v2-history --events`, `v2/src/timeline.rs`) with `--since`, `--until`, `--limit` (`1..=200`, default `50`), exact `--project` scoping before `LIMIT`, optional `--include-global-context`, `sm_time` DESC + `id DESC` ordering, pre-decode schema-4 attribution filtering, allowlisted projections, `512 KiB` response cap, conflict rejection, and read-only missing-table safety.
- Implemented `--domain` (pre-decode domain & profile exclusion) and `--limit` (`1..=500`, project-scoped collection alignment, `64`-entry nested ref cap with `relationships_truncated`, `ai.toolchain-summary` `partial: true`, `bounds` metadata when bounded, `8 MiB` serialized cap) for `computer-map` and `inventory`.
- Contract documented in `docs/v2/CLI_PRESENTATION_AND_QUERIES_03C03_CONTRACT.md`; accepted via 30-control native acceptance test suite (`v2/tests/cli_presentation_and_queries_03c03.rs`).

## 03C-06-C1 Owner Acceptance (Baseline for Assignment 04)

- **Accepted commit:** `3720b164f8942baeffa480b54f66f791a3c886ef`
- **Accepted tree:** `c20b7a88abfc9f16ed65baf7329a8058fa7e07c1`
- **Parent commit:** `59a28ac7e22b76249b62ea69a2834bee04ed4924`
- **Disposition:** Accepted baseline for Assignment 04 (`SM04-ANTIGRAVITY-01`); historical qualification records remain unmodified.

## Assignment 04 — Database Lifecycle, Integrity, Backup and Recovery

Completed Assignment 04 (`SM04-ANTIGRAVITY-01`) implementation and native 30-control verification (`04-01` through `04-29` in `v2/tests/database_lifecycle_04.rs`, plus `04-30` full verifier and authorization qualification):

- Hardened V1/V2 initialization and open gates (`v2/src/storage.rs`, `v2/src/v2_storage.rs`): non-symlink ancestor/leaf and regular-file/ownership checks, `"SQLite format 3\0"` header verification via `O_NOFOLLOW`, `TransactionBehavior::Immediate` schema admission with duplicate/partial/non-positive/future marker rejection, and `open_database_vacuum_source` for read-only `VACUUM INTO`.
- Enforced single-transaction atomicity (`TransactionBehavior::Immediate`) in `v2/src/checkpoints.rs::record_project_checkpoint` and `v2/src/lifecycle.rs::record_removal`, and routed `v2/src/observation.rs::record_observation` through `open_database_read_write`.
- Enforced pre-decode attribution/collector filtering across legacy V2 schemas `1..=3` in `v2/src/v2_storage.rs` (`list_ordinary_v2_coverage_with_profiles`, `list_all_v2_states_projection`) and `v2/src/correlation.rs::coverage_projection`.
- Hardened `v2/src/doctor.rs` and `v2/src/cli.rs`: bounded interruptible `PRAGMA integrity_check(1)` (`DoctorOptions` / `"incomplete"` outcome), redacted SQLite diagnostics and CLI error messages, strict V1/V2 schema admission errors (`"failing"`), lifecycle path/alias/sidecar validation, `BackupFaultHooks` staging/parity/fsync/publish controls with atomic `hard_link` under `!allow_replace` and `"published_durability_unconfirmed"` on post-publish directory sync failure, and validated schema-preserving restore without unconditional V2 extension injection.
- Documented contract in `docs/v2/DATABASE_LIFECYCLE_04_CONTRACT.md`.

## Assignment 04 Corrective Closure (SM04-ANTIGRAVITY-02)

Closed findings `04-F01`, `04-F02`, `04-F03`, and active watchdog interruption coverage for `04-12` in `v2/src/doctor.rs` and `v2/tests/database_lifecycle_04.rs` atop candidate `37a0fb1cf1e453d29cf07e5efdd38228d3f3878d`:

- **`04-F01` Backup destination sidecar & orphan safety:** `backup_database_with_hooks` and `backup_database_internal_with_hooks` validate destination `-wal`/`-shm` sidecars up front and before publication, reject orphaned destination sidecars without unlinking them, reject destination sidecars under `!allow_replace`, and under `allow_replace` quiesce destination WAL before `fs::rename` and remove validated sidecars strictly after publication.
- **`04-F02` Symmetric source/target alias protection:** `paths_alias_or_sidecar` checks all 3×3 combinations of `[path, path-wal, path-shm]` between source and destination before lock acquisition, mkdir, or mutation, rejecting restores from backups named `{target}-wal`/`{target}-shm` and hard-link aliases.
- **`04-F03` Replacement restore failure safety:** Added `quiesce_target_wal` (`PRAGMA wal_checkpoint(TRUNCATE)` verifying `busy == 0`, `checkpointed == log`, and zero-byte `-wal` truncation), `RestoreFaultHooks` / `restore_database_with_hooks`, exclusive rollback creation (`ROLLBACK_SEQ` + `O_NOFOLLOW | O_CREAT | O_EXCL`), truthful `"rollback_kind"` (`"sqlite_consistent_snapshot"` vs `"raw_file_copy_unverified"`, failing closed on corrupt targets with uncheckpointable sidecars), post-rename sidecar cleanup, and mutation/post-publish rollback retention.
- **Control `04-12` bounded busy-loop & active interruption:** Bounded `PRAGMA integrity_check(1)` busy retries alongside the `conn.get_interrupt_handle()` watchdog and skipped subsequent schema queries when interrupted so active lock contention resolves as `"incomplete"` within deadline.

## Assignment 04 Final Publication Safety Closure (SM04-ANTIGRAVITY-03)

Closed finding `04-F04` (Destination identity continuity) atop candidate `3184b899f1e926aa1194d27dde2ff5dd04d3cf61` without altering Assignment `04-F01`–`04-F03` acceptance guarantees:

- **`04-F04` Identity continuity, no-clobber publication & cooperating destination exclusion (`v2/src/doctor.rs`, `v2/tests/database_lifecycle_04.rs`):** Added `FileIdentity` (`dev`, `ino`, `len`, `mtime`, `mtime_nsec`, `sha256` via `O_NOFOLLOW`) and `TargetIdentitySet` continuity verification across `backup_database_internal_with_hooks` and `restore_database_with_hooks`. Both operations capture initial source/destination/sidecar identities (and post-rollback identities in restore), re-verify path validity, `paths_alias_or_sidecar`, orphan rules, source continuity, and destination continuity immediately after `before_publish` hooks, clean up invalidated rollback/staging artifacts without mutating appearing/substituted/in-place-mutated files, and publish via atomic `fs::hard_link` whenever `!allow_replace` or the target/destination was initially absent. Replacement backups over existing destinations now acquire `acquire_maintenance_lock(destination_path, true)` to exclude cooperating resident observers and operation locks.
- **Documented replacement boundary (`docs/v2/DATABASE_LIFECYCLE_04_CONTRACT.md`):** Explicitly documented that cooperating locks exclude StateMemory processes while non-cooperating external SQLite clients must not remain attached during replacement; WAL checkpoint truncation does not alone establish exclusive filesystem access throughout publication.

## Assignment 05 — Installation and Provisioning (SM05-ANTIGRAVITY-01)

Implemented and natively verified non-root installation, configuration, service management, upgrade/rollback, and uninstall controls atop the Assignment 04 baseline (`c02e6348dea0db8b72350434801aa2f07f46dd57`):

- **Confirmed Defect Remediations (`05-D01`–`05-D03`):**
  - `05-D01` (`v2/src/systemd.rs`): Hardened `install_user_units` / `install_user_units_with_config` and added `remove_user_units` to enforce `assert_dev_isolation`, `..` traversal rejection, symlinked ancestor/directory/leaf rejection, ownership checks, optional `--config` quoting in unit `ExecStart`, and atomic `NamedTempFile` writes skipping identical rewrites.
  - `05-D02` (`v2/src/cli.rs`): Added `assert_dev_isolation` validation on `--vault` / `Generated` in `execute_vault_init`.
  - `05-D03` (`v2/src/cli.rs`): Added `validate_no_symlink_ancestors`, regular-file `symlink_metadata`, and current-user ownership checks across `database_path`, `-wal`, and `-shm` before `fs::remove_file` in `execute_purge`.
- **Lifecycle Engine, CLI, Formatters & Wrapper (`v2/src/install.rs`, `v2/src/lib.rs`, `v2/src/cli.rs`, `v2/src/cli_format.rs`, `v2/tools/install_statememory.sh`):** Added `preflight`, `privacy`, `install`, `setup`, `service <status|enable|disable|start|stop|restart>`, `rollback`, and `uninstall` subcommands with `--format json|text`, thin non-root offline bootstrap `v2/tools/install_statememory.sh`, Core-only default with explicit `--acknowledge-privacy` consent gating, atomic binary staging with `.rollback/` snapshots and automatic upgrade rollback (`InstallFaultHooks`), non-activating systemd unit generation (`enabled: false`, `started: false`), non-destructive default uninstall preserving history and config, and `--confirm-destructive uninstall-purge-statememory` gating with manifest-backed human note preservation.
- **Native Verification & Documentation (`v2/tests/installation_provisioning_05.rs`, `docs/v2/INSTALLATION_PROVISIONING_05_CONTRACT.md`):** Verified 19 native controls (`c05_01`–`c05_19`, including seccomp network-deny offline tests and synthetic `EnvironmentProbe` / mock-`systemctl` checks) and explicitly marked live host user-systemd activation, Obsidian GUI launch, and login-shell PATH checks `NOT_RUN` in isolated synthetic qualification.

## Assignment 05 Corrective Closure (SM05-ANTIGRAVITY-02)

Closed finding `05-F01` (Installation failure atomicity) and addressed all three minor review items atop candidate `25509903ed9266320957206985229c583751d4ef` within `v2/src/install.rs` without altering accepted database, configuration, or systemd architecture:

- **`05-F01` Transactional failure atomicity & rollback hardening (`v2/src/install.rs`, `v2/tests/installation_provisioning_05.rs`):**
  - Eliminated non-upgraded unit deletion so failed same-binary or fresh reinstalls never delete preexisting or foreign units, launchers, binaries, configuration, or database history.
  - Captured `pre_tx_units` and `prior_config_bytes` before mutations, deferred `save_private_config` until after binary publication, launcher creation, systemd unit writes, and post-install verification succeed, and replaced `cleanup_fresh_or_rollback` with `recover_failed_transaction` covering launcher, unit, post-install verification, post-config, DB, and vault errors with explicit error checking and truthful partial-install reporting when recovery cannot finish.
  - Hardened `write_rollback_snapshot` and `rollback_statememory_internal` with exclusive `NamedTempFile` staging, `O_NOFOLLOW` reads, symlink-safe `atomic_write_file` (`0o600` for `.rollback/units/`), `absent_units`/`units_tracked` tracking, and Phase 1 validation of the manifest, binary digest, every backed-up unit digest, and target unit safety prior to modifying any installed artifact, while preserving independent deliberate privacy revocations across manual rollback.
- **Minor review dispositions (`v2/src/install.rs`):** Reordered config persistence past post-install verification, switched `.rollback/` binary and unit snapshot writes to exclusive `NamedTempFile` staging (`0o600` on unit backups), and added `preview_safe_purge_generated_directory` so `uninstall --purge-data --dry-run` enumerates both managed files planned for removal and preserved human/unmanaged files under `generated_root`.
- **Native Verification (`c05_f01_01`–`c05_f01_06`):** Added six deterministic regressions covering same-binary reinstall failures, upgrade config/unit restoration, manual rollback preserving privacy revocation, Phase 1 validation & exclusive backup staging, post-publication fault & partial-install reporting, and destructive uninstall dry-run enumeration (25 native installation tests total). Real host `systemctl --user`, timer firing, login-shell PATH, and interactive Obsidian checks remain `NOT_RUN` (scheduled for Assignment 07).

## Assignment 06 — Performance, Resource Usage & Scalability (`SM06-ANTIGRAVITY-01`)

Completed Assignment 06 performance qualification, bottleneck remediation, and regression verification atop frozen Assignment 05-C2 baseline (`cda45ffdfbcab6b7be4b9e57900864c8ed34603f`) under strict offline isolated execution:

- **Reproducible Benchmark Suite (`v2/tools/benchmark_assignment_06.py`):** Measured real-Git scale progression (`N=10/100/300`) and stub envelope (`N=1,000`), cold vs. warm no-change vs. single-repo incremental reconciles, `10,105`-event long-history CLI queries + `backup`/`restore`, hanging (`4s` `killpg`) and noisy (`64 KiB` cap) degraded collectors, settled `5.0s` resident `statememoryd observe` idle telemetry (`core_only_default` and `developer_100_projects`), and `20` continuous concurrent commit/reconcile cycles with `SIGKILL` recovery and privacy revocation.
- **Confirmed Bottlenecks Fixed:**
  - `06-B01` (`v2/src/control_server.rs`, `v2/src/bear_ingest.rs`, `v2/src/live_server.rs`): Replaced `100–200 Hz` non-blocking socket `thread::sleep` loops with kernel `libc::poll(..., 100)` (`#[cfg(unix)]`, waking immediately on client connections while keeping `5 ms` active service only while live subscribers exist). Resident release idle `/proc/stat` CPU dropped from **`1.2%`** (`409 Hz` wakeups) to **`0.2%`** (`0.113%` `schedstat`) Core-only and **`0.0%`** (`0.121%` `schedstat`) Developer-100 at `8.6–11.4 MiB` RSS and `8` open FDs.
  - `06-B02` (`v2/src/project_views.rs`): Bounded `base_dashboard_markdown` (`total_projects > 30` -> `25` rows + `High Project Volume` callout linking `Projects.base`) and omitted per-detail hub breadcrumbs in `base_project_detail_markdown` for `> 30` projects while keeping `<= 30` byte-identical. Peak Obsidian graph hub degree at `N=1,000` dropped from **`1,013`** edges (`CLIFF BREACHED`) to **`64`** edges (`exceeds_graph_cliff_300: false`).
- **Contract, Native Suite & Deferred Scope (`docs/v2/PERFORMANCE_SCALABILITY_06_CONTRACT.md`, `v2/tests/performance_scalability_06.rs`):** Added 6 native regressions (`c06_01`–`c06_06`, verified RED `4 passed; 2 failed` against untouched `cda45ff` and GREEN `6 passed; 0 failed` post-fix), clearly separating approved thresholds from recommended Chief-review thresholds. Real host `systemctl --user`, login-shell `PATH`, interactive Obsidian (`DP-17`), and `A05-L01` remain `NOT_RUN` (deferred to Assignment 07).




## Assignment 07 — Real-Host Qualification (`SM07-OWNER-EXECUTION-01` / `SM07-CHIEF-REAL-HOST-RESULT-01`)

Completed real-host qualification atop frozen Assignment 06 (`aa55fecb6919462035f4527b0639d0b364efc21f`) in an isolated non-privileged qualification account (`UID 1001`, persistent `ext4`, zero contact with production resources):

- **Decision 01 (`A05-L01` Post-Publish Dir-Sync Recovery Closure — `PASS`):** Added `fail_post_publish_dir_sync` to `InstallFaultHooks` and hoisted `recover_failed_transaction` above binary publication + `sync_dir_nofollow` in `v2/src/install.rs`, with four deterministic native tests (`c05_l01_01`–`c05_l01_04`) in `v2/tests/installation_provisioning_05.rs` (`29 passed; 0 failed`, lib tests `424 passed; 0 failed`, strict Clippy/`fmt` clean, Independent Scoped Code Review `NO CRITICAL OR IMPORTANT FINDINGS`).
- **Decision 02 (Real User-Systemd, Login-Shell `PATH`, IPC & Timer Execution — `PASS`):** Confirmed `preflight=supported_linux_systemd`, binary SHA-256 match (`4dcfafb4f23bd15e03484d7b8f8393302483fda254bc67e59122c21a69ad5ec7`), login-shell `bash -lc` resolution of `$HOME/.local/bin/statememoryd`, live `control.sock` `pause`/`resume` against resident observer PID `1279712`, real timer execution (`logiclab-statememory-scan.service` `Result=success`, `ExecMainStatus=0`, `overall_status="healthy"`, `persisted=true`), `service restart` PID transition (`1279712 -> 1280268`), and clean `stopped_and_disabled` teardown.
- **Decision 04 (Persistent `ext4` Stability, Signal Interruptions & Recovery — `PASS`):** Measured `30.003s` idle telemetry (`/proc/stat` `0.133%`, `schedstat` `0.107%`, RSS `9,780 -> 9,780 KB`, FDs `8 -> 8`), `60`-cycle real-Git `ext4` soak (`reconcile` median `1,636.7 ms`, RSS `9,784 -> 9,784 KB`, growth `0 KB`, `0` leftover temps, DB `237,568 -> 409,600 B`), `SIGTERM` (`0`) & `SIGKILL` (`-9`) crash recovery, post-`SIGKILL` & post-restore `doctor` (`sqlite_integrity="ok"`, `PRAGMA integrity_check passed`, `0` errors; non-blocking `"degraded"` reconciled to optional `dependency_sqlite3` CLI warning plus three expected headless `observation_coverage` limitations), verified `backup` (`413,696 B`) & `restore --allow-replace` exact row parity (`events: 148 -> 148`, `v2_events: 69 -> 69`), `rollback` exact binary restoration, and non-destructive vs. `--purge-data` human-note-preserving `uninstall`.
- **Decision 03 (`DP-17` Synthetic Vaults — Native Obsidian `1.15.1` `PASS`, `SM07-F01`–`SM07-F04` Resolved):** Verified all 5 isolated synthetic vaults natively in Obsidian `1.15.1` (`core-developer` `4/4`, `high-volume-35-projects` `35/35` + graph, `Computer Map.canvas`, `StateMemory.base`, `Runtimes.base`, `core-only`, `ai-disabled`, `empty-collection`); closed `SM07-F01` (live UTC timestamp boundary vs. deterministic `--observed-at` `27/27` byte-identical + separated clean/negative-control receipts), `SM07-F02` (1-line `Projects.base` filter fix in `v2/src/vault_provision.rs`, RED `0/1` -> GREEN `5/5`, post-fix binary `02d4dd54...`), `SM07-F03` (writable owner inspection copies `0/0/0` privacy scan; historical `EACCES` reconciled as v1 read-only harness artifact), and `SM07-F04` (documented operational limitation: Obsidian `1.15.1` formatting-only `.canvas`/`.base` re-serialization triggers fail-closed `HumanModifiedGeneratedFile` preservation while privacy revocation cleanly deletes all sensitive project Markdown/exports and surfaces explicit `privacy_conflicts`).
