# StateMemory V2 — Offline Verification Ledger

Status: **Rust V2 is promoted and accepted live. The latest completed integration checkpoint is PR #12 at development merge `0a4b8ef`, verified with `PASS=57 FAIL=0 SKIP=0` and an isolated healthy real-workstation BJARKI Context reconciliation. Current work is the separate Issue #13 live-reconcile promotion gate; the installed timer still runs `statememoryd scan`.**

StateMemory development may continue without GitHub-hosted CI, but no unverified Rust slice is called green silently. This ledger remains the authoritative local verification record until runner-backed CI is restored. Remaining unchecked items are post-promotion hardening/test-coverage debt unless explicitly identified as blockers.

## Verification policy

During offline-verification mode:

1. Rust V2 is the active service authority; Python V1 remains a regression/reference implementation.
2. New substantial work branches from the merged primary development line.
3. New code may be implemented after static review.
4. Every substantial slice must add or extend automated tests in the repository.
5. No new Core/Desktop/Gaming/Work/Personal/Education expansion should be treated as production-ready until its accumulated local bundle passes.
6. Service-affecting changes require explicit rollout/rollback evidence rather than silent live replacement.
7. GitHub-hosted CI remains manual-only while runner capacity is constrained.

## Locally verified parity baseline

Commit `f36fbcf` completed the full local verification bundle on September 20, 2026 with:

```text
SUMMARY PASS=19 FAIL=0 SKIP=0
```

Verified locally on Kubuntu/Linux with Rust 1.93.1 and Python 3.13.15. The run covered the current Rust test suite, Clippy with warnings denied, V1 regression, scan/snapshot behavior, APT reconstruction/idempotency, history, deployment dry-run, and V1↔V2 shadow snapshot parity.

This closes the accumulated V1-parity verification debt for that commit. New Phase 3+ work creates new verification debt from this baseline.

## Locally verified Core baseline

Commit `bb4ba8c` completed the expanded local verification bundle on September 20, 2026 with:

```text
SUMMARY PASS=29 FAIL=0 SKIP=0
```

This verifies the Phase 3 Core implementation and preserves the earlier V1-parity guarantees. New Phase 4+ work creates new verification debt from this baseline.

## Locally verified Developer baseline

Commit `95e52d9` completed the expanded local verification bundle on September 20, 2026 with:

```text
SUMMARY PASS=35 FAIL=0 SKIP=0
```

This verifies the first Phase 4 Developer V2 slice and preserves the V1/Core guarantees. New historical-diagnostic work creates new verification debt from this baseline.

## Locally verified historical diagnostics baseline

Commit `acba868` completed the expanded local verification bundle on September 20, 2026 with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

This verifies the first changed-since-known-good timeline implementation while preserving V1/Core/Developer guarantees. New grouped-diagnostic work creates verification debt from this baseline.

## Locally verified grouped diagnostics baseline

Commit `4e387e6` completed the expanded local verification bundle on September 20, 2026 with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

This verifies grouped diagnostic evidence while preserving all earlier V1/Core/Developer/historical guarantees. New failure-boundary work creates verification debt from this baseline.

## Locally verified failure-boundary baseline

Commit `43d634b` completed the expanded local verification bundle on September 20, 2026 with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

This verifies bounded project outcome observations and first-failure boundary correlation while preserving all earlier guarantees. New pre-failure windowing work creates verification debt from this baseline.

## Locally verified pre-failure window baseline

Commit `a9cc1f8` completed the expanded local verification bundle on September 20, 2026 with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

This verifies bounded independent pre-failure windows while preserving all earlier guarantees. New recovery-correlation work creates verification debt from this baseline.

## Locally verified recovery correlation baseline

Commit `2e02448` completed the expanded local verification bundle on September 20, 2026 with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

This verifies explicit historical incident replay and bounded failure-to-recovery correlation while preserving all earlier guarantees. New project-incident indexing work creates verification debt from this baseline.

## Locally verified project incident index baseline

Commit `74061c3` completed the expanded local verification bundle on September 21, 2026 with:

```text
SUMMARY PASS=36 FAIL=0 SKIP=0
```

This verifies the derived project incident index while preserving all earlier guarantees. New read-only query-hardening work creates verification debt from this baseline.

## Locally verified read-only query baseline

Commit `15309cd` completed the expanded local verification bundle on September 21, 2026 with:

```text
SUMMARY PASS=37 FAIL=0 SKIP=0
```

This verifies the shared read-only SQLite query boundary while preserving all earlier guarantees. New invalid-checkpoint non-mutation work creates verification debt from this baseline.

## Locally verified invalid checkpoint baseline

Commit `133246b` completed the expanded local verification bundle on September 21, 2026 with:

```text
SUMMARY PASS=38 FAIL=0 SKIP=0
```

This verifies checkpoint mutation ordering while preserving all earlier guarantees. New Developer authoritative-empty hardening creates verification debt from this baseline.

## Locally verified Developer authoritative-empty baseline

Canonical formatted checkpoint `5d0ada0` corresponds to the September 21, 2026 local verification run at `2026-09-21T00:42:10Z`:

```text
SUMMARY PASS=39 FAIL=0 SKIP=0
Artifacts: v2/verification/20260921T004210Z
```

