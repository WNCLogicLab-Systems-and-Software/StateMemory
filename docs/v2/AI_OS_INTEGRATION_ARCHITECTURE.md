# StateMemory AI OS Integration Architecture v1

Status: accepted core architecture with Phase F roadmap  
Date: 2026-09-23  
Primary StateMemory branch: `main`  
Live StateMemory implementation: Rust V2

## 1. Purpose

StateMemory is the durable observational evidence spine for the LogicLab/BJARKI AI OS.

It should answer questions such as:

- What changed on this computer?
- What project/workspace context was current when it changed?
- Which runtime/toolchain/application/system component was involved?
- Which BEAR-authorized action occurred?
- What was known-good before a failure and what changed before recovery?
- Which source supplied a fact, how current is it, and was coverage complete?

StateMemory must not become the authority that owns the facts it observes.

The governing rule is:

> **Upstream systems own live truth and actions. StateMemory owns bounded normalized observation history, coverage, and historical relationships.**

## 2. AI OS authority map

| System | Canonical responsibility | What StateMemory may consume | What StateMemory must not duplicate |
| --- | --- | --- | --- |
| Kubuntu / Linux / KDE / upstream services | operating-system and application live state | bounded read-only APIs, D-Bus, documented metadata, sysfs/procfs, package history | package manager, desktop services, audio/network stacks, file indexers |
| BJARKI Workstation / Context | current Activity, machine, project, workspace/profile context | validated public snapshot and bounded context transitions | project selection authority, Activity control, detector internals |
| BEAR / WorkbenchOS | capability, policy, approval, deterministic execution, containment, recovery | curated versioned provenance events only | grant state machine, cryptographic trust root, security ledger, sandbox authority |
| StateMemory | durable observations, provenance, coverage, historical correlation, rebuildable projections | n/a | execution or approval authority |
| Allied Memory | learned procedures, decisions, failures/fixes, durable human/AI operational knowledge | normal repository/project metadata and links | copying or interpreting Allied Memory contents as machine truth |
| TARS Desktop | voice/conversation/session UX, STT/TTS, browser bridge, routing | generic service/software health; future explicitly bounded runtime provenance if justified | prompts, responses, transcripts, audio, conversation memory |
| AIProgram | standalone project continuity/handoff artifacts and verification receipts | optional future read-only status/freshness metadata | continuity bundles, prompts, reports, or handoff contents |

This preserves the organization-wide Allied Memory engineering rule: **one authority per responsibility**.

## 3. StateMemory target shape

StateMemory should remain one small Rust service with one durable database and rebuildable projections.

```text
                    UPSTREAM AUTHORITIES
      ┌──────────────────┬──────────────────┬─────────────────┐
      │                  │                  │                 │
  Linux/KDE/apps      BJARKI Context      BEAR            Tool managers
      │                  │                  │                 │
      └──────────────┬───┴──────────────┬───┴─────────────────┘
                     │                  │
                     v                  v
                thin read-only adapters
                         │
                         v
               normalization + privacy
               source + coverage + time
                         │
                         v
               StateMemory durable store
               current state + event history
                         │
          ┌──────────────┼───────────────────┐
          │              │                   │
          v              v                   v
     current-v1      current-v2          read-only queries
   compatibility    expanded evidence     + correlation
          │              │                   │
          └──────────────┼───────────────────┘
                         v
               rebuildable projections
            Obsidian / Computer Map / UI
```

### Compatibility rule

`current-v1.json` remains the stable compatibility surface used by the accepted StateMemory ↔ BEAR integration until a separately versioned cross-repo migration is approved.

New AI-OS evidence belongs in the V2 namespace and `current-v2.json` unless it is an already frozen V1 wire contract.

Do not break V1 merely to make the internal model look cleaner.

## 4. Existing Rust work that should be integrated, not rebuilt

Rust StateMemory already contains substantially more than the promoted V1-compatible service currently schedules.

### Existing V1/live surface

- project and Git observation;
- PATH runtime observation;
- nvm, uv, rustup;
- project Python environments;
- project descriptor fingerprints;
- APT history reconstruction;
- BEAR provenance ingest;
- generated project/runtime/daily/setup/provenance views;
- resident inotify observation;
- current-v1 snapshot and live socket.

### Existing V2 Core collectors

- `core-os`
- `core-hardware`
- `core-storage`
- `core-graphics`
- `core-displays`
- `core-network`
- `core-power`
- `core-thermal`
- `core-usb`
- `core-filesystems`
- `core-pressure`
- `core-desktop-session`
- `core-audio`
- `core-input`
- `core-user-services`
- `core-system-services`

