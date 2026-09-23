# StateMemory V2 — Upstream Source Map

Status: accepted source-selection policy
Baseline: core-stable `main` after Issue #8 consolidation `eb0a9522b2aecec7fff454efc75331c1003a25d7`; final Phase E verifier `PASS=61 FAIL=0 SKIP=0`
Rule: **adapt upstream state first and invent collectors only for missing historical relationships; keep the accepted Rust/V1 compatibility boundary intact.**

## 1. Purpose

StateMemory is the local observation/provenance history service for the computer. It should not become a competing package manager, file indexer, game launcher, container engine, model runtime, desktop settings service, or antivirus engine.

For every domain:

```text
upstream source of truth
        |
        v
thin StateMemory adapter
        |
        v
privacy / normalization / coverage
        |
        v
bounded current state + durable history
        |
        +----> human computer map
        |
        +----> TARS / local models
        |
        +----> BEAR read-only evidence
```

StateMemory owns **observation history and normalized relationships**. The upstream component owns its live operational state.

## 2. Adapter contract

Every upstream adapter should report:

- `source_id` — stable adapter/source identity;
- `source_kind` — API, D-Bus, documented database/config, metadata, filesystem observation, or fallback probe;
- `coverage` — healthy, degraded, unavailable;
- `observed_at`;
- bounded normalized facts;
- source-backed relationships;
- no arbitrary contents unless an explicit future profile permits a narrowly defined content type.

Rules:

1. absence is authoritative only when upstream coverage is healthy;
2. missing/degraded source access must preserve previous state;
3. credentials, tokens, browser history, chat contents, terminal transcripts, clipboard contents, unrestricted logs, and arbitrary document contents remain excluded;
4. StateMemory does not mutate upstream sources;
5. BEAR owns actions and approvals.

## 3. Desktop / everyday computer

### Prefer upstream

| Need | Preferred source |
| --- | --- |
| KDE file search/current locations | Baloo |
| File type and KDE metadata | KFileMetaData |
| Download/origin metadata when present | KFileMetaData/UserMetaData and safe xattrs |
| Recent documents | KRecentDocument / XDG recent-document data |
| Application launch metadata | Freedesktop Desktop Entry specification / KDE service metadata |
| Installed distro software | APT/dpkg package database and history |
| Flatpak applications | Flatpak metadata/CLI/API |
| User/system services | systemd D-Bus |
| Network devices/profiles/state | NetworkManager D-Bus/libnm |
| Battery/power devices | UPower D-Bus |
| Bluetooth devices/state | BlueZ D-Bus |
| Audio devices/profiles/routes | PipeWire/WirePlumber |
| Hardware add/remove identity | udev/sysfs |
| KDE session/config state | KDE/Qt APIs or bounded documented configuration, never broad home-directory scraping |

### StateMemory should add

- historical changes across those upstream sources;
- safe relationships such as app -> package -> executable;
- device/profile history without storing secrets;
- "what changed before Bluetooth/audio/display stopped working?";
- a human-readable Desktop map;
- source/coverage explanation when a fact is unknown.

## 4. Artifact provenance

### Prefer upstream

| Need | Preferred source |
| --- | --- |
| Find a file now | Baloo |
| MIME/type/basic metadata | KFileMetaData |
| Origin URL when preserved | KFileMetaData/UserMetaData safe origin metadata |
| Recently opened/saved files | KDE/XDG recent-document data |
| Archive metadata | existing MIME/archive tooling; do not build an archive parser unless needed |
| Current filesystem facts | filesystem metadata |

### StateMemory should add

A very small opt-in history layer for selected user-facing locations:

- Downloads;
- Desktop;
- explicitly selected Pictures/media folders;
- explicitly selected mod/game staging folders;
- explicitly selected import/project folders.

Custom observation is justified only for relationships upstream indexes usually do not preserve:

- first observed location;
- rename/move chain;
- current-vs-previous location;
- safe origin correlation;
- archive/installer relationship when deterministically available;
- deletion/disappearance with coverage qualification.

Do **not** build a second full-home file index.

## 5. Gaming

### Prefer upstream

| Need | Preferred source |
| --- | --- |
| Steam library/install facts | Steam local library/app metadata |
| Windows-game compatibility | Steam/Proton compatibility metadata and installed compatibility tools |
| Local/custom Proton builds | Steam compatibility tools plus Proton's documented local layout |
| Lutris library/install/runner facts | Lutris local database and documented game/runner configs |
| Heroic/Epic/GOG install facts | Heroic/Legendary local configuration and metadata |
| Wine/Proton prefixes | launcher-owned prefix metadata/layout, not blind recursive inspection |
| Controllers/input devices | udev + SDL/desktop input sources where appropriate |
| GPU/runtime state | Core GPU collector + launcher/runtime source |
| Game performance tools | upstream GameMode/MangoHud/etc. state when installed |
| Mod Organizer 2 | MO2 instance/profile/config state or Linux integration project's documented layout |
| Other mod managers | manager-owned metadata first |

### StateMemory should add

- game -> launcher -> install -> compatibility runtime relationships;
- game -> prefix relationships;
- game -> controller/GPU/runtime context;
- game -> mod manager -> instance/profile relationships;
- mod/archive provenance where safe;
- known-good gaming checkpoints;
- historical "what changed before this game stopped launching?";
- save/config **location metadata**, not save-file contents by default.

StateMemory should not become a game launcher or mod manager.

## 6. Development

### Prefer upstream