The verifier logged pre-format commit `4b99016`, while `cargo fmt` had already produced the exact `developer.rs` formatting committed afterward as `5d0ada0`. No semantic source change was introduced by that formatting-only commit.

## Last runner-backed green baseline

The Rust foundation previously received a real GitHub-hosted runner and passed:

- Rust formatting;
- locked dependency resolution/check;
- Rust test suite;
- `statememoryd` identity smoke.

That green baseline predates the bulk of runtime/APT/full-scan/live/resident/CLI parity work.

Everything listed below must therefore be considered **implemented but awaiting current-head verification**.

## Accumulated verification debt

### Rust compile/tooling

- [x] `cargo fmt --check`
- [x] `cargo check --locked`
- [x] `cargo test --locked`
- [x] `cargo build --locked`
- [x] `cargo clippy --locked --all-targets -- -D warnings` when Clippy is available

### Contract and persistence

- [x] V1 schema-v3 database initialization/migration tests pass
- [x] deterministic event identity remains idempotent
- [x] observed-state and coverage round trips pass
- [x] BEAR source-event duplicate handling passes
- [x] reused BEAR event ID with changed payload is rejected
- [x] secret-prone BEAR fields never persist
- [x] snapshot/live/BEAR protocol fixture tests pass
- [x] `current-v1.json` remains bounded and V1-valid
- [x] private filesystem permissions remain correct

### Runtime/developer collectors

- [x] PATH runtime inventory tests pass
- [x] runtime aliases deduplicate by resolved executable
- [x] nvm inventory discovers multiple installed Node versions
- [x] uv Python inventory passes
- [x] rustup toolchain inventory passes
- [x] failed version probes retain only sanitized status
- [x] project-local Python environments remain distinct from base Python
- [x] stable runtime identity/reconciliation tests pass
- [x] PATH deactivation does not fabricate uninstall/removal history
- [x] project descriptor fingerprint tests pass
- [x] bounded runtime requirements extraction passes
- [x] targeted refresh works for projects, descriptors, project venvs, nvm, uv and rustup

### APT/package history

- [x] rotated APT log ordering passes
- [x] plain/gzip APT history reading passes
- [x] install/upgrade/remove/purge parser tests pass
- [x] reconstructed import is idempotent
- [x] history cutoff filtering passes
- [x] dry-run creates no database
- [x] repeated real import reports duplicate rather than adding another event

### Full scan and snapshot behavior

- [x] one-shot `statememoryd scan` completes on a fixture project tree
- [x] scan produces `current-v1.json`
- [x] Python V1 protocol validator accepts the Rust-produced snapshot
- [x] collector coverage semantics match V1
- [x] removal reconciliation occurs only with authoritative coverage
- [x] legacy runtime current-state migration creates no fake event
- [x] generated revision/snapshot identity is deterministic for equivalent events

### IPC / resident service

- [x] same-user `SO_PEERCRED` tests pass on Linux
- [x] runtime/socket parent permissions pass
- [x] live event server publishes complete NDJSON
- [x] internal fields do not cross the live wire
- [x] bounded queue drops a slow client without blocking publication
- [x] BEAR provenance server handles persisted/duplicate/rejected ACKs
- [x] resident observer routes inotify → debounce → targeted refresh → durable event
- [x] project topology change rebuilds watches
- [ ] SIGINT/SIGTERM shuts observer and sockets down cleanly
- [x] explicit runtime-directory service test leaves no stale socket

### CLI / deployment

- [x] no-argument daemon identity smoke passes
- [x] `statememoryd help` passes
- [x] `statememoryd scan --dry-run` creates no database, snapshot, or generated output
- [x] `statememoryd scan` passes
- [x] `statememoryd reconstruct-apt --dry-run` passes
- [x] `statememoryd history --summary` matches V1 aggregate counts
- [ ] `statememoryd observe` startup/shutdown passes
- [x] `statememoryd systemd-install --dry-run` writes nothing
- [x] real systemd install writes exactly the three approved user units
- [x] installer never calls `systemctl`, `sudo`, enable or start

### V1 regression + V1↔V2 parity

- [x] complete Python V1 pytest suite still passes
- [x] shadow comparator can run V1 and V2 against the same project tree
- [x] shadow comparator reports no unexpected snapshot differences
- [x] intentional environment differences are documented rather than silently accepted
- [x] representative fixture comparison covers project/Git/runtime/environment data
- [x] representative real-workstation comparison completed: campaign-002, 13/13 equal, 0 mismatches/errors, 7,552-second span

## Phase 3 verification debt

These checks apply to work added after the locally verified `f36fbcf` parity baseline.

### Core PC preview

