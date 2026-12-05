# StateMemory — 03C-03 CLI Presentation and Bounded Evidence Queries Contract

**Assignment:** 03C-03  
**Organization:** WNC LogicLab Systems Intelligence  
**Status:** Authoritative for opt-in standalone CLI formatting and bounded ordinary queries  
**Authority constraint:** Observation-only. Chronological evidence is reported without inferring causality. Default JSON contracts remain unchanged.

---

## 1. Opt-in Human-Readable Formatting (`--format json|text`)

### 1.1 Supported commands

`--format` (`json` default, or `text`) is supported across nine CLI inspection and workflow commands:

- `project-diagnose`
- `project-incidents`
- `doctor`
- `status`
- `computer-map`
- `inventory`
- `project-checkpoint`
- `history`
- `v2-history`

### 1.2 Equivalence, admission ordering, and terminal safety

1. **Default JSON preservation:** Omitting `--format` or passing `--format json` preserves the exact existing JSON output for every command.
2. **Admitted-first rendering:** `--format text` formats exclusively from the already-admitted `serde_json::Value` produced AFTER `authorize_ordinary_query` (or `admit_historical_query`) and `verify_current` (`finalize_ordinary_query_with_format`). Any authorization failure or TOCTOU consent revocation blocks both JSON and text publication.
3. **Terminal control neutralization (`sanitize_terminal_text`):** All untrusted strings rendered to text escape ASCII C0 (`0x00..=0x1F`), DEL (`0x7F`), C1 controls (`U+0080..=U+009F`), Unicode bidirectional controls (`U+061C`, `U+200E`, `U+200F`, `U+202A..=U+202E`, `U+2066..=U+2069`), and Unicode line/paragraph separators (`U+2028`, `U+2029`) as visible `\xNN` / `\u{XXXX}` placeholders. Embedded `\r`, `\n`, ESC, and BEL cannot forge terminal sequences or Markdown headings. Stored SQLite rows and JSON outputs remain untouched.
4. **Non-causal framing:** Diagnostic and timeline text reports explicitly state `causation: not-inferred` and, when no known-good checkpoint exists, explicitly report `no historical comparison available`. Diagnostic reports conclude with a non-causal `Suggested Next Inspections` section.

### 1.3 Privacy-screened synthetic examples (`--format text`)

Synthetic fixture (`alpha` project with Python descriptor and degraded `core-storage` coverage):

```text
# StateMemory Project Diagnosis: alpha
Authority: observation-only
Project: alpha
Checkpoint status: known_good
Historical comparison performed: yes
Chronological evidence only; causation: not-inferred
Known-good checkpoint: pcp-000000000000000000000000 at 2026-12-03T19:00:00.200000001-05:00 (source=tests_passed)
First failure/degradation: outcome=out-000000000000000000000000 status=failed at 2026-12-04T00:00:00.500000004Z (source=pytest)

Current Evidence:
  status: incomplete
  - [project] alpha @ 2026-12-04T00:00:00.100000000Z: ...

Coverage & Retained Evidence:
  - [v2] core-storage: status=degraded, reason=udev-partial, observed_at=2026-12-04T00:00:00.500000004Z

Timeline & Correlated Events (causation: not-inferred):
  - [v2#3] 2026-12-04T00:00:00.300000002+02:00 | core_state_changed | graphics:card0 | system-context

Suggested Next Inspections:
  - Run: statememoryd history --events --project alpha --include-global-context --format text
  - Run: statememoryd v2-history --events --project alpha --include-global-context --format text
  - Run: statememoryd status --coverage --format text
```

---

## 2. Bounded Ordinary History Timelines (`history --events` / `v2-history --events`)

### 2.1 CLI parameters and conflicts

- `--summary` and `--events` are mutually exclusive; one mode is required.
- `--events` accepts:
  - `--since <RFC3339>` and `--until <RFC3339>` (validated via `chronology::parse`, compared by exact instant via `sm_time(...)`; `since > until` is rejected).
  - `--limit <N>` (`1..=200`, default `50`).
  - `--project <NAME>` (exact project scoping before `LIMIT`).
  - `--include-global-context` (valid ONLY with `--project <NAME>`).
  - `--profile <LIST>` and `--format json|text`.
- Rejected conflicts:
  - `--events --include-historical-disabled` (must use `historical-inspect`).
  - `--summary` combined with `--since`, `--until`, `--limit`, `--project`, or `--include-global-context`.

### 2.2 Attribution, ordering, projection, and read-only guarantees

1. **Pre-decode attribution & consent filtering:** SQL queries require `attribution_status = 'resolved'`, `attribution_profile IN authorized_profiles`, and `attribution_profile = sm_v1_profile(...)` / `sm_v2_profile(...)` before projecting or parsing details, preventing malformed hidden rows from interfering with authorized queries.
2. **Exact chronological ordering:** Ordered by `sm_time(occurred_at) DESC, id DESC LIMIT limit + 1`. Mixed offsets and sub-second instants sort identically to RFC3339 instants.
3. **Dense scope-local IDs:** Event IDs resolve through `scoped_event_ordinals` (`reference_scope: "visible-profile-prefix"`).
4. **Allowlisted projection & byte cap:** Raw `before_state` / `after_state` payloads are never emitted. Serialized timeline responses are capped at `512 KiB` (`MAX_TIMELINE_BYTES`).
5. **Read-only missing-table safety:** Querying `v2-history --events` against a V1-only database without `v2_events` returns an empty timeline without modifying the SQLite file.

---

## 3. Bounded `computer-map` and `inventory` (`--domain`, `--limit`)

### 3.1 Parameters and defaults

- `--domain <LIST>` accepts comma-separated or repeated tokens from the six registered domains: `core`, `desktop`, `artifacts`, `development`, `gaming`, `ai`.
- `--limit <N>` accepts `1..=500`.
- When neither `--domain` nor `--limit` is passed, default unbounded JSON structure (except the global `8 MiB` safety cap) is preserved unchanged.

### 3.2 Domain narrowing, alignment, and nested bounds

1. **Pre-decode domain & profile exclusion:** Profile authorization and `--domain` filtering intersect BEFORE reading/decoding V1 state rows, BEAR provenance, or non-selected V2 profile records. Narrowing to an unauthorized domain yields empty `domains: {}`.
2. **Project-scoped alignment:** When `--limit` bounds `development.v1-project`, project-scoped sibling collections (`v1-project_environment`, `v1-runtime`, and `developer-*` project items) are filtered to the selected project subjects to avoid dangling references.
3. **Nested array bounds & partial summaries:** When bounded, nested arrays inside item `state` are capped at `64` entries (`MAX_RELATIONSHIP_REFS_PER_ITEM`) with `"relationships_truncated": true`. `ai.toolchain-summary` includes `"partial": true` when `--limit` is specified or any collection is truncated.
4. **Bounds metadata & byte cap:** Bounded responses include a root `"bounds"` object (`domains`, `limit`, `max_relationship_refs_per_item`, `truncated`, `truncated_collections`). Serialized outputs are verified against `8 MiB` (`MAX_COMPUTER_MAP_BYTES`).
