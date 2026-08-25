---
status_schema: 1
project: LogicLab StateMemory
repository: KurtusCobain/logiclab-statememory
lifecycle: active-development
system_role: durable-observational-provenance-and-history
default_branch: development
default_branch_head_observed: 59f2f06b742a890e0658d8d1f3ae72a001be25bf
legacy_master_head_observed: 02388273ee92d507f01471aebb2ccc9e028b12d6
integration_branch: integration/stage0-statememory-v1
integration_head_observed: 0321806270ef1f82c96512b9a0ecd40e5ea7b055
frozen_context_ingest_head: 0b22f6592587e9942ad5edb52c5a5bda71c5f6fe
frozen_obsidian_semantic_views_head: 2ec13873309b54f32db7d0b34e6267d358351582
current_milestone: StateMemory Stage 0 Integration
milestone_state: integration-candidate-awaiting-cross-repo-final-gate
active_pull_request: none
hosted_actions_state: included monthly account quota exhausted; prefer exact local verification
observed_at: 2026-08-24T21:04:00-04:00
---

# LogicLab StateMemory Project Status

This file is the compact project-status contract for humans, ChatGPT, Codex, Claude, repository audits, and other workers that need to determine **what StateMemory is doing right now** without confusing durable machine provenance with BEAR authority, BJARKI Context, Allied Memory, or generated Obsidian presentation.

It is a status summary, not an authority override. If this file conflicts with fresh Git history, frozen Stage-0 refs, approved integration plans, or fresh real-machine verification, treat this file as stale and update it.

## Current status

| Field | Current value |
| --- | --- |
| Project | **LogicLab StateMemory** |
| Lifecycle | Active development |
| Primary role | Local-first durable observational provenance/history and rebuildable organizational views |
| Default branch | `development` |
| Stable accepted baseline | StateMemory ↔ BEAR provenance integration v1 on `development` |
| Current integration branch | `integration/stage0-statememory-v1` |
| Stage-0 candidate head | `0321806270ef1f82c96512b9a0ecd40e5ea7b055` |
| Frozen Context ingest input | `0b22f6592587e9942ad5edb52c5a5bda71c5f6fe` |
| Frozen Obsidian semantic-view input | `2ec13873309b54f32db7d0b34e6267d358351582` |
| Open PRs | None at this snapshot |
| Current milestone | **StateMemory Stage 0 Integration** |
| Next repo task | Locate or produce the final exact-three-repository Stage-0 independent-verification and whole-machine acceptance evidence before any promotion |
| Hosted CI state | GitHub included Actions allowance exhausted; use exact local verification and conserve hosted runs |

## What StateMemory owns

StateMemory is the durable answer to questions such as:

```text
What was observed on this workstation?
What changed?
When was it observed?
Which project/runtime/environment state was present?
What provenance did BEAR emit after an authorized runtime action?
Can generated operational views be rebuilt from durable evidence?
```

It is **not** the answer to:

```text
What should the computer be allowed to do?         -> BEAR
What action should execute now?                    -> BEAR
What Activity/project is current right now?        -> BJARKI Context
What hard-won procedure did humans/AI learn?       -> Allied Memory
What Markdown page is the durable source of truth? -> none; generated views are presentation
```

Stable system boundary:

| System | Primary responsibility | Must not become |
| --- | --- | --- |
| **StateMemory** | Durable observed machine/project provenance and history | Capability/policy/action authority |
| **BEAR / WorkbenchOS** | Operational intent, capabilities, approvals, deterministic execution, runtime truth | A provenance database owned by StateMemory |
| **BJARKI Context** | Current Activity/machine/project/workspace context | Durable history authority or executor |
| **Allied Memory** | Reusable learned procedures, decisions, failures, fixes, operational knowledge | Live machine truth or executor |
| **Generated Obsidian views** | Human-readable projections of durable StateMemory data | Durable truth |

## Default branch — `development`

Observed `development` head before this status commit:

```text
59f2f06b742a890e0658d8d1f3ae72a001be25bf
Merge StateMemory ↔ BEAR provenance integration v1
```

This is the current stable development baseline and contains the accepted StateMemory ↔ BEAR v1 provenance integration.

The repository also still has a much older `master` branch at:

```text
02388273ee92d507f01471aebb2ccc9e028b12d6
feat: establish StateMemory database foundation
```

`master` is **not** the current development source of truth. Future audits and workers should use the repository's configured default branch, `development`, unless an explicit task says otherwise.

## Verified StateMemory ↔ BEAR v1 baseline

The merged v1 work and real-Kubuntu acceptance establish these boundaries and behaviors:

- StateMemory remains **observation-only**;
- BEAR remains operational/policy authority;
- StateMemory can provide bounded evidence to BEAR but cannot grant capabilities, resources, profiles, tools, or actions;
- BEAR can emit curated append-only provenance to StateMemory but cannot command StateMemory in v1;
- IPC is same-user local Unix-domain transport, not TCP/HTTP/LAN/cloud exposure;
- no root StateMemory daemon was introduced;
- persistent StateMemory paths were hardened for private ownership/modes and symlink safety;
- startup reconciliation preserves honest collector coverage;
- provenance delivery is idempotent and tolerates lost-ACK retry;
- StateMemory remains useful independently when BEAR is stopped or absent;
- the deeper periodic scan remains the reconciliation/backstop for live-observation gaps.

Recorded verification for the merged StateMemory feature candidate included:

```text
StateMemory full suite: 156 passed
subtests: 5 passed
git diff --check: clean
```

The real-Kubuntu cross-process acceptance also proved actual user-level systemd operation, local Unix sockets, restart independence, permissions, live Git observation, and bounded idle overhead.

Do not apply those exact historical test counts to a later Stage-0 commit unless that later commit is freshly verified.

## Durable data versus generated views

StateMemory persistent truth lives under the user-local state tree, including the SQLite database and bounded export snapshot.

Generated Obsidian pages are **disposable projections**. They can be deleted and rebuilt from StateMemory's durable evidence without deleting history.

StateMemory writes only inside the configured generated tree for generated presentation. Human-owned notes and `.obsidian/` are not an allowed general write surface.

The core rule is:

> **Database/evidence is durable; generated Markdown is rebuildable presentation.**

## Observation/privacy contract

StateMemory follows a **fingerprint, do not archive contents** model.

It may retain bounded structural evidence such as:

- project identity and Git state;
- runtime/tool identity and bounded versions;
- approved environment descriptors;
- descriptor filename/size/hash/project association;
- collector coverage/freshness state;
- typed allowlisted BEAR provenance;
- normalized BJARKI Context provenance in the Stage-0 path.

It must not become a transcript/archive system for:

```text
arbitrary source/document contents
dependency-lock contents
prompts or AI responses
full conversations
terminal transcripts
raw stdout/stderr streams
shell history
browser/clipboard/message history
credentials/API keys/tokens/cookies/private keys
authorization headers
unrestricted environment values
```

## Current Stage-0 integration branch

Observed Stage-0 head:

```text
0321806270ef1f82c96512b9a0ecd40e5ea7b055
feat: ingest Stage 0 BEAR user-action provenance
```

At this snapshot `integration/stage0-statememory-v1` is **38 commits ahead of `development`** and zero commits behind.

The Stage-0 branch combines two frozen inputs plus the narrow cross-contract seam required by the three-repository integration plan.

### W4 — Context Provenance Ingest

```text
branch: feature/context-provenance-ingest-v0.1
head:   0b22f6592587e9942ad5edb52c5a5bda71c5f6fe
```

Responsibilities include strict BJARKI Context protocol validation, ordering/security handling, durable ingestion/checkpoint behavior, and integration with StateMemory's observation model without granting Context action authority.

### W5 — Obsidian Semantic Views

```text
branch: feature/obsidian-semantic-views-v1
head:   2ec13873309b54f32db7d0b34e6267d358351582
```

Responsibilities include generated semantic StateMemory/Obsidian projections while preserving the rule that generated files are rebuildable views and human-owned notes remain outside StateMemory's generated-write boundary.

## Exact Stage-0 BEAR user-action seam

Stage-0 deliberately does **not** broaden StateMemory into a generic action log accepting arbitrary model/runtime payloads.

It adds exactly the frozen W1 user-action fixture classes required by the integration contract:

```text
application.launch
game.launch
```

Frozen fixture hashes:

```text
application.launch
70077c74f19da3d6cff058b051b80f86ad689a3d677a83aad76188aaa0123b03

game.launch
19431e87016e1967e01b7471b65b473909134e622d9b61f4e5c768f40b206736
```

For `game.launch`, the frozen field name is exactly:

```text
details.app_id
```

Do not silently rename it to `appid` or accept both forms.

The Stage-0 tests require strict per-event detail allowlists and reject executable/control material including:

```text
path
executable
command
cmdline
shell
args
env
prompt
response
model_generated_executable
unknown/unexpected detail fields
```

The integration test also preserves `(source, source_event_id)` idempotency/conflict semantics, persists the frozen user-action fixtures, keeps `app_id`, renders them into generated provenance views, and verifies human-owned notes and `.obsidian/` remain byte-for-byte untouched.

This is an evidence-ingestion contract, **not execution authority**.

## Context → StateMemory Stage-0 boundary

BJARKI Context remains the producer of current normalized context; StateMemory is the durable provenance/history consumer.

The direction is one-way for authority purposes:

```text
BJARKI Context observations
          |
          v
StateMemory validation / durable provenance
          |
          +--> generated views
          +--> bounded historical evidence
```