- [x] `statememoryd core-preview` compiles and reports `persisted: false`
- [x] core preview does not create or modify the StateMemory database
- [x] core preview does not change V1 event revision or `current-v1.json`
- [x] OS/kernel/boot collector reports bounded structural identity
- [x] hardware collector excludes DMI serial numbers and product UUIDs
- [x] CPU/memory collector reports only bounded structural capacity/identity
- [x] storage collector excludes drive serial/WWN identity
- [x] graphics collector exposes bounded PCI IDs/driver without serial identity
- [x] network collector excludes MAC addresses, IP addresses, SSIDs, and credentials
- [x] power collector excludes power-supply serial identity
- [x] thermal collector reports bounded zone type/temperature without arbitrary sensor content
- [x] unavailable Core sources report degraded/unavailable coverage rather than false absence
- [x] Phase 3 tests pass under `cargo test --locked`
- [x] desktop/session collector reads only allowlisted bounded environment identity
- [x] display collector never reads or publishes EDID
- [x] audio/input identities remain stable across kernel card/event renumbering
- [x] USB collector excludes serials and aggregates identical devices
- [x] filesystem collector stores safe mount classes/types rather than arbitrary mount paths
- [x] transient virtual/container network interfaces are excluded from Core
- [x] failed user/system service collection stores unit/load/active/sub only, with no descriptions or journals
- [x] service probes enforce timeout and output bounds
- [x] pressure metrics refresh current state without generating history churn
- [x] V2 storage rejects secret-prone/unique-identifier keys before persistence
- [x] corrupted unsafe V2 state is rejected again before current-v2 publication
- [x] V2 snapshot protocol enforces recursive bounds, profiles, timestamps, coverage, and state-object shape
- [x] invalid Core observed_at is rejected before database creation
- [x] `statememoryd v2-history --summary` is read-only and reports isolated V2 events
- [x] Phase 3 remains Clippy-clean with `-D warnings`
- [x] V2 extension schema coexists with V1 schema version 3 without modifying it
- [x] V2 events advance only the V2 revision counter
- [x] Core persistence writes only `v2_*` tables
- [x] complete Core collectors reconcile removed evidence; degraded/unavailable collectors preserve prior evidence
- [x] thermal-only changes refresh current state without adding history events
- [x] power capacity-only changes refresh current state without adding history events
- [x] `current-v2.json` is private, atomic, bounded, and contains only V2 state
- [x] Core scan does not create or modify `current-v1.json`
- [x] Core scan leaves the V1 event revision unchanged in an isolated database

## Phase 4 verification debt

These checks apply to work added after the locally verified Core checkpoint `bb4ba8c`.

### Developer V2 + known-good checkpoints

- [x] V2 extension schema 1 upgrades to schema 2 without losing Core V2 state
- [x] `developer-preview` is read-only and does not initialize the V2 namespace
- [x] `developer-scan --dry-run` is non-mutating
- [x] Developer descriptor collection is limited to fixed Dockerfile/Compose/devcontainer/build-system paths
- [x] Developer descriptor evidence contains fingerprints/metadata but never file contents
- [x] oversized Developer descriptors degrade coverage without being read
- [x] unavailable project paths are degraded coverage, not authoritative absence
- [x] Developer V2 persistence leaves V1 revision and `current-v1.json` unchanged
- [x] Developer V2 state publishes `profiles = ["core", "developer"]`
- [x] Developer descriptor changes advance V2 history
- [x] degraded Developer collection preserves prior V2 state instead of fabricating removals
- [x] project checkpoints require an explicit success source
- [x] project checkpoints store hashes/references rather than project paths or source contents
- [x] runtime checkpoint identities are opaque and do not expose executable/install paths
- [x] identical project checkpoint recording is idempotent in both checkpoint rows and V2 events
- [x] project checkpoint events advance only V2 history
- [x] latest known-good project checkpoint is deterministic
- [x] immediate diff against an unchanged known-good checkpoint reports no change
- [x] bounded project descriptor change is reported by `--diff-latest`
- [x] checkpoint diff reports `causation: not-inferred`
- [x] Phase 4 Rust tests pass under `cargo test --locked`
- [x] Phase 4 remains Clippy-clean with `-D warnings`
- [x] original V1 regression and V1↔V2 parity gates remain green

## Historical diagnostics verification debt

These checks apply to work added after the locally verified Developer checkpoint `95e52d9`.

### Changed since known good

- [x] `project-diagnose` returns null when no known-good checkpoint exists
- [x] unchanged project immediately after a checkpoint reports no candidate changes
- [x] V1 and V2 candidate events are merged in timestamp order
- [x] candidate events expose durable event IDs and source streams
- [x] project-scoped V1 runtime subjects are sanitized so executable/install paths are not emitted
- [x] system software events are bounded and labeled as context rather than proof of causation
- [x] V2 Developer and Core events are included as bounded context
- [x] checkpoint bookkeeping events are excluded from diagnostic candidates
- [x] diagnostic timeline respects the configured limit and reports truncation
- [x] current degraded/unavailable collector coverage is surfaced as a limitation
- [x] diagnostic output reports `causation: not-inferred`
- [x] mixed V1 descriptor + V2 Developer changes are both visible after a known-good checkpoint
- [x] diagnostic JSON does not publish Dockerfile contents or project-root paths
- [x] historical diagnostics tests pass under `cargo test --locked`
- [x] historical diagnostics remain Clippy-clean with `-D warnings`
- [x] V1/Core/Developer regression gates remain green

## Grouped diagnostics verification debt

These checks apply to work added after the locally verified historical-diagnostics checkpoint `acba868`.

