# Assignment 03A-C1 chronology contract

Status: owner-authorized corrective candidate; independent acceptance pending.
Protected baseline: `572b5fb75a666456df32094476fbe97d557484aa`, tree `553a8f81612d0b35685db6fa65a2e14c8210e339`.

## Shared comparison

`chronology::parse` uses the existing Chrono RFC3339 parser. `sm_time` maps a supported timestamp to a SQLite BLOB: sign-adjusted big-endian UTC seconds, a leap-second flag and a canonical numeric encoding of every fractional digit. Byte comparison preserves exact instant ordering; equal instants compare equal regardless of offset, fractional digit count or UTC suffix spelling. No floating-point arithmetic, SQLite date parsing, textual chronological comparison, timestamp rewrite, schema change or provenance hash change is used. The existing locked rusqlite dependency enables its scalar-functions feature; no dependency family or lockfile version changes.

Every fractional digit accepted by existing RFC3339 validation is retained, including fractions beyond nanoseconds and equivalent trailing zeros. Integral-minute window arithmetic preserves the full fraction. Malformed timestamps and non-text SQLite values have no comparison key; they are never silently rounded or truncated. Bounded temporal predicates exclude such values. Untimed history ordering places missing keys in SQLite's NULL group (first for ascending, last for descending), with row-ID ties; it does not infer an instant for them. Incidents reject malformed visible timestamps when deriving intervals. Hidden malformed values cannot cause key evaluation to fail, regardless of SQLite predicate evaluation order. This is a query policy, not a stored-data repair or migration. Chrono's existing leap-second representation and RFC3339 parsing range remain the supported domain.

## Query and tie contracts

- Latest checkpoint: greatest instant, then greatest checkpoint row ID. First after: strict instant greater-than, then least instant and least row ID. Existing developer attribution and checkpoint provenance qualification/validation remain required.
- Incident anchors and recovery checkpoints: ascending instant and checkpoint row ID. Failures: ascending instant and event row ID. Each interval is strictly after its anchor and strictly before recovery. Equal-time checkpoints form empty intervals until the final equal-time anchor. A failure exactly at an anchor or recovery is excluded from that interval. Incident display remains newest failure first, with descending failure ID ties.
- Diagnostic main timeline: strictly after the checkpoint, exact ascending order before each stream's limit. Pre-failure window: inclusive start and exclusive failure instant. Recovery interval: exclusive failure and recovery instants. Windows retain the most recent bounded evidence and return it in ascending order.
- Diagnostic ties: instant, stream (`v1` then `v2`), then stream-local row ID. SQL and merged ordering agree. Representation spelling never makes an equal-instant candidate appear before a failure. Output scope-local references retain their existing privacy rules.
- History lists: descending instant and descending row ID. Date lists and summaries: ascending instant and ascending row ID. Summary first/last retain the selected original stored strings. Date filtering continues to compare the first ten stored timestamp characters to the requested date: this is the record's stored local date, not the UTC date or the viewer's timezone. Sorting within that date uses absolute instants.
- Ordinary attribution filtering precedes payload decoding and limited selection. Modern rows require resolved stored attribution in the enabled scope. Legacy rows without attribution columns use the existing canonical V1/V2 classifier in SQL before decoding; no new inference or profile mapping is added. An explicit empty scope returns no ordinary rows.

## Boundedness and limitations

Diagnostic queries retain project/category/source/visibility predicates and SQL limits; checkpoints retain project/provenance scope and their limit. The application does not fetch unrestricted global history to sort it. Legacy limited history no longer decodes an unbounded stream while searching for visible records. Existing date lists, summaries and project incident derivation still inspect their requested visible/date/project scope as before; their historical cardinality is not newly capped.

Computed timestamp keys require SQLite to evaluate and sort eligible rows, and cannot reuse raw-text indexes for exact time ordering. Some existing queries already require table traversal; SQL result limits bound decoded/output rows, not every SQLite row visited. There is no new index, persisted timestamp key, schema migration, global history materialization or representative production-scale performance acceptance. Synthetic dense-interval correctness is qualified separately from large-history performance. No production installation, service, database, vault or backup is accessed. External consumer acceptance and owner acceptance remain pending; Assignment 03B stays gated.

## Qualification

`v2/tests/chronology_c1.rs` contains named native synthetic regressions for checkpoint precision, offset semantics, strict boundaries, reversed insertion, deterministic ties, incident recovery, dense interval limits, mixed-offset history, stored dates, legacy/modern hidden malformed records and unchanged database bytes/checkpoint evidence. The shared key also has a native unit regression. Exact commit/tree, inventories, hashes, individual test counts, full verification report and cumulative privacy scan are recorded in the accompanying local C1 qualification package. No independent findings are marked closed by this worker contract.