### Existing V2 Developer/diagnostic work

- `developer-descriptors`;
- V2 current snapshot;
- known-good project checkpoints;
- explicit build/test outcome observations;
- changed-since-known-good diagnostics;
- pre-failure windows;
- recovery correlation;
- project incident index;
- experimental Computer Map.

The V1/Core/Developer orchestration gap is closed by PR #10, manager-native session/toolchain context is integrated by PR #11, and Issue #13 promoted `statememoryd reconcile` to the live periodic composition path with explicit rollout/rollback evidence. `statememoryd scan` remains a compatibility/reference path rather than the scheduled default.

## 5. Evidence classes

StateMemory should use four retention behaviors rather than storing every observation the same way.

### 5.1 Durable identity/configuration state

Examples:

- OS/kernel identity;
- installed runtimes/toolchains;
- project descriptors;
- device identity/class;
- application/runtime installation relationships;
- BJARKI profile/project context changes.

Meaningful changes create history.

### 5.2 Volatile current metrics

Examples:

- thermal readings;
- battery percentage;
- pressure averages;
- transient utilization.

Update current state without creating high-frequency history unless a separately defined threshold/state transition is meaningful.

The existing Core V2 thermal/power/pressure coalescing is the model.

### 5.3 Curated external provenance

Examples:

- BEAR profile activation;
- capability approval/revocation;
- resource authority changes;
- successful application/game launch;
- future explicitly approved high-value BEAR audit projections.

These are append-only source events with strict per-event schemas and idempotency.

StateMemory must not mirror BEAR's entire internal security event journal. Phase 2.4 requester credentials, signed delegations, cryptographic trust-root material, containment internals, and security-ledger state remain BEAR-owned unless BEAR deliberately defines a bounded external provenance projection.

### 5.4 External owned artifacts

Examples:

- Allied Memory;
- AIProgram continuity artifacts;
- TARS conversation/runtime artifacts.

StateMemory should normally retain references, hashes, versions, health/freshness metadata, or ordinary project Git evidence only. It should not copy their human/AI content into the StateMemory database.

## 6. Cross-repo integration decisions

## 6.1 BEAR / WorkbenchOS

### Adopted

PR #9 merged the current frozen BEAR user-action contract into Rust StateMemory.

Current WorkbenchOS emits:

- `application.launch`
- `game.launch`

curated provenance events. Rust StateMemory now accepts these exact bounded schemas with frozen fixtures, privacy rejection, idempotency, conflict, persistence, and generated-view coverage.

The accepted fields remain:

```text
application.launch:
  application
  outcome
  authority

game.launch:
  game
  source
  app_id
  outcome
  authority
```

Executable paths, command lines, shell material, arbitrary args/environment, prompts, responses, stdout/stderr, and credentials remain forbidden.

### Task 4 `window.focus` provenance compatibility

The Task 4 compatibility contract extends only the StateMemory receive-side BEAR allowlist. It does not grant focus authority and does not by itself mean Task 4 is merged or deployed.

The accepted candidate wire shape is:

```text
event_type = window.focus
category   = user-action
subject    = details.application

details:
  application
  window_id
  outcome   = succeeded
  authority = explicit-user-request
```

`application` must be a bounded canonical application/desktop-file identity. `window_id` must be an exact lowercase KWin UUID in 36-character hyphenated form. There are no optional detail fields. Caption/title, PID, paths, command material, geometry, Activity/desktop metadata, original user text, prompts/responses/transcripts, environment values, and credentials remain outside the allowlist.

### Preserve the boundary

The Phase 2.4 authority/identity/containment work stays BEAR-owned.

StateMemory must not read BEAR's private trust root or reconstruct current authorization from historical provenance.

If a future BEAR security event needs long-term workstation history, BEAR should first expose a small curated external schema. StateMemory should never scrape the internal event journal as an integration shortcut.

## 6.2 BJARKI Context

BJARKI Context owns current Activity/machine/project/workspace truth.

StateMemory should add a Rust Context adapter with this rule:

```text
read + validate current-v1.json
        ↓
reduce to privacy-safe semantic projection
        ↓
compare with last durable projection
        ↓
persist meaningful transition/history
        ↓
connect/watch live.sock only to accelerate reconciliation
```

This design intentionally tolerates both the current main Context event stream and the frozen Stage-0 semantic-provenance branch. StateMemory need not depend on every producer event name.