- [x] grouped diagnostic evidence is derived deterministically from checkpoint diff + candidate timeline
- [x] project/Git changes map to `project-state`
- [x] Developer descriptor/environment changes map to `build-dependency-inputs`
- [x] runtime additions/removals/state changes map to `runtime-toolchain`
- [x] system software and Core system evidence remain context groups rather than causal claims
- [x] grouped evidence includes durable V1/V2 event references
- [x] grouped event references preserve candidate-timeline order
- [x] evidence-basis and signal lists are deterministic and deduplicated
- [x] group output contains no score, probability, likelihood, severity, ranking, or preferred suspect
- [x] every group reports `interpretation: candidate-change-group`
- [x] every group reports `causation: not-inferred`
- [x] mixed V1/V2 integration verification exposes the expected grouped evidence
- [x] grouped diagnostics remain privacy-safe and do not expose project-root paths or descriptor contents
- [x] Rust tests and Clippy remain green
- [x] V1/Core/Developer/historical regression gates remain green

## Failure-boundary diagnostics verification debt

These checks apply to work added after the locally verified grouped-diagnostics checkpoint `4e387e6`.

- [x] `project-outcome` requires an already observed project
- [x] outcome kind is restricted to `build|tests`
- [x] outcome status is restricted to `failed|degraded`
- [x] source label is bounded to 1–64 safe identifier bytes
- [x] outcome persistence contains only kind/status/source-label structural metadata
- [x] outcome persistence never stores commands, stdout/stderr, logs, stack traces, reason text, or arbitrary messages
- [x] identical outcome observations are idempotent
- [x] `project-diagnose` returns the earliest valid failure/degradation after known-good
- [x] later failure observations do not replace the first failure boundary
- [x] outcome events are excluded from candidate-change timeline and grouped candidate evidence
- [x] candidate event references before the first failure are reported separately
- [x] candidate-before-failure references preserve source-stream + durable event ID
- [x] no-failure diagnostics continue to return a null boundary
- [x] failure boundary reports `interpretation: observed-outcome-boundary`
- [x] failure boundary reports `causation: not-inferred`
- [x] mixed V1/V2 candidate changes followed by test failure pass the integration gate
- [x] failure-boundary diagnostics remain privacy-safe
- [x] Rust tests and Clippy remain green
- [x] V1/Core/Developer/historical/grouped regression gates remain green

## Pre-failure window verification debt

These checks apply to work added after the locally verified failure-boundary checkpoint `43d634b`.

- [x] no pre-failure window is produced unless explicitly requested
- [x] requested window is restricted to 1–10,080 minutes
- [x] pre-failure interval is inclusive at the start and exclusive at the failure boundary
- [x] pre-failure evidence is queried independently of the ordinary diagnostic timeline limit
- [x] a truncated full timeline cannot hide a near-failure event from the window
- [x] window candidates remain bounded to the most recent 512 relevant events
- [x] window reports truncation when more than 512 candidates exist
- [x] project outcome/failure events remain excluded from window candidate evidence
- [x] window returns durable source-stream + event-ID references only
- [x] full candidate timeline and grouped diagnostics remain unchanged by requesting a window
- [x] window reports `interpretation: bounded-pre-failure-temporal-window`
- [x] window reports `causation: not-inferred`
- [x] integration fixture includes the 20:24 V2 Developer event in a 1-minute window before the 20:25 failure
- [x] integration fixture excludes the older 20:23 V1 event from that 1-minute window
- [x] Rust tests and Clippy remain green
- [x] V1/Core/Developer/historical/grouped/failure-boundary regression gates remain green

## Recovery correlation verification debt

These checks apply to work added after the locally verified pre-failure-window checkpoint `a9cc1f8`.

- [x] ordinary `project-diagnose` remains anchored to the latest known-good checkpoint
- [x] `--checkpoint-id` explicitly anchors a historical incident to the requested project checkpoint
- [x] a checkpoint belonging to another project is rejected
- [x] explicit historical comparison does not silently follow the latest checkpoint
- [x] first recovery is the earliest known-good checkpoint strictly after the first observed failure
- [x] a later known-good checkpoint does not replace the first recovery boundary
- [x] recovery boundary reports checkpoint ID, observed timestamp, and explicit success source
- [x] recovery boundary reports `interpretation: observed-known-good-recovery-boundary`
- [x] recovery boundary reports `causation: not-inferred`
- [x] failure-to-recovery interval is strictly `(failure, recovery)`
- [x] outcome/failure events and checkpoint bookkeeping are excluded from recovery candidate evidence
- [x] recovery evidence contains durable V1/V2 source-stream + event-ID references only
- [x] recovery interval is independently bounded to at most 512 relevant events with explicit truncation
- [x] recovery interval reports `interpretation: bounded-failure-to-recovery-interval`
- [x] recovery interval reports `causation: not-inferred`
- [x] after recovery, ordinary latest-baseline diagnosis starts from the recovery checkpoint and does not resurrect the prior failure
- [x] historical anchored diagnosis still replays the completed failure/recovery incident
- [x] recovery diagnostic output remains privacy-safe and excludes descriptor contents/project-root paths
- [x] Rust tests and Clippy remain green
- [x] all V1/Core/Developer/historical/grouped/failure/window regression gates remain green

