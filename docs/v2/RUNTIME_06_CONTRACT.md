# StateMemory03B-06 runtime and environment relationship contract

Protected accepted baseline40819cb4debc5ddb8bfb687ff3ef1b3222dbf6de,
treea8c4918b362b4d33a58ab34b3a2091326ebb36cb. Forwarded owner authority accepts
03B-05 with documented limitations and authorizes03B-06 only. Existing historical
records remain intact. This document describes local synthetic engineering,
not production, Chief or owner acceptance of this candidate.

## Existing capability audit and implementation

| Capability | Existing authority | Scoped correction/addition |
|---|---|---|
| PATH inventory | fixed RuntimeSpec list, bounded version probes and runtime_identity reconciliation | preserve all installed candidates, first candidate per executable active_on_path, canonical alias deduplication and inactive retention; carry failed path-probe status through manager merge; unify unique approved same-real-executable manager observations |
| nvm / Node and npm | versions/node inventory, existing Node/npm PATH specs | bounded256rawdirectory entries, confined directory/canonical executable targets; no new manager commands or npm dependency/script execution |
| uv / Python | existing configured uv installation inventory and PATH | same bounded/confinement checks; project venv may refer to already observed uv/base interpreter through approved metadata, without activating or executing project environment |
| rustup / Rust and Cargo | existing configured toolchain roots, fixed rustc/cargo --version | canonical containment checks for both executables, bounded root inventory; Rust/Cargo observations stay distinct where identity differs |
| project virtual environments | configured names under admitted projects | production periodic and targeted paths read fixed pyvenv.cfg only (64KiB cap), validate roots/directories, enumerate only python/python3 aliases, accept shared aliases only within already authorized projects root; no project interpreter execution |
| mise | existing bounded ls --json and optional local query with MISE_SAFE | no new command or language ecosystem; existing installed/configured/project evidence retained with existing partial-source authority |
| declared requirements / lockfiles | existing fixed descriptor family and same validated capture for hashing/parsing | exact full numeric release comparisons and opaque installation relationships on existing project-request state; all other requirement syntax explicit unsupported; descriptor and lockfile changes remain historical fingerprint evidence |
| consumers | six existing V2 toolchain state types and V1 runtime/project evidence | additive V2 runtime_ref and runtime_relationship fields, existing generic preview/inventory/evidence/ComputerMap/snapshot/history/live state, scoped manifest Markdown/JSON projection, unchanged checkpoint diagnostics |

No dedicated pip/pipx, new compiler, new manager, installer, solver, dependency,
schema, protocol version or checkpoint evidence architecture is added. Existing
mise/PATH evidence remains available for supported tools; dedicated pip/pipx
relationships are unsupported in this slice. No live owner environment inventory
is sampled for qualification.

## Installation, PATH and association semantics

V1 runtime_identity_key and runtime_subject remain canonical: kind, manager,
installation/real-executable anchor and project context, without version. Existing
accepted active_on_path semantics are preserved: first matching candidate per
executable name, not shell aliases/functions, project activation, an application
process runtime, or a newly introduced rank/selected-first wire field. Independent
installations remain distinct even with identical versions/display names. Inactive
PATH installations are retained if their prior executable still exists; PATH
reordering alone never proves uninstall. Canonical aliases are deduplicated, and
a unique already admitted same-real-path manager observation can supply its
existing identity without a parallel relationship. Ambiguous matches stay separate.

Opaque runtime-ref values domain-separate and hash the existing identity key.
Opaque environment-ref values hash the canonical admitted environment location,
so two projects can relate to one shared environment while preserving their
existing project-specific runtime identities. References disclose no new raw
path. They describe authorized scope/location, not permanent physical identity,
installation provenance authentication or continuity across movement/replacement.
No credential, UUID, serial or private registry value is an identity authority.

V2 reduced projections formerly hashed versions and collapsed identical roots.
New anchored subjects exclude version and include the existing runtime subject.
Existing current projection subjects are reused when an exact runtime_ref matches;
a unique legacy same-value current row may be bound once only when the incoming
association is also unique. Ambiguous legacy rows are never assigned guessed
continuity. Historical events/checkpoints/provenance are never rewritten. A V2
projection is not a second installation inventory authority.