Persist only bounded projections such as:

- recognized machine ID/status;
- Activity ID;
- portable profile ID;
- active project ID/source/confidence;
- detected project ID/confidence/ambiguity;
- Context health.

Do not persist:

- raw detector evidence;
- process CWDs;
- project roots copied from Context;
- window titles;
- terminal/browser content;
- raw hardware fingerprints;
- arbitrary workspace metadata.

StateMemory is a read-only consumer. It never connects to Context's control socket to select/clear projects.

### Issue #7 implementation note

The Rust adapter uses the public `current-v1.json` snapshot as the durable correctness source. This intentionally differs from the frozen donor Python stream consumer: current BJARKI main's `live.sock` broadcasts later events but does not send a baseline snapshot when a consumer connects.

Therefore:

- startup and reconnect correctness come from validating/reducing the current snapshot;
- producer `context_id` and `generated_at` are validation metadata, not durable semantic state;
- same semantic projection after a Context restart creates no fake history;
- unavailable/invalid Context updates coverage but never removes the last known projection;
- a future `live.sock` hook may only accelerate reconciliation by triggering a fresh snapshot read;
- `control.sock` remains completely outside StateMemory.

## 6.3 TARS Desktop

TARS remains a conversational/voice/session interface and is still completing its Rust cutover.

StateMemory should **not** add a dedicated TARS content collector now.

Forbidden by default:

- microphone audio;
- WAV files;
- STT transcripts;
- prompts;
- browser responses;
- chat URLs/content;
- TTS text;
- voice-template contents;
- bridge token.

Useful evidence can already come through generic system/service/project observations.

After TARS Rust promotion, a separate design may define tiny content-free events if troubleshooting justifies them, for example:

- runtime started/stopped;
- selected audio route class;
- AEC available/degraded;
- browser bridge available/degraded;
- wake subsystem health state.

Do not pre-build that protocol.

## 6.4 Allied Memory

Allied Memory owns learned operational knowledge. StateMemory owns machine observation history.

StateMemory may observe Allied Memory as an ordinary Git project and generated UI may link to it.

StateMemory must not automatically ingest, summarize, rank, or duplicate Allied Memory Markdown as machine evidence.

Allied Memory may consume StateMemory evidence when a verified machine fact becomes a reusable procedure or lesson; that direction remains explicit and governed.

## 6.5 AIProgram

AIProgram remains a standalone local-first continuity/handoff product.

No special StateMemory adapter is needed in the near term.

A future adapter is justified only if a concrete workflow needs bounded facts such as:

- latest continuity snapshot identifier;
- verification status;
- freshness/staleness;
- safe-to-continue boolean.

Do not ingest bundle contents, prompts, reports, task text, or verification output merely because files are available.

## 7. Session/toolchain observation — IMPLEMENTED

PR #11 / merge `78cf5f6` completed the first manager-native session/toolchain slice.

The post-promotion systemd-vs-shell PATH difference is a real observation problem, but shell startup state must not become daemon configuration.

Implemented source strategy:

- mise CLI/config JSON;
- nvm installation metadata;
- uv metadata;
- rustup;
- project-local environment metadata;
- later Docker/Podman APIs;
- Dev Container project metadata.

For mise specifically, StateMemory queries manager state directly with machine-readable `mise ls --json` / project-local `--local --json` under `MISE_SAFE=1`, rather than sourcing `.zshrc` or copying an interactive PATH into the service.

V2 also reuses existing V1 nvm, uv, rustup, project Python environment, descriptor-requirement, and PATH observations rather than rescanning the same sources.

Implemented concepts:

```text
installed tool
configured/requested tool
project-selected tool
active-on-observed-PATH tool
```

Those are not synonyms.

Removal authority is per evidence source/state type: degraded or intentionally disabled sources preserve prior evidence and do not authorize absence. The shared nvm/uv/rustup manager-installed class is prunable only when all three underlying manager collectors are authoritative.

Accepted evidence:
- branch-wide verifier: `PASS=57 FAIL=0 SKIP=0`;
- artifact: `v2/verification/20260922T042215Z`;
- isolated real-workstation reconcile: healthy across compatibility-v1, Core V2, Developer V2, Toolchain V2, and snapshot-v2;
- real toolchain evidence: 33 rows, including 2 mise manager rows under a deliberately stripped interactive PATH;
- at the time of the Toolchain V2 acceptance, live systemd still remained on `statememoryd scan`; Issue #13 later completed the separate `reconcile` promotion.