## Project incident index verification debt

These checks apply to work added after the locally verified recovery-correlation checkpoint `2e02448`.

- [x] `project-incidents` is derived from existing checkpoints/outcomes and creates no incident table
- [x] missing-database incident query returns empty history without creating a database
- [x] existing incident database is opened read-only
- [x] failure before the first known-good checkpoint is ignored
- [x] checkpoint interval with no failure creates no incident
- [x] first failure/degradation in a checkpoint interval becomes the incident failure boundary
- [x] additional outcomes before recovery increment `observed_outcome_count` without creating duplicate incidents
- [x] next known-good checkpoint closes the incident as `recovered`
- [x] failure after the latest known-good checkpoint creates an `open` incident
- [x] recovered/open incident history is ordered newest failure first
- [x] incident IDs deterministically reference anchor checkpoint + first failure event
- [x] incident timestamp pairing uses RFC3339 absolute time and works across differing offsets
- [x] incident list limit is restricted to 1–128
- [x] incident history reports truncation when the bound is exceeded
- [x] index reports `interpretation: derived-project-incident-index`
- [x] every incident reports `interpretation: derived-project-incident`
- [x] index and incidents report `causation: not-inferred`
- [x] incident output contains only bounded checkpoint/outcome metadata and no descriptor contents/project-root paths
- [x] integration fixture exposes one recovered incident followed by one open incident
- [x] Rust tests and Clippy remain green
- [x] all V1/Core/Developer/historical/grouped/failure/window/recovery regression gates remain green

## Read-only query hardening verification debt

These checks apply to work added after the locally verified project-incident-index checkpoint `74061c3`.

- [x] shared query opener uses SQLite `SQLITE_OPEN_READ_ONLY`
- [x] shared query opener enables `PRAGMA query_only=ON`
- [x] opening a missing database for read fails without creating the file
- [x] mutation through the shared read-only connection is rejected
- [x] V1 event/state/coverage/revision read helpers use the shared read-only opener
- [x] V2 state/coverage/revision read helpers use the shared read-only opener
- [x] V1 history queries have no writable SQLite open
- [x] V2 history queries have no writable SQLite open
- [x] project checkpoint lookup/recovery lookup use read-only connections
- [x] project diagnostic correlation has no writable SQLite open
- [x] project incident history uses the shared read-only opener
- [x] query-only CLI commands leave a missing database path absent
- [x] missing-database read failure does not initialize schema or directories
- [x] intended mutation paths remain writable and existing persistence tests stay green
- [x] Rust format/check/test/build and Clippy remain green
- [x] all V1/Core/Developer/historical/grouped/failure/window/recovery/incident regression gates remain green

## Invalid checkpoint non-mutation verification debt

These checks apply to work added after the locally verified read-only-query checkpoint `15309cd`.

- [x] project-checkpoint validates bounded arguments before V2 initialization
- [x] missing project lookup happens before V2 initialization
- [x] missing project returns `ProjectNotObserved`
- [x] missing project leaves `v2_schema_version` absent
- [x] missing project leaves `v2_events` absent
- [x] missing project leaves `v2_states` absent
- [x] missing project leaves `v2_collector_coverage` absent
- [x] missing project leaves `v2_checkpoints` absent
- [x] valid checkpoint requests still initialize/persist V2 normally
- [x] checkpoint idempotency remains intact
- [x] Rust format/check/test/build and Clippy remain green
- [x] all prior V1/Core/Developer/diagnostic/incident/read-only regression gates remain green

## Developer authoritative-empty verification debt

These checks apply to work added after the locally verified invalid-checkpoint checkpoint `133246b`.

- [x] Developer completeness requires V1 `projects` coverage to be healthy
- [x] missing V1 project coverage is non-authoritative
- [x] degraded V1 project coverage is non-authoritative
- [x] unavailable V1 project coverage is non-authoritative
- [x] degraded project coverage may still publish available Developer evidence
- [x] project-coverage limitation reason is preserved over later descriptor-specific errors
- [x] zero project rows with missing/degraded coverage do not remove previous Developer state
- [x] partial project rows with degraded coverage do not authorize removals of missing Developer subjects
- [x] healthy project coverage with zero rows is authoritative empty and may remove stale Developer state
- [x] Developer V2 coverage is degraded when V1 project coverage is non-authoritative
- [x] Developer V2 coverage is healthy for authoritative healthy-empty collection
- [x] integration fixture proves degraded zero-row preservation followed by healthy-empty removal
- [x] Rust format/check/test/build and Clippy remain green
- [x] all prior V1/Core/Developer/diagnostic/incident/read-only/checkpoint regression gates remain green

## Stable Python V1 parity debt

Rust V2 must close these stable Python `development` capabilities before broader personal-computer profile expansion is treated as promotion scope:

