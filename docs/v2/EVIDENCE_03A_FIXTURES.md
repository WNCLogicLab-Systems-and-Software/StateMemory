# Assignment 03A-03D — Developer Preview evidence compatibility fixtures

Baseline: `de70df9e2586b77c78ae03ff5e716ad67ddaea8f` (owner-reported clean local commit). 03A-03C owner-run qualification: 63 PASS, 0 FAIL, 0 SKIP (`v2/verification/20261129T224506Z`); all five named CLI/policy tests passed; changed-file scanner reported zero findings.

This test-only slice adds `v2/tests/evidence_compatibility_03a.rs` to the ordinary locked Cargo integration test suite. All fixtures use isolated temporary directories and synthetic records, never production. No collector, export, schema, executable, or consumer implementation changes are included.

| Test | Required assertion |
| --- | --- |
| `evidence_compatibility_fixed_fixture_and_coverage_semantics` | Entire expected schema-1 value matches independently constructed fixture, via fixed-time storage/builder and actual CLI; unknown clocks, legacy labels, retained last success after failure, healthy empty and absent coverage remain distinct. |
| `evidence_compatibility_hidden_rows_do_not_change_complete_output` | Disabled, unresolved and conflicting-attribution malformed payloads do not change any ordinary evidence field at the same generation time. Actual CLI values match as well after normalizing only the generated clock. Database bytes preserved in the isolated fixture. |
| `evidence_compatibility_existing_snapshots_and_live_contracts` | Existing V1 and V2 snapshot builders and validators retain their schema-1 outputs before and after the query; the new evidence contract is not accepted as a V2 snapshot or vice versa. Legacy and current live validator fixtures retain their distinct identifier rules. |

Earlier raw-reader, protocol, CLI and freshness tests remain required: invalid/missing policy, scope expansion, revocation at final boundary, malformed visible input, legacy/missing DB refusal, output bounds, chronological ambiguity, dynamic-field freshness, consent and production isolation. Existing Python V1 parity and regression checks remain frozen and must pass the complete verifier. No new execution results are claimed for this slice until native qualification.

Limits: the compatibility fixtures exercise in-repository Rust consumers/validators, not an external BEAR client, every Python parser, or the Obsidian application. The live fixture validates protocol parsing, not reconnect behavior of a separate client. Existing verifier and 02D regressions cover their documented scopes; external consumer compatibility, owner visual acceptance, checkpoint provenance, residual ordinary metadata visibility, and representative performance remain separate qualification obligations. The synthetic query compares stable historical timestamps and normalizes only the generation timestamp; it does not promise equal output across actual clock or policy changes.

Exit: all three named tests pass, complete isolated verifier passes without relaxation, changed-file scanner passes, exact candidate is committed for subsequent 03A-04 work. No independent acceptance, release, production modification, or 03B authorization follows from this fixture slice alone.
