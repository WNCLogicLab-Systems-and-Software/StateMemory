# Local AI / Ollama Evidence v1 Acceptance

Status date: 2026-09-23

## Acceptance identity

- PR: #25 — Add bounded Ollama Local AI evidence
- Branch: `feature/local-ai-ollama-evidence-v1`
- **Verified source SHA:** `6c8c4afd17660feb58fdefb937f9e7bcae3155fb`
- Canonical verifier artifact: `v2/verification/20260923T054953Z`
- Verifier result: `PASS=61 FAIL=0 SKIP=0`
- Classification at this source SHA: live-verified accepted implementation candidate

The verified source SHA above is the implementation that received compiler, repository-verifier, and real-workstation acceptance. Any later commit that only records this documentation is **documentation-only** and is not a new tested implementation SHA. Source acceptance carries forward only while the implementation-relevant tree remains byte-identical to the verified source SHA.

## Authority boundary

The accepted architecture is deliberately narrow:

- **Ollama** remains the live model/runtime authority.
- **StateMemory** only observes and persists bounded Local-AI evidence for provenance/history.
- **Computer Map** consumes durable StateMemory evidence; it does not query Ollama as a second live inventory authority.
- StateMemory does not control Ollama, load or unload models, run inference, orchestrate models, or become a prompt/conversation store.

No new daemon, database, evidence authority, or unrelated Phase F adapter was introduced.

## Verified workstation baseline

Real-host acceptance used:

- Ollama version: `0.32.14`
- production endpoint: `http://127.0.0.1:11434`
- listener: `127.0.0.1:11434`
- installed-model baseline: 8
- normal running-model baseline: 0

A temporary already-installed `qwen3:1.7b` model was loaded only to exercise running-model evidence, then explicitly unloaded. No model was installed or deleted for acceptance.

## Persisted allowlist and privacy result

Installed evidence was limited to bounded model identity and metadata such as digest, size, modification timestamp, format, family/families, parameter size, and quantization.

Running evidence additionally admitted bounded runtime metadata such as VRAM bytes, context length, and expiry timestamp.

Acceptance found no persisted forbidden keys or data for:

- prompts;
- responses;
- conversations;
- system prompts;
- templates or Modelfiles;
- credentials or secrets;
- API tokens/keys;
- authorization headers;
- arbitrary HTTP/request/response fields;
- filesystem model paths.

A real dry-run projected all 8 installed models while remaining non-persistent. A real persistence run stored 8 installed records, activated the V2 `ai` profile, and left V1 unchanged.

## V1 isolation and V2 projection

Local-AI acceptance repeatedly observed equal V1 revision before/after the Local-AI operation. The accepted adapter is V2-only.

The current V2 snapshot advertised the `ai` profile alongside existing profiles when Local-AI coverage/evidence existed.

Computer Map read persisted `ai-ollama-*` records from StateMemory. During a deliberate Ollama outage, Computer Map continued to expose the previously persisted 8 installed records while correctly reflecting unavailable Ollama coverage.

## Optional-source retention and independent authority

The following real-host/fault-injection cases passed:

- both Ollama endpoints unavailable: prior 8 installed records retained, `removals=0`, unrelated reconciliation adapters remained healthy;
- running endpoint unavailable after a valid running record existed: prior running state retained;
- healthy-empty running endpoint after model unload: exactly the stale running record was removed;
- malformed installed response with healthy-empty running response: installed coverage became `degraded` with `ollama-response-contract-invalid`, prior 8 installed records were retained, and the stale running record was independently removed;
- healthy-empty installed response with unavailable running response on a disposable database: installed source independently removed its 8 stale installed records.

Unavailable or degraded optional sources therefore do not destructively remove prior valid state, while healthy endpoint observations retain their own independent removal authority.

## Transport verification

The accepted production transport is fixed loopback-only and was verified with:

- curl `--disable` as argument #1 so user curl configuration is ignored;
- `--noproxy '*'`;
- HTTP/HTTPS/ALL proxy environment suppression;
- 1-second connect timeout;
- 2-second total timeout;
- 1 MiB response bound;
- 512-model bound.

A hostile temporary `.curlrc` attempted to inject an additional local transfer; injected request count remained 0. Bogus proxy variables did not divert collection from the real loopback Ollama endpoint.

## Bound enforcement

Fault-injection acceptance demonstrated:

- 513 returned models => installed coverage `degraded`, reason `ollama-model-count-limit`, prior valid installed state retained;
- response larger than 1 MiB => installed coverage `unavailable`, reason `ollama-response-too-large`, prior valid installed state retained.

These failures remained optional-source failures and did not collapse unrelated StateMemory reconciliation.

## Final workstation state

Acceptance ended with:

- Ollama system service restored and `active`;
- listener restored on `127.0.0.1:11434`;
- all original 8 models still installed;
- no model left running;
- repository worktree clean at the verified source SHA before documentation promotion.

## Promotion rule

This document records accepted evidence; it does not itself extend the tested implementation.

No additional Phase F evidence adapter is authorized by this acceptance. A future evidence domain still requires a concrete historical or diagnostic need and its own bounded acceptance.