- [x] human-owned project metadata category/status loading parity — locally verified at `3568478`; generated-view integration remains part of the project-view item below
- [x] generated project dashboard/detail/category view parity — metadata-aware path plus V1 no-`projects.json` base fallback and degraded-scan layering locally verified at `bb7a84b` (`PASS=43 FAIL=0 SKIP=0`)
- [x] generated runtime detail view parity — renderer + periodic scan integration locally verified at `2406cff` (`203` Rust tests; `PASS=42 FAIL=0 SKIP=0`); stale runtime-detail cleanup remains intentionally deferred to System Provenance coverage parity
- [x] generated Daily/Today and dated daily view parity — locally verified at `359d80b`
- [x] generated Setup History parity — locally verified at `359d80b`
- [x] generated System Provenance view parity — coverage/runtime/project-environment rendering plus authoritative generated-detail cleanup locally verified at `359d80b`
- [x] generated BEAR Runtime/Resource Authority/Performance/Timeline/Recent Changes/BEAR Events/Configuration view parity — eight-page rebuildable renderer, scan CLI integration, and resident refresh loop locally verified at `359d80b`
- [x] generated-view cleanup/lifecycle parity — cleanup helper plus System Provenance authority-gated lifecycle integration locally verified at `359d80b`
- [x] generated-file path/ownership safety proves human-owned notes are untouched — BEAR path confinement plus full-scan human-owned vault hash gate locally verified at `359d80b`
- [x] deterministic presentation parity fixture(s) compare Python and Rust output semantics — `v2/tools/presentation_compare.py` byte-compare gate locally verified at `359d80b`
- [x] stable V1 parity remains green together with all Rust V2 safety/history gates — full local verifier `PASS=49 FAIL=0 SKIP=0` at `359d80b`

Frozen Stage-0 Context ingest and semantic-view work is tracked separately and is not silently counted as stable V1 parity.

## Promotion bundle hardening after preflight review

- [x] Stable binary deployment path — the first prepared bundle correctly preserved rollback state but proposed systemd units pointed at the repository debug build. The hardened bundle stages the exact verified Rust binary and proposes deployment to `~/.local/libexec/logiclab-statememory/statememoryd`; locally verified at `0af273a` with `PASS=56 FAIL=0 SKIP=0`.
- [x] Scan-safe guarded switch — activation/rollback stop the timer, oneshot scan service, and observer, and verify captured/staged hashes before replacing live artifacts; locally verified at `0af273a` with `PASS=56 FAIL=0 SKIP=0`.
- [ ] The original `promotion-bundle-002` is superseded and must not be activated.

## Real-machine shadow findings

- [x] September 21, 2026 read-only promotion preflight accepted against `campaign-002`: `preflight_passed=true`, `mutation_performed=false`, all durable-state, rollback-hash, user-systemd, binary, and Rust unit-preview checks passed.

- [x] Campaign `campaign-002` accepted: 13 completed runs, 13 equal, 0 mismatches, 0 errors, `span_seconds=7552`, `interrupted=false` on September 21, 2026.

- [x] Live Git-state shadow race — second real-machine shadow run on September 21, 2026 found one project dirty-flag mismatch (plus five derived presentation differences) even though Python and Rust use the same Git status command. Fixed by concurrent V1/V2 shadow execution; confirmed by a clean real-machine comparison and subsequent 13/13 shadow campaign.


- [x] Project venv executable alias parity — first real-machine shadow run on September 21, 2026 found nine V1/Rust snapshot mismatches plus nine derived runtime-view mismatches because Rust reused the uv selector (`python3` first) for project venvs while V1 prefers `python` first. Fixed and confirmed by a clean concurrent real-machine comparison and subsequent 13/13 shadow campaign.

## Shadow/promotion tooling verification debt

These checks apply to tooling added after the locally verified parity checkpoint `359d80b`. None of these tools promote the service automatically.

- [x] single-run shadow comparison covers both `current-v1.json` and the generated Markdown tree — locally verified at `1a1a4ab`
- [x] repeated shadow campaign records isolated run evidence, append-only ledger, cumulative summary, and safe resume semantics — locally verified at `1a1a4ab`
- [x] shadow readiness evaluates only caller-supplied run/span criteria and requires zero mismatches/errors — locally verified at `1a1a4ab`
- [x] readiness rejects unmet criteria without mutating StateMemory state — locally verified at `1a1a4ab`
- [x] promotion preflight is read-only and never invokes mutating `systemctl` verbs — locally verified at `1a1a4ab`
- [x] promotion preflight fingerprints current unit files for rollback and validates durable DB/snapshot/user-systemd availability — locally verified at `1a1a4ab`
- [x] promotion bundle refuses insufficient shadow evidence — locally verified at `1a1a4ab`
- [x] promotion bundle stages Rust units outside the live systemd directory — locally verified at `1a1a4ab`
- [x] promotion bundle captures exact rollback unit files and a consistent SQLite backup — locally verified at `1a1a4ab`
- [x] promotion bundle leaves live unit files unchanged — locally verified at `1a1a4ab`
- [x] generated activation/rollback plans are never executed by StateMemory tooling — locally verified at `1a1a4ab`
- [x] all earlier parity/safety/history gates remain green together — full local verifier `PASS=56 FAIL=0 SKIP=0` at `1a1a4ab`


## Computer Map v0.1 experimental verification debt

These checks apply to the experimental Computer Map work. The accumulated Computer Map batch passed the full local verifier at canonical checkpoint `3568478` (`PASS=40 FAIL=0 SKIP=0`). Computer Map is not a stable-V1 parity or promotion blocker.

