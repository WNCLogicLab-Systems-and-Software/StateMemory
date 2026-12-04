# 03B-04B repository and local upstream contracts

Accepted parent: 3579791bad2a018ccecb4199cbda1b441df5ba8d, tree 770a3892b9046429cd114069b701f52e33ec7678.

## Existing contracts
Project subjects remain the existing immediate-child names and paths. Existing checkpoint IDs, stored baseline payloads, events and provenance hashes are not rewritten. Git's healthy six-field V1 wire projection stays unchanged. SQLite and protocol versions stay unchanged. One explicitly authorized projects root remains the discovery boundary. Git metadata is admitted through source_capture and bounded, preflight-restricted subprocesses.

## Chosen extension
An optional `git.relationships` object in existing project JSON supplies Developer evidence. The existing project collector remains the only observer. No new collector/DB/daemon/dependency is introduced. A small Rust module handles opaque metadata references, local upstream probes, retention and safe projections. Alternatives rejected: URL identity conflates copies and uses sensitive configuration; path-only identity conflates repository recreation; a permanent registry requires unapproved storage authority.

Repository references identify the approved common metadata directory incarnation; worktree references identify the approved per-worktree metadata directory incarnation and work directory location. Inputs are root-scoped canonical locations and descriptor metadata (device/inode/birth time), hashed with SHA-256 and domain prefixes. No raw metadata paths or filesystem identity numbers are newly exported. A missing birth time, unsafe pointer, unavailable capture or changed revalidation yields unavailable identity rather than inferred continuity. Main and linked worktrees share common metadata but retain distinct worktree refs. Approved one-level symlink aliases are resolved only to an existing immediate child in the same root and share refs; project subjects remain intact. Outside-root aliases remain rejected. Moves change location refs; copies/recreation change incarnations; stable physical identity is not promised. Symlink roots or metadata edges remain rejected.

Upstream is observed through bounded read-only config/ref queries. Target and branch refs are opaque, repository-scoped hashes; no remote URL supplies identity. States: configured, not_configured, missing_local_ref, detached, unborn, unavailable. Counts are optional nonnegative local-reference comparisons; missing, failed, malformed, shallow or ambiguous comparisons yield null counts. Shallow history is explicit. Comparisons use captured hexadecimal HEAD and tracking object IDs. No fetch/network/authentication/helpers. Failure, timeout and output-limit statuses are structured and raw diagnostics remain suppressed.

Current successful observations survive other subprobe failures. Retention of new upstream evidence requires matching verified repository/worktree/branch/target anchors; unrelated or negative predecessors cannot supply it. Retained data is explicitly marked, failure statuses remain current, and the existing conservative whole-row clock remains stale. Incomplete identity/upstream observations alone do not manufacture semantic changes; genuinely verified relationship changes do. Complete discovery alone authorizes removal.

## Compatibility and surfaces
New optional data is published only at extension points tolerated by existing validators: separate top-level `project_relationships` in snapshot/live/CLI JSON, leaving strict six-field Git and project wire payloads unchanged. Ordinary extensions contain only allowlisted structural fields, opaque refs, booleans, bounded status labels and counts. Existing generic project evidence in inventory, Computer Map and JSON views carries the same sanitized extension. Diagnostics exposes a separate scoped retained-evidence list. Evidence preview uses its existing generic Developer state envelope (`developer-project-relationships`) as a query-only projection of scoped V1 evidence, because its root fields are exact; no V2 relationship rows or second authority are persisted. Its observed clock is conservatively marked legacy/unqualified and its other clocks remain unknown. No checkpoint baseline changes. Markdown uses the existing manifest-owned project detail writer. Legacy records without relationships remain readable and emit no invented extension. External BEAR consumer qualification remains separate; frozen Python files remain unchanged. The prior degraded-Rust/frozen-Python validator limitation remains.