## 8. Periodic reconciliation architecture

PR #10 implemented the orchestration layer without adding another daemon, and Issue #13 later promoted it through an explicit rollback-capable real-workstation gate.

Current live periodic command:

```text
statememoryd reconcile
```

It runs independent adapter groups and persists coverage per group.

```text
reconcile
  ├── compatibility/V1 scan
  ├── Core V2 scan
  ├── Developer V2 scan
  ├── Toolchain adapters
  ├── BJARKI Context reconciliation
  └── future optional upstream adapters
```

Requirements:

- one adapter failing must not erase another adapter's state;
- degraded/unavailable sources preserve prior evidence;
- absence is authoritative only under healthy coverage;
- `current-v1.json` remains compatible;
- `current-v2.json` is rebuilt after V2 groups;
- one final summarized result describes each adapter's coverage;
- systemd continues to use one user timer and one resident observer;
- the live `scan` → `reconcile` promotion is complete; future service-affecting changes still require their own verified rollout/rollback evidence.

Resident/live adapters should be added only where they materially improve latency. Periodic reconciliation remains the backstop.

## 9. Profiles are projections, not authorities

Work, Development, Personal, Gaming, Education, and AI are useful ways to select adapters and present information, but they should not define duplicate storage schemas.

Example:

```text
Development view
  = projects
  + Git
  + toolchains
  + containers
  + BJARKI active project/profile
  + relevant BEAR provenance
  + system context

Gaming view
  = Steam/Lutris/Heroic
  + Proton/Wine
  + GPU/controller
  + BJARKI gaming profile
  + BEAR game.launch provenance
  + relevant system context
```

The underlying evidence remains source-owned and generic.

## 10. Upstream adapter roadmap after the core integration

Use the existing `UPSTREAM_SOURCE_MAP.md` as the source-selection policy.

Priority after the immediate integration work:

### Development

- mise;
- Docker/Podman API;
- Dev Container metadata;
- additional manager-native runtimes only when installed.

### Local AI

- Ollama local API;
- llama.cpp server metadata when used;
- Hugging Face cache metadata when useful;
- model -> runtime -> device relationships;
- no prompts/responses.

### Gaming

- Steam library/application metadata;
- installed Proton/compatibility tools;
- later Lutris/Heroic if installed;
- game -> launcher -> runtime relationships;
- controller/GPU relationships;
- no launching from StateMemory.

### Desktop/everyday

Refine dynamic adapters upstream-first where historical value exists:

- NetworkManager;
- PipeWire/WirePlumber;
- UPower;
- BlueZ;
- systemd;
- KDE/Baloo/KFileMetaData/KRecentDocument when a concrete use case exists.

Do not replace healthy existing Core identity collectors merely to chase architectural purity. Add richer upstream adapters when they supply facts the current collector cannot safely provide.

## 11. Historical correlation

The long-term value of StateMemory is not raw inventory. It is bounded cross-source time correlation.

Build on the existing project checkpoint/incident machinery to answer:

- what changed before this project failed?;
- what toolchain was selected?;
- which BJARKI project/profile was current?;
- did a BEAR-authorized action occur in the same bounded interval?;
- did an OS/runtime/device state change?;
- what changed before recovery?

Correlation output must remain:

- source-backed;
- temporal;
- non-causal unless causation is explicitly proven;
- composed of durable event references;
- free of AI-generated ranking presented as fact.

## 12. Presentation

Port the frozen semantic Obsidian donor after the underlying integrations are stable.

Useful generated semantics:

- StateMemory-owned YAML/frontmatter only;
- project/runtime/system/context/provenance types;
- safe project/category/status metadata;
- `StateMemory.base` for human exploration;
- no writes to human-owned notes;
- no `.obsidian/` mutation.

Computer Map remains a derived projection over the same normalized database. It should evolve only after evidence domains stabilize.

BJARKI/TARS/model-facing views should consume the same normalized facts rather than creating a second AI-only inventory.

## 13. Implementation phases

### Phase A — current contract repair — COMPLETE

Completed through PR #9 / merge `43883aa`.

- frozen BEAR `application.launch` and `game.launch` accepted in Rust;
- exact fixtures/privacy/idempotency/conflict/rendering tests ported;
- full local verifier passed;
- no service architecture or authority change.

### Phase B — unified reconciliation — COMPLETE AND LIVE

Completed through PR #10 / merge `29cf2aa`.