- [x] `computer-map` is a read-only query surface
- [x] missing database query does not create a database
- [x] Computer Map has stable protocol/schema/observation-only authority fields
- [x] top-level domain set is exactly Core/Desktop/Artifacts/Development/Gaming/AI
- [x] existing V2 Core state is projected into Core
- [x] existing V1 project/runtime/environment state is projected into Development
- [x] existing V2 Developer state is projected into Development
- [x] Core coverage is derived from existing `core-*` coverage records
- [x] Development coverage merges V1 development coverage and V2 `developer-*` coverage
- [x] mixed healthy/unavailable sources degrade rather than collapsing the entire domain to unavailable
- [x] domains with no implemented adapter report unavailable + `adapter-not-implemented`
- [x] internal StateMemory database path is not published
- [x] Computer Map query does not advance V1 revision
- [x] Computer Map query does not advance V2 revision
- [x] Computer Map works against a V1-only database without creating the V2 namespace
- [x] Rust format/check/test/build and Clippy remain green
- [x] all prior StateMemory regression gates remain green

## One-command local verification

Run from the repository root:

```bash
bash v2/tools/verify_local.sh
```

The script intentionally runs as many checks as possible instead of stopping after the first failure.

Results are written to:

```text
v2/verification/<UTC timestamp>/
├── report.txt
├── summary.tsv
├── result.json
└── per-step *.log files
```

The `v2/verification/` directory is ignored by Git.

A successful run should finish with:

```text
SUMMARY PASS=<n> FAIL=0 SKIP=<n>
```

A skip is acceptable only when the report explains an optional missing tool such as Clippy or pytest. Critical Rust build/test/parity steps must not be skipped for promotion.

## Suggested command on Austin's Kubuntu workstation

```bash
git switch main
git pull --ff-only
bash v2/tools/verify_local.sh
```

If Cargo is unavailable, install/activate the existing Rust toolchain first and rerun the same command. The live implementation is already Rust. Do not mutate the installed service as part of an ordinary repository verification run.

## Restoring GitHub Actions later

The V2 workflow is intentionally set to manual-only while hosted Actions capacity is constrained.

When hosted CI is available again, restore automatic PR execution by adding the `pull_request` trigger back to:

```text
.github/workflows/statememory-v2-rust.yml
```

Then trigger a run against the current V2 head and require:

1. format/check/test/build;
2. daemon smoke;
3. V1↔V2 shadow snapshot parity;
4. zero uncommitted rustfmt diff.

Current Rust promotion is complete. For new service-affecting work, require a current-head green run plus task-specific real-workstation rollout/rollback evidence.

## Promotion rule

StateMemory V2 is **not promoted because it has more features**.

It is promoted only when:

- V1 behavior is preserved where required;
- all privacy/authority boundaries remain intact;
- current-head Rust verification passes;
- V1 regression passes;
- V1↔V2 shadow differences are understood;
- V2 has been run in parallel without damaging V1 state;
- the service switch is explicit and reversible.


## Post-migration environment fidelity

- [x] Session toolchain environment observation — completed by Issue #4 / PR #11 using manager-native bounded mise evidence plus existing nvm/uv/rustup/project/PATH observations; no shell RC sourcing or systemd PATH copying.


## Unified reconciliation live-promotion debt

Issue #13 owns these gates. They are intentionally separate from the already-completed implementation of the non-live `reconcile` command.

- [x] repository-level full reconciliation with BJARKI Context absent reports Context coverage `unavailable`, preserves prior Context state, and leaves unrelated adapters/snapshot healthy — PR #14; verified in `20260923T003926Z`
- [x] repository-level full reconciliation with malformed/private Context reports `degraded`, preserves prior Context state, and leaves unrelated adapters/snapshot healthy — PR #14; verified in `20260923T003926Z`
- [x] generated StateMemory systemd units are regression-tested to contain no BJARKI service/runtime dependency — PR #14
- [x] real-workstation live-equivalent `scan` versus isolated `reconcile` comparison recorded — `reconcile-promotion-20260923T005020Z`
- [x] periodic reconcile runtime measured and accepted for the configured cadence — scan 45.076905s; reconcile 46.520912s; ratio 1.032 under a 15-minute cadence
- [x] rollback scan unit captured before cutover; PR #16 additionally stages the exact deployed binary plus all three units before activation
- [x] explicit reversible live timer cutover completed — PR #16; deployed binary `a8867ea5...50c2e`, periodic `ExecStart=... statememoryd reconcile`
- [x] post-cutover observer/timer/service health and V1/V2 snapshots verified — activation-triggered and timer-triggered reconciliations both exited 0; timer remained active/waiting
- [x] rollback independently verified from staged evidence — exact pre-cutover binary/units/database hash-pinned in `reconcile-cutover-20260923T011701Z`; isolated verifier fixture proved preparation preserves live inputs

Issue #13 is accepted. `statememoryd reconcile` is the normal live periodic composition path; the legacy `scan` path remains available as a rollback/reference behavior rather than the scheduled default.

## Issue #8 semantic Obsidian / AI OS projection gates

Issue #8 owns these presentation-only gates. Semantic views must remain rebuildable from durable StateMemory truth and must not become another source of truth.