| Need | Preferred source |
| --- | --- |
| Git state | Git |
| Python runtime management | uv / pyenv / system Python metadata |
| Python project envs | venv metadata such as `pyvenv.cfg` plus runtime-manager state |
| Node versions | nvm/fnm/Volta/mise metadata when installed |
| Rust toolchains | rustup |
| General tool versions on PATH | bounded executable/runtime probes as fallback |
| Containers | Docker Engine API / Podman API |
| Dev containers | Development Containers specification/project metadata |
| Project descriptors | bounded allowlisted manifests/lockfiles |
| Build/test outcomes | explicit tool/CI/user observations, never inferred from arbitrary logs |

### StateMemory should add

- project -> runtime/toolchain relationships;
- project -> venv/container/devcontainer relationships;
- project history and known-good checkpoints;
- safe descriptor fingerprints;
- cross-source historical correlation.

The existing Developer surface remains valid; deeper diagnostic refinement is paused until other profiles catch up.

## 7. Local AI / model runtimes

### Prefer upstream

| Need | Preferred source |
| --- | --- |
| Ollama models/runtime state | Ollama local API |
| llama.cpp served models/capabilities | llama.cpp server API |
| Hugging Face model cache | Hugging Face cache metadata/tools |
| GPU availability/use | vendor/system telemetry already exposed by Core/resource services |
| Containerized model services | Docker/Podman APIs |
| Model/tool interoperability | OpenAI-compatible local APIs or MCP-style adapters when appropriate |
| Cloud-provider configuration | provider/plugin metadata only; never persist API keys or secrets |

### StateMemory should add

- model -> runtime -> device relationships;
- installed/available model inventory;
- model size/format/context/capability metadata when directly reported;
- which local service currently owns a loaded model;
- bounded history of model/runtime changes;
- resource suitability facts for routing;
- no prompts, responses, conversations, hidden reasoning, API keys, tokens, or arbitrary model transcripts.

TARS/BJARKI may use this state to route work cheaply, but StateMemory remains observation-only.

## 8. Containers / safe software lab

### Prefer upstream

| Need | Preferred source |
| --- | --- |
| Containers/images/networks/volumes | Podman or Docker API |
| Rootless execution | rootless Podman where suitable |
| Desktop sandbox packaging | Flatpak metadata/portals where relevant |
| Lightweight isolation | audited BEAR-owned sandbox profiles using existing Linux primitives |
| Strong suspicious-software isolation | disposable VM/microVM layer chosen by BEAR, not StateMemory |

StateMemory records sandbox/container facts and history. BEAR owns creation, execution, permissions, and teardown.

## 9. Security

### Prefer upstream

- package/security-update metadata;
- ClamAV or another dedicated malware scanner when installed;
- YARA/YARA-X style rule engines when explicitly configured;
- systemd/service state;
- firewall/network-manager/firewall-tool state;
- package signatures and application provenance where available.

StateMemory may record bounded verdict metadata and source/version/timestamp. It must not present a language-model opinion as a malware verdict.

## 10. Phone / remote-device integration

### Prefer upstream

- KDE Connect for paired-device integration, notifications, file/link exchange and approved commands;
- Sunshine/Moonlight or comparable upstream streaming for remote desktop/game streaming;
- standard network/service discovery where appropriate.

StateMemory records safe device/service relationships and availability. It should not reimplement a remote-desktop protocol.

## 11. Optional human/model projections

Human and model-facing views may project the same normalized StateMemory facts. Computer Map is one experimental projection, not a required StateMemory ontology:

```text
Computer
├── Hardware
├── Desktop
│   ├── Applications
│   ├── Devices
│   ├── Audio
│   ├── Network
│   └── Power
├── Artifacts
│   ├── Downloads
│   ├── Recent
│   └── Provenance
├── Development
│   ├── Projects
│   ├── Runtimes
│   ├── Environments
│   └── Containers
├── Gaming
│   ├── Launchers
│   ├── Games
│   ├── Compatibility
│   └── Mods
├── AI
│   ├── Model runtimes
│   ├── Models
│   └── Resource fit
└── Security
    ├── Updates
    ├── Scanners
    └── Sandbox history
```

A human gets a visual graph/tree. TARS and local/cloud models get typed bounded records. There should not be a second AI-only inventory.

## 12. Build-vs-adapt decision gate

Before implementing a new collector, answer:

1. What upstream component already owns this state?
2. Does it expose an API, D-Bus interface, documented DB/config, or standardized metadata?
3. Can StateMemory read it without secrets or arbitrary contents?
4. Is current state enough, or is a historical relationship genuinely missing?
5. Can a thin adapter + StateMemory history solve the problem?
6. What coverage condition makes absence authoritative?
7. What does StateMemory intentionally refuse to store?

If these questions are unanswered, the collector is not ready to implement.

## 13. Immediate implementation order

The parity, Rust promotion, live reconciliation, Context/Toolchain integration, and semantic/model-facing projection foundations are complete.

Current order:

1. Issue #24 — add bounded Ollama Local-AI evidence as the first Phase F upstream adapter;
2. keep installed-model and running-model coverage/removal authority independent;
3. expose the durable result through the existing V2 snapshot and Computer Map AI domain, never a second inventory;
4. verify optional-source behavior on the real workstation: Ollama available => bounded evidence, Ollama absent => honest unavailable coverage with no whole-reconcile failure;
5. after Issue #24, choose the next adapter only from a demonstrated evidence gap (containers/dev environments are a likely candidate, not an automatic commitment);
6. deepen cross-domain historical correlation as trustworthy evidence domains accumulate.

The goal is not to make StateMemory collect more. The goal is to preserve a small provenance/history core and let it understand additional bounded facts by reusing what the computer already knows.