- `statememoryd reconcile` composes V1 compatibility + Core V2 + Developer V2;
- independent adapter coverage/failure boundaries preserved;
- V2 snapshot published once after adapter reconciliation;
- healthy-empty covered profiles remain represented in `profiles`;
- branch verifier passed `57/57`;
- isolated real-workstation reconciliation passed;
- the original implementation was intentionally kept off the live timer until a separate rollout gate.

Issue #13 later completed that gate. The normal periodic service now invokes `statememoryd reconcile`, with the historical `scan.service` unit name retained for compatibility.

### Phase C — session/toolchain context — COMPLETE

Completed through Issue #4 / PR #11 / merge `78cf5f6`.

- manager-native mise evidence implemented;
- `MISE_SAFE=1` enforced for manager queries;
- installed/configured/project-selected/PATH-active concepts kept distinct;
- existing V1 nvm/uv/rustup/project/PATH evidence reused;
- privacy-reduced V2 persistence excludes install/config/executable paths and arbitrary environment material;
- per-source removal authority prevents disabled/degraded collectors from manufacturing absence;
- full verifier passed 57/57;
- isolated real-workstation reconciliation passed with real mise discovery under system-only PATH;
- this phase was accepted before the later Issue #13 live `reconcile` promotion.

### Phase D — BJARKI Context history — COMPLETE

Completed through Issue #7 / PR #12.

- public Context snapshot validation/reduction is implemented;
- durable bounded Context projection/history is implemented;
- semantic changes create bounded transitions while producer restart IDs do not create fake history;
- missing Context reports unavailable coverage and retains prior evidence;
- malformed/private Context reports degraded coverage and retains prior evidence;
- StateMemory does not depend on Context control/live sockets for correctness;
- optional-source independence is covered by whole-reconciliation regression gates.

### Phase E — semantic presentation — COMPLETE

Completed through Issue #8 / PRs #19–#22.

- deterministic StateMemory-owned semantic frontmatter is implemented with foreign-frontmatter hardening;
- `StateMemory.base` and `AI OS Evidence.md` are rebuildable presentation over durable StateMemory evidence;
- Python V1 compatibility continues to compare legacy Markdown bodies exactly after stripping only exact owned semantic headers;
- the existing read-only Computer Map now provides the bounded model-facing AI domain rather than a second inventory;
- Context/Toolchain/BEAR relationships are derived from persisted StateMemory evidence without importing their authority;
- stale runtime semantic cleanup requires authoritative source coverage plus exact StateMemory runtime ownership;
- deleting semantic views and reconciling reconstructs them byte-identically from durable state;
- final Slice 4 workstation verifier: `PASS=61 FAIL=0 SKIP=0`, artifact `v2/verification/20260923T041814Z`.

### Phase F — additional upstream domains — ACTIVE

Add Development, AI, Gaming, Desktop, Artifact, Security, Phone/remote adapters one at a time only when each source contract, privacy boundary, and coverage semantics are explicit.

Current first slice: Issue #24, bounded Ollama Local-AI evidence. Ollama remains the live model/runtime source of truth; StateMemory reads only loopback installed/running metadata, persists an allowlisted V2 projection with independent endpoint coverage, and exposes that durable evidence through the existing Computer Map AI domain. No prompts/responses, model execution, or routing authority belong in StateMemory.

## 14. Immediate order

The migration/core-integration sequence through Phase E is complete.

The current work order is:

1. keep the accepted core architecture stable and avoid new authority/storage layers;
2. select the first Phase F upstream adapter only from a demonstrated evidence gap;
3. prefer high-value bounded domains such as Local AI runtime/model metadata or container/dev-environment metadata when they answer a real historical question;
4. broaden cross-domain historical diagnostics only after source coverage is explicit and trustworthy.

BEAR launch provenance, unified reconciliation, Toolchain V2, BJARKI Context V2, live periodic `reconcile`, semantic Obsidian/Base views, and the Computer Map AI projection are complete.

## 15. Explicit non-goals

StateMemory will not become:

- an AI agent;
- BEAR's security ledger;
- a second BJARKI Context daemon;
- a shell/session manager;
- an application/game launcher;
- a model router;
- TARS conversation memory;
- an Allied Memory clone;
- an AIProgram continuity store;
- a full-home file index;
- an antivirus engine;
- a package manager;
- a container engine;
- a remote desktop system;
- an authority for mutations.

The target is a **small, trustworthy, local historical evidence service that makes the rest of the AI OS understandable over time**.