### Slice 1 — owned semantic frontmatter and StateMemory Base

- [x] Rust unit tests verify the StateMemory frontmatter schema is deterministic and narrow — PR #19; full verifier `PASS=61 FAIL=0 SKIP=0`
- [x] existing StateMemory-owned Markdown bodies are preserved when semantic frontmatter is added/refreshed — PR #19
- [x] foreign/human frontmatter is never replaced by the semantic annotation pass — PR #19
- [x] files outside the configured `Generated/` tree remain byte-for-byte unchanged — repository integration gate in PR #19
- [x] `.obsidian/` configuration remains untouched — repository integration gate in PR #19
- [x] `Generated/Views/StateMemory.base` is generated deterministically — PR #19
- [x] project semantic metadata reuses existing human-owned project category/status metadata — PR #19
- [x] runtime semantic metadata reuses existing normalized runtime identity/manager/scope facts — PR #19
- [x] Python V1 compatibility parity still compares legacy Markdown bodies exactly after stripping only exact StateMemory-owned Rust frontmatter — PR #19
- [x] shadow presentation parity strips only exact StateMemory-owned Rust frontmatter and still detects all other Markdown differences — PR #19
- [x] full local verifier passes with zero failures — `v2/verification/20260923T021048Z`, `PASS=61 FAIL=0 SKIP=0`

### Slice 2 — durable evidence relationships

- [x] annotate/link bounded BEAR-generated presentations after BEAR rendering without copying BEAR authority state — PR #20
- [x] expose Context coverage plus retained bounded Context projection from StateMemory V2 only — PR #20
- [x] expose Toolchain coverage plus aggregate durable state counts without copying source paths/payloads — PR #20
- [x] generate one bounded `Generated/Systems/AI OS Evidence.md` view from persisted StateMemory evidence — PR #20
- [x] missing/degraded Context remains visibly unavailable/degraded while retained projection is labeled as retained evidence — PR #20
- [x] rejected/private Context values never appear in semantic output — PR #20
- [x] semantic rendering remains presentation-only and cannot turn reconciliation data health into execution authority — PR #20
- [x] full behavioral verifier passed all 60 substantive gates; sole rustfmt failure was corrected by formatting-only follow-up and targeted `cargo fmt --check` passed — PR #20

### Slice 3 — Computer Map as the model-facing projection

- [x] implement the existing Computer Map `ai` domain instead of creating a second model inventory — PR #21
- [x] AI domain reads only durable StateMemory Context/Toolchain state plus curated BEAR provenance — PR #21
- [x] Context is reduced again to bounded project/profile/health relationships; machine identity is not copied into the AI domain — PR #21
- [x] Toolchain data is represented as state-type counts rather than raw payload/path copies — PR #21
- [x] BEAR data is represented as bounded profile/service/event summaries rather than authority internals or event details — PR #21
- [x] AI domain is implemented-but-unavailable when no relevant durable V2 coverage exists — PR #21
- [x] Computer Map remains read-only and mutation-free — PR #21
- [x] full behavioral verifier passed all 60 substantive gates; sole rustfmt failure was corrected by formatting-only follow-up and targeted `cargo fmt --check` passed — PR #21

### Slice 4 — authoritative cleanup and regeneration

- [x] runtime semantic cleanup occurs only when every runtime-producing manager source and project-environment source is authoritative for the cycle — PR #22
- [x] incomplete or disabled runtime sources preserve stale runtime notes — PR #22
- [x] cleanup removes only exact StateMemory-owned runtime semantic Markdown and does not delete foreign/human, legacy-unowned, symlink, non-Markdown, or wrong-semantic-type files — PR #22
- [x] project stale category/detail cleanup remains gated by complete project coverage and existing metadata-render path — existing accepted project-view behavior retained through PR #22
- [x] deleting `Generated/Systems/AI OS Evidence.md` and `Generated/Views/StateMemory.base` followed by reconciliation reconstructs byte-identical projections — PR #22
- [x] regeneration uses the existing durable StateMemory store and normal reconciliation path; no second persistence layer or repair command is added — PR #22
- [x] full local verifier passes with zero failures — `v2/verification/20260923T041814Z`, `PASS=61 FAIL=0 SKIP=0`



## Issue #24 — Local AI / Ollama evidence v1

- [ ] installed and running Ollama endpoint coverage are independent
- [ ] healthy installed coverage authorizes only installed-model removal
- [ ] healthy running coverage authorizes only running-model removal
- [ ] unavailable/degraded endpoint coverage preserves prior evidence for its state type
- [ ] response projection is allowlisted and excludes prompts, responses, templates, system prompts, paths, tokens, and arbitrary fields
- [ ] non-loopback endpoint configuration is rejected before transport execution
- [ ] V1 revision remains unchanged by Local-AI persistence
- [ ] V2 snapshot advertises the `ai` profile when AI coverage exists
- [ ] Computer Map projects only durable bounded Local-AI state
- [ ] Ollama absence does not make whole reconciliation fail
- [ ] full local verifier passes with zero failures
- [ ] real-workstation evidence confirms bounded Ollama state when available or honest unavailable coverage when absent