## Execution and acceptance plan
1. Add synthetic RED identity/upstream, legacy consumer, retention and private-canary regressions before implementation. Establish local ahead/behind/diverged refs without network.
2. Implement metadata refs and alias handling using existing containment primitives; implement upstream probes with existing bounded Git dispatch; integrate applicability and conservative freshness.
3. Add allowlisted extension projections at existing surfaces, preserve six-field parity, historical identities and hidden-profile filtering. Run focused native controls and full suite.
4. Independent scoped source review; resolve substantiated findings. Run 30 resident authorization repetitions and five each disabled/malformed controls, escalate to 120 only if shared authorization changes.
5. Full precommit verifier, separate candidate commit, exact-commit full verifier; reconcile primary counts. Changed/cumulative privacy scans retain 20 historical findings; no allowlist expansion. Screen and checksum narrow review package, separately validate final ZIP.

No production access (including read-only inspection), remote Git, observed-repository writes, new roots/recursion, schema/protocol/dependencies, licensing, deployment, publication, push, merge or 03B-05 work. Read-only synthetic fixtures are the only observed repositories; fixture creation is test setup.

## Opt-in compatibility boundary
Set `provenance.repository_relationships` to `true` in an explicitly authorized Developer configuration to collect this optional intelligence. Missing/false preserves the existing Python/Rust presentation and six-field Git compatibility. Invalid non-boolean values fail config loading. This is a collection option within the existing Developer profile and roots, never a consent grant. Source-byte policy checks and admission remain unchanged. Public direct collector helpers exercise the relationship-enabled implementation for synthetic/source consumers. Preview/query extensions read retained enabled evidence and do not rescan arbitrary projects.

When identity or branch evidence becomes unavailable, there is no asserted relationship continuity: fields stay unavailable. Event comparison ignores that unavailable relationship on failure and recovery; real verified branch/HEAD changes still produce the existing Git events. Counts retained after a failed HEAD comparison bind the retained HEAD and are marked retained under an unchanged conservative envelope clock. Target/branch/repository/worktree changes prevent inappropriate retention.


## 03B-04B-C1 strictly local object resolution
Every command at the shared Git boundary uses `--no-lazy-fetch` and
`GIT_NO_LAZY_FETCH=1`, plus `protocol.allow=never`, an empty
`GIT_ALLOW_PROTOCOL` allowlist and `GIT_PROTOCOL_FROM_USER=0`. The empty
allowlist denies all built-in and external transports even when repository
configuration explicitly allows one. Git must recognize `--no-lazy-fetch`
(introduced upstream in 2.45); older builds reject the global option before
executing a collector command and Git evidence becomes unavailable. No version
string is treated as proof of enforcement. Qualification exercises the actual
collector on installed Git with a promisor repository and a harmless local
helper, including an executable positive control and transport-only control
that strips both lazy-fetch switches. Other Git builds require equivalent
qualification before support is claimed. Bounded execution, descriptor pinning
and include/filter/alternate-store preflight remain in place.

Missing local objects leave comparison counts null and comparison status
unavailable. A compatible previous comparison can remain with `retained=true`,
the current failed probe/comparison status and the existing stale whole-row
clock. This does not verify zero divergence or remote-server state. Collection
must not fetch objects or write repository state. This is transport denial at
the Git boundary, not a complete subprocess or filesystem sandbox; the prior
concurrent metadata/configuration limitation remains.

### Collection option and retained visibility
`provenance.repository_relationships` is an optional collection switch within
the existing Developer profile. `false` or omission stops new relationship
collection; it does not grant consent, revoke the Developer profile, delete
historical SQLite evidence, or retroactively erase previously collected
relationships. Existing retained relationship evidence can remain visible
through ordinary evidence queries while the Developer profile is authorized;
legacy presentation on a new collection without relationship data has no
invented extension. Normal provenance/freshness rules still apply to retained
evidence. No separate privacy policy or historical-retention rule is added.
Revoking/disabling the Developer profile uses the existing shared authorization
and visibility rules: retained rows stay in SQLite but ordinary exports, IPC,
Computer Map and views exclude them unless historical visibility is explicitly
requested. The collection option is not a substitute for profile revocation.