For Python declarations, an observed matching project environment takes precedence
over this observer process's PATH candidate. Multiple plausible project environments
are ambiguous. Otherwise the relation is explicitly observed_process_path, not
proof the project/application selected or executed that runtime. Installed inactive
runtimes remain inventory, and do not establish project selection. Existing
project_selected fields remain legacy declaration/configuration evidence; the new
association and status explicitly separate observation from that declaration.

## Compatibility contract

Comparison uses the accepted structural_version normalizer, then accepts only
three unsigned numeric release components with no prerelease/build suffix,
leading-zero ambiguity or overflow. This is deliberately not a semver/PEP440 solver.

Supported declarations: bare full numeric selectors in .python-version,
rust-toolchain and rust-toolchain.toml; optional v prefix for Node selectors;
exact full numeric Node package.json engines (optional = or v); exact == numeric
pyproject.toml requires-python. Ranges, partials, aliases/channels, OR expressions,
prereleases, unsupported dialects and missing descriptor source are unsupported.
Known ordinary declaration text is bounded; private/unrecognized strings are
opaque in new project-request projections rather than published as arbitrary
configuration text. Original descriptor bytes and hashes remain canonical.

The runtime_relationship status is one of observed_compatible,
observed_incompatible, missing_required_runtime, runtime_unavailable,
declared_without_verified_runtime, ambiguous_association, unsupported_requirement.
An installed inventory alone cannot prove global absence. Missing required runtime
requires observed project environment evidence and missing fixed interpreter alias;
inaccessible/unknown sources remain unavailable. Independent unrelated Python
collector failure/disable does not suppress healthy Node PATH evidence. Every
comparison includes causation=not-inferred and its exact comparison basis.

## Admission, execution and source limits

Production periodic/targeted project environment acquisition never executes a
project interpreter, activation script, application module or project-defined
configuration. It uses bounded captured pyvenv.cfg bytes (no arbitrary values are
published), fixed interpreter metadata and, in periodic scan, already admitted
successful base-runtime observations. Targeted refresh has no new base probe
and conservatively leaves version unverified. Metadata-only version_basis is
explicit. Missing/unreadable/malformed metadata is partial; lack of a recognized
fixed alias is not permission to enumerate a bin directory or execute other files.

Shared environment links can resolve only within the already admitted projects
root. The resolved direct directory and bin directory must pass the existing
source_capture boundary; bin links and unauthorized external environment roots
are rejected. Aliases to the same canonical environment deduplicate per project.
No new root grant, recursive source/disk traversal or environment-value dump.
No dependency resolution/install, arbitrary manager hook or network operation.

Manager enumeration counts raw entries before filtering; overflow/error cannot
certify absence. Manager executable aliases must canonicalize within configured
root before existing bounded fixed version commands. Existing bounded process
limits and strictly local Git protections remain unchanged. Filesystem metadata
and executable checks are not a complete process/filesystem sandbox or atomic
multi-source observation; existing concurrent source/executable replacement limits
remain. Legacy unrooted library helper remains a confined fixed-probe compatibility
API; ordinary periodic and live targeted production dispatch use rooted metadata.

## Partial observation, clocks and hidden predecessors

Source reads for toolchain derivation filter Developer attribution before JSON or
coverage enum decoding. Hidden malformed states/coverage cannot supply versions,
associations, removal authority or event before_state. Current hidden V2 predecessor
replacement records a fresh authorized discovery with no hidden before payload.

Failed version probes preserve safe prior versions and old whole-row clocks;
probe/status-quality changes and newly learned versions do not fabricate config
changes. Known version/config changes still generate existing events. Unobserved
project associations during partial enumeration are explicitly marked metadata
unavailable without refreshing time. Independent observations remain useful.

Unavailable derived comparisons retain applicable same-reference observed values,
mark them retained/unverified, preserve nullable or prior last_verified_at and
never turn recovery/status-only updates into changes. Initial unavailable rows
keep null verified clocks in ordinary projections, not a legacy observed-time
fallback. Genuine known version/reference/requirement changes remain detectable.
Unsupported/ambiguous declarations are not silently solver-certified. No per-field
timestamps, migration, checkpoint mutation or hidden historical cleanup.

## Product integration and qualification tiers