StateMemory cannot use that channel to command Context, switch Activities, choose projects for the user, or perform workstation actions.

Private Context checkpoint material must not leak into public evidence, generated Obsidian views, or model-facing context.

## Current Stage-0 acceptance state

Repository evidence confirms:

- the Stage-0 StateMemory integration candidate exists;
- W4/W5 frozen inputs are represented by the expected refs;
- the narrow BEAR user-action seam has dedicated integration tests;
- generated-view and human-note isolation is explicitly tested.

This audit did **not** find a later StateMemory artifact proving the full final cross-repository sequence required by the Stage-0 plan:

```text
freeze exact three integration HEADs
        |
        v
exact-head local repo gates
        |
        v
Context -> StateMemory contract
BEAR provenance -> StateMemory contract
StateMemory generated-view contract
        |
        v
independent immutable-manifest verification
        |
        v
whole-machine acceptance
```

Therefore current status is:

> **StateMemory Stage-0 integration candidate assembled; final cross-repository independent-verification / whole-machine acceptance gate not proven by evidence found in this repository.**

Absence of the final artifact is not evidence of failure. Keep the gate unresolved until the evidence is located or the acceptance is run.

## Current blockers / gates

Known gates at this snapshot:

- final Stage-0 exact-three-repository manifest/independent verification is not proven here;
- whole-machine Stage-0 acceptance is not proven here;
- Stage-0 must not broaden BEAR provenance beyond the exact approved event/field contract during final verification;
- StateMemory must remain observation/provenance authority only;
- generated Obsidian views must remain rebuildable and isolated from human-owned content;
- no integration branch should be promoted merely because repo-local unit tests pass;
- GitHub-hosted Actions are unavailable under the exhausted included account allowance, so exact local worktree verification is the correct current gate.

## Exact next StateMemory task

The next repository task is:

> **Locate or produce the final Stage-0 cross-repository verification evidence for exact StateMemory integration head `0321806270ef1f82c96512b9a0ecd40e5ea7b055`, then participate in the immutable three-repository manifest and whole-machine acceptance without adding new provenance classes or authority.**

Minimum checks:

1. confirm W4 `0b22f659...` and W5 `2ec1387...` remain frozen;
2. run the complete StateMemory suite at the exact integration head;
3. verify Context protocol/checkpoint/idempotency/security behavior;
4. verify exact frozen `application.launch` and `game.launch` fixture hashes;
5. verify strict rejection of executable/shell/args/env/prompt/response material;
6. verify `(source, source_event_id)` duplicate/conflict behavior;
7. verify generated provenance/semantic views rebuild without touching human-owned notes or `.obsidian/`;
8. exercise Context → StateMemory against the exact BJARKI Workstation integration candidate;
9. exercise BEAR provenance → StateMemory against the exact WorkbenchOS integration candidate;
10. record the exact three-repository manifest and run independent verification;
11. complete whole-machine acceptance;
12. only then make a promotion decision.

This task is verification/integration closure, **not new feature development**.

## Local verification while hosted Actions are exhausted

From a normal clone at `~/Projects/logiclab-statememory`:

```bash
cd ~/Projects/logiclab-statememory
PYTHONPATH=src python3 -m pytest -q
git diff --check
```

Use the repository's exact accepted runbooks/scripts where they prescribe a more specific gate. Do not substitute an old test count for a fresh run on a new commit.

Do not create or rerun GitHub Actions merely to obtain a green badge while the account's included Actions allowance is exhausted.

## Source precedence

When determining StateMemory truth, use this order:

1. **Fresh branch/commit state and exact frozen Stage-0 refs**;
2. **Approved cross-repository design/plan and real-Kubuntu acceptance evidence**;
3. **Fresh exact-head verification / immutable-manifest evidence**;
4. **`PROJECT_STATUS.md`** for continuity and audit routing;
5. **README and historical PR descriptions** for background.

Do not confuse the old `master` database-foundation branch with the configured `development` default branch.

## Update contract

Future workers should update this file when any of the following materially changes:

- `development` or Stage-0 integration head;
- frozen W4/W5 refs;
- accepted BEAR provenance event schema;
- exact three-repository manifest;
- independent-verification result;
- whole-machine acceptance result;
- promotion decision;
- authority/privacy/generated-view boundary;
- exact next task;
- GitHub Actions availability.

Before updating:

1. fetch current repository/branch state;
2. verify frozen refs rather than assuming them;
3. read the Stage-0 plan and relevant acceptance evidence;
4. separate observation, durable provenance, generated presentation, learned knowledge, and execution authority;
5. distinguish repo-local verification from cross-repository/whole-machine acceptance;
6. never record credentials, raw secrets, unrestricted user content, or private identity material.