Existing Developer preview, inventory and V2 evidence carry the enriched six
toolchain state types. Existing Computer Map, snapshots and history consume those
records; existing project diagnostics continue using V1 runtime/environment
changes and checkpoint hashes. No new diagnostic API, GUI or cross-assignment
failure/recovery narrative is introduced. Existing checkpoint code is unchanged;
new tests prove identity/hash preservation and descriptor-change comparison.

Systems/Runtime Relationships.md and Systems/runtime-relationships.json use the
same scoped V2 evidence/coverage/clocks via GeneratedSession only. Reconciliation
and policy visibility refresh publish them; Developer revocation prunes only
owned unchanged outputs, preserving historical SQLite and human modifications.
Their metrics are separate from accepted semantic compatibility metrics. Empty
inventory does not invent a page. No AI/BEAR/Obsidian/network dependency is needed.

Two original unit tests specifically assert legacy synthetic executable-probe
success/failure retention semantics. Every original assertion remains unchanged;
their setup explicitly scopes a cfg(test)-only thread-local fixture collector.
The fixture branch is absent in normal library/binary builds, is panic-restoring,
and introduces no production environment execution override. These tests qualify
legacy probe/persistence, not metadata-only production acquisition. Separate
production-dispatch marker regressions and rooted acquisition tests qualify the
no-project-script contract. Full counts disclose this evidence-tier distinction.
Frozen Python remains unchanged and is separately qualified.

Full precommit and exact-commit verifiers plus30original+5disabled+5malformed
isolated authorization repetitions are required;120only if shared authorization
semantics change. Shared consent/profile/config admission remains unchanged.
Privacy baseline23historical heuristics remains distinguished from new findings
and a clean screened archive. All failures/superseded runs retained.
Chief review/owner acceptance and all03B-07 work remain separately gated.


## CS01 corrective metadata validation contract

03B-06-C1 replaces nonempty-text admission with a small structural recognizer of
captured pyvenv.cfg bytes. The 64KiB confined single-capture boundary is unchanged.
Supported records are UTF-8 flat `key = value` lines. Blank lines and whole-line
`#`/`;` comments are ignored. Keys are nonempty ASCII letters/digits/hyphens/
underscores. Exactly one case-insensitive `home` assignment must have a nonempty
trimmed value. Values may contain spaces, Unicode and additional equals signs;
optional/extension fields may be absent or empty. No optional implementation,
version, version_info, uv, executable, command, prompt or site-packages field is
required. Their semantic contents are not evaluated or trusted. In particular,
metadata version declarations never substitute for separately admitted base facts.

Fixed collector failure categories are environment-metadata-empty (no assignments,
including whitespace/comment-only), environment-metadata-malformed (invalid UTF-8,
non-assignment content, invalid/empty keys, empty/duplicate home, ASCII control
bytes except tab/CR/LF), environment-metadata-unsupported (well-formed assignments
without home), and environment-metadata-unavailable (capture error, missing,
oversized or rejected linked source). Mixed attempts retain the first metadata
failure category; this is collector coverage, not a per-environment diagnostic.
Source bodies, arbitrary keys/values and paths from metadata are never published.

The minimum home declaration follows the Python packaging virtual-environment
specification: https://packaging.python.org/en/latest/specifications/virtual-environments/
CPython and uv emit this field; existing supported configurations and optional
omissions remain admitted. uv writer reference:
https://github.com/astral-sh/uv/blob/main/crates/uv-virtualenv/src/virtualenv.rs
This recognizes supported source structure, not authenticity, usable home paths,
activation, complete Python startup configuration or physical installation identity.
Home values are not followed/opened. Nested sections, multiline constructs and
other formats are unsupported; this is not a general configuration parser.

Rejected metadata produces no new environment row, remains incomplete and cannot
certify a runtime version or authoritatively missing interpreter. Existing scoped
retention marks previous associations unavailable without refreshing their old
whole-row clocks or removing evidence. Valid source with a missing fixed alias
still supplies the existing explicit missing-runtime observation. Successful
recovery restores verification without a configuration-change event. The existing
periodic and targeted production paths share this acquisition boundary and keep
their separate base-observation authority. No interpreter/configuration execution,
new schema/protocol/dependency, authorization behavior or03B-07 work is added.

The prior PATH tool-result exposure remains a disclosed engineering-process
incident. Its raw value must never be repeated or included in review artifacts.
