# StateMemory V2 — Shadow and Promotion Runbook

Status: stable Python V1 parity is locally verified at `359d80b` with
`PASS=49 FAIL=0 SKIP=0`.

Python V1 remains the active authority until real-machine shadow evidence is
reviewed and promotion is explicitly approved.

This runbook does **not** define a mandatory run count or soak duration. Those
acceptance criteria are deliberately supplied by the human operator.

## 1. Build the Rust binary

From the repository root:

```bash
cargo build --manifest-path v2/Cargo.toml --locked
```

The expected binary is:

```text
v2/target/debug/statememoryd
```

## 2. Run one isolated comparison

```bash
python3 v2/tools/shadow_compare.py \
  --v2-binary v2/target/debug/statememoryd \
  --projects-root ~/Projects \
  --config ~/.config/logiclab/statememory/config.json \
  --workspace ~/statememory-shadow/single
```

The comparison gives Python V1 and Rust V2 separate databases and Generated
trees. It compares:

- `current-v1.json`;
- every generated Markdown path;
- every generated Markdown file's exact bytes.

A mismatch report exposes relative paths, hashes, and the first differing line.
It does not print generated note contents.

## 3. Accumulate repeated real-machine evidence

`shadow_campaign.py` repeats the isolated comparison and records:

- one directory per run;
- the complete comparison report for each run;
- append-only `campaign.jsonl`;
- cumulative `summary.json`.

Example only — two hours sampled every ten minutes:

```bash
python3 v2/tools/shadow_campaign.py \
  --v2-binary v2/target/debug/statememoryd \
  --projects-root ~/Projects \
  --config ~/.config/logiclab/statememory/config.json \
  --workspace ~/statememory-shadow/campaign-001 \
  --runs 13 \
  --interval-seconds 600
```

Example only — approximately one day sampled hourly:

```bash
python3 v2/tools/shadow_campaign.py \
  --v2-binary v2/target/debug/statememoryd \
  --projects-root ~/Projects \
  --config ~/.config/logiclab/statememory/config.json \
  --workspace ~/statememory-shadow/campaign-001 \
  --runs 25 \
  --interval-seconds 3600
```

These are examples, not StateMemory policy.

If a long campaign is interrupted after at least one completed run, continue the
same append-only ledger with `--resume` and a new count of additional runs:

```bash
python3 v2/tools/shadow_campaign.py \
  --v2-binary v2/target/debug/statememoryd \
  --projects-root ~/Projects \
  --config ~/.config/logiclab/statememory/config.json \
  --workspace ~/statememory-shadow/campaign-001 \
  --runs 6 \
  --interval-seconds 600 \
  --resume
```

Without `--resume`, a workspace that already contains campaign evidence is
rejected rather than overwritten or appended ambiguously.

The campaign does not stop or modify the active Python service.

## 4. Evaluate explicit acceptance criteria

Use the criteria chosen for that campaign.

Example only:

```bash
python3 v2/tools/shadow_readiness.py \
  --campaign-workspace ~/statememory-shadow/campaign-001 \
  --min-runs 25 \
  --min-span-seconds 86400
```

Readiness requires all of the following:

- the requested minimum run count;
- the requested minimum observed span;
- every completed comparison equal;
- zero mismatch runs;
- zero error runs;
- an uninterrupted campaign.

The tool reports `ready: true|false`; it does not promote anything.

## 5. Run read-only promotion preflight

After a campaign meets the chosen criteria:

```bash
python3 v2/tools/promotion_preflight.py \
  --v2-binary v2/target/debug/statememoryd \
  --campaign-workspace ~/statememory-shadow/campaign-001 \
  --min-runs 25 \
  --min-span-seconds 86400 \
  --evidence-out ~/statememory-shadow/campaign-001/promotion-preflight.json
```

The preflight checks:

- shadow readiness;
- Rust binary availability/executability;
- current StateMemory database and `current-v1.json`;
- exact hashes of the three current user unit files for rollback;
- current user-systemd state through read-only queries;
- Rust systemd generation in `--dry-run` mode.

The preflight does **not** invoke:

- `enable`;
- `disable`;
- `start`;
- `stop`;
- `restart`;
- `daemon-reload`;
- `mask` or `unmask`.

## 6. Prepare a promotion/rollback bundle

A passing preflight can be converted into a preparation-only bundle:

```bash
python3 v2/tools/promotion_bundle.py \
  --v2-binary v2/target/debug/statememoryd \
  --campaign-workspace ~/statememory-shadow/campaign-001 \
  --min-runs 25 \
  --min-span-seconds 86400 \
  --output-dir ~/statememory-shadow/promotion-bundle-001
```

The bundle contains:

```text
preflight.json
manifest.json
README.txt
proposed/
  systemd/user/
rollback/
  systemd/user/
  state/statememory.db
  state/export/current-v1.json
ACTIVATION_PLAN.sh
ROLLBACK_PLAN.sh
```

The SQLite backup uses SQLite's backup API rather than copying a live database
file byte-for-byte.

The current live unit files are copied exactly into the rollback bundle. The
proposed Rust units are rendered into the bundle, **not** into
`~/.config/systemd/user`.

Creating the bundle does not activate Rust V2.

## 7. Human review before promotion

Before any service switch:

1. review `summary.json` and any individual comparison reports;
2. review `promotion-preflight.json`;
3. verify `manifest.json` hashes;
4. inspect all proposed Rust unit files;
5. inspect `ACTIVATION_PLAN.sh`;
6. inspect `ROLLBACK_PLAN.sh`;
7. keep the rollback bundle available locally.

Only then should activation be explicitly approved and performed.

## 8. Promotion boundary

Promotion is an operational decision, not an automatic StateMemory action.

Until activation is explicitly approved:

```text
Python V1 = active service authority
Rust V2   = isolated comparison candidate
```

After promotion, V1 remains recoverable through the captured rollback units and
durable-state backup until V2 operation is accepted.


## Accepted real-machine shadow evidence — September 21, 2026

Campaign `campaign-002` completed with:

- 13 completed runs
- 13 equal runs
- 0 mismatches
- 0 errors
- 7,552 seconds of observed span
- `interrupted=false`

This campaign is the accepted pre-promotion real-machine shadow evidence for the current Rust V2 candidate. Python V1 remains authoritative until explicit promotion.


## Promotion preflight accepted on September 21, 2026

The read-only preflight for accepted campaign `campaign-002` passed all checks:

- shadow readiness: passed
- current database and snapshot: present
- rollback unit hashes: available
- live unit directory: writable
- user-systemd state: readable
- Rust V2 binary: executable
- Rust systemd preview: safe
- mutation performed: false

Python V1 remained authoritative after this check.


## Promotion bundle hardening verified at `0af273a`

The hardened deployment boundary passed the complete local verifier with
`PASS=56 FAIL=0 SKIP=0`.

The promotion bundle now:

- stages the exact verified Rust binary;
- targets `~/.local/libexec/logiclab-statememory/statememoryd`;
- avoids live dependence on the repository `target/debug` path;
- stops the timer, scan service, and observer before replacement;
- verifies live rollback-unit hashes and staged artifact hashes before switching;
- preserves/restores or removes the prior deployment binary correctly on rollback.

The earlier `promotion-bundle-002` is superseded. Use a newly generated hardened bundle such as `promotion-bundle-003`.


## Live Rust V2 promotion — September 21, 2026

The guarded `promotion-bundle-003/ACTIVATION_PLAN.sh` was executed successfully.

Observed immediately after activation:

- `logiclab-statememory-observer.service` running Rust V2 from `~/.local/libexec/logiclab-statememory/statememoryd`;
- deployed binary SHA-256 `c1899c2b8b9b2ff1fea4e5ba30a5b3d3d11a1c7513824d3e52d3541dcc70e086`, matching the accepted shadow-tested binary;
- observer and scan units both reference the stable deployment path rather than the repository build tree;
- timer remained active and fired its first scheduled Rust scan shortly after activation;
- Python V1 units remain preserved in `promotion-bundle-003` for rollback.

Post-promotion acceptance remains pending confirmation that the scheduled scan completes successfully and the timer returns to its normal waiting state.


## Post-promotion operational acceptance

The first two live Rust V2 scans completed successfully after promotion:

- scan service returned `Result=success` and `ExecMainStatus=0`;
- timer returned to `active/waiting`;
- resident observer remained `active/running`;
- durable database and `current-v1.json` were updated.

One environment-parity follow-up remains before closing migration: live systemd scans reported 25 runtimes and 124 generated files, while the accepted interactive-shell shadow campaign reported 29 runtimes and 128 generated files. The matching four-count delta suggests PATH/runtime discovery differences between the user-systemd manager environment and the interactive shell. No rollback is indicated; identify the four runtime subjects and environment source before final closure.


## Migration accepted — Rust V2 live authority

The Python V1 to Rust V2 service migration is accepted.

Post-promotion evidence established:

- repeated live Rust scans completed with `Result=success` and exit status 0;
- the scan timer returned to `active/waiting`;
- the resident Rust observer remained `active/running`;
- the live database and `current-v1.json` continued updating;
- the deployed Rust binary matched the accepted shadow-tested SHA-256;
- live systemd units reference the stable user-local deployment binary.

The remaining runtime-count difference is not a Rust parity defect. The accepted
interactive-shell shadow environment exposed user toolchain directories that the
user-systemd manager PATH does not expose. Seven shell-only runtime identities
came from mise/user-local paths. Three live-only Rust path identities are
previously known executable-backed path states retained by StateMemory after they
leave the current service PATH. NVM active-on-PATH differences follow the same
environment boundary.

Do not hard-code volatile shell-manager version directories into the StateMemory
service unit merely to make service PATH equal an interactive shell. Treat
interactive/session toolchain observation as a separate post-migration feature.

At this point:

```text
Rust V2   = active StateMemory service authority
Python V1 = preserved rollback/reference implementation
```

Keep `promotion-bundle-003` available until the Rust live deployment has had a
reasonable operational acceptance period.


## Unified reconcile periodic-promotion gate — Issue #13

The Rust service is already promoted. This is a narrower scheduling/composition
promotion: decide whether the existing periodic user timer should call
`statememoryd reconcile` instead of `statememoryd scan`.

Do not reuse the original Python-to-Rust promotion as implicit approval. The
reconcile path has additional optional adapters and needs its own evidence.

### Non-mutating real-workstation check

After the repository verifier is green, run:

```bash
cd ~/Projects/logiclab-statememory
python3 v2/tools/reconcile_promotion_check.py
```

The tool:

- opens the live StateMemory database read-only and clones it with SQLite's
  online backup API into two isolated workspaces;
- runs `scan` and `reconcile` from the same database baseline and observation
  timestamp;
- writes generated output only inside the evidence workspace;
- requires exact `current-v1.json` compatibility between the two paths;
- compares the generated presentation trees;
- records each reconcile adapter's health and Context coverage;
- measures scan and reconcile elapsed time;
- reads current user-systemd state without changing it;
- copies the exact installed scan service unit into the evidence directory as a
  rollback artifact;
- verifies the exercised commands target only the isolated database copies.

The report is written under:

```text
v2/verification/reconcile-promotion-<UTC>/report.json
```

A successful report may set `safe_to_consider_cutover=true`. That wording is
deliberate: it is evidence for the human promotion decision, not permission to
change systemd.

### Review before cutover

Before changing the timer, review at least:

- `comparison.v1_snapshot_equal == true`;
- generated-tree equality or a fully explained intentional difference;
- all adapter statuses healthy;
- Context coverage honest for the machine's current BJARKI state;
- reconcile runtime comfortably below the periodic cadence;
- `rollback_scan_execstart` still points to `statememoryd scan`;
- the captured rollback unit hash/path;
- no live database/systemd mutation reported by the tool.

Only after those checks are accepted should a separate explicit step modify the
installed scan service to call `reconcile`. The observer service remains
unchanged.

### Rollback rule

The pre-cutover scan unit captured by the promotion check is the rollback target.
If post-cutover reconciliation fails operationally, restore that exact unit,
reload the user systemd manager, and return the existing timer to the known-good
`statememoryd scan` path. Do not change BJARKI, BEAR, or the resident observer
as part of this rollback.


### Accepted reconcile promotion evidence — September 22, 2026

The Issue #13 pre-cutover evidence is accepted:

```text
repository verifier: PASS=58 FAIL=0 SKIP=0
artifact: v2/verification/20260923T003926Z

promotion report:
v2/verification/reconcile-promotion-20260923T005020Z/report.json

safe_to_consider_cutover = true
scan_seconds = 45.076905
reconcile_seconds = 46.520912
reconcile_to_scan_ratio = 1.032
v1_snapshot_equal = true
generated_tree_equal = true
Context coverage = healthy
all six adapters = healthy
```

The scan and reconcile commands operated only on isolated SQLite copies. The
live database mtime changed during the comparison while the existing 15-minute
timer was still active; this is recorded as concurrent live-service activity,
not as mutation by the evidence tool.

### Prepare the reversible cutover bundle

PR #16 changes the repository-generated periodic service command to
`statememoryd reconcile` while keeping the existing unit/timer names stable.

After the PR #16 repository verifier passes, build the exact release binary and
prepare a bundle:

```bash
cd ~/Projects/logiclab-statememory

cargo build --manifest-path v2/Cargo.toml --release --locked

REPORT="$PWD/v2/verification/reconcile-promotion-20260923T005020Z/report.json"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
BUNDLE="$PWD/v2/verification/reconcile-cutover-$STAMP"

python3 v2/tools/reconcile_cutover_bundle.py \
  --candidate-binary v2/target/release/statememoryd \
  --promotion-report "$REPORT" \
  --output-dir "$BUNDLE"
```

Bundle preparation must show:

- current live `ExecStart` = `statememoryd scan`;
- proposed `ExecStart` = `statememoryd reconcile`;
- candidate release binary supports `reconcile`;
- current deployed binary captured for rollback;
- all three installed units captured for rollback;
- consistent SQLite backup captured;
- `activation_performed = false`.

Preparation does not change the live workstation.

### Explicit activation

Only after reviewing `manifest.json`:

```bash
"$BUNDLE/ACTIVATION_PLAN.sh"
```

The generated plan verifies the exact live and staged hashes before stopping
anything. It then stops the timer/oneshot/observer, installs the staged binary
and proposed units, reloads user systemd, starts the observer/timer, and runs one
explicit first reconciliation through the existing scan service unit name.

Do not delete the bundle after activation.

### Post-cutover acceptance

Accept the live cutover only when:

- installed scan-service `ExecStart` says `reconcile`;
- observer is active/running;
- timer is active/waiting;
- first oneshot reports `Result=success` and `ExecMainStatus=0`;
- `current-v1.json` remains valid;
- `current-v2.json` exists and exposes honest adapter coverage;
- a later timer-fired reconciliation also succeeds.

If these fail, run:

```bash
"$BUNDLE/ROLLBACK_PLAN.sh"
```

The rollback restores the exact prior deployed binary and unit files. It does
not automatically restore the database, because ordinary scheduling rollback
must not discard newer observation history. The bundle's SQLite backup remains
available for separately justified emergency recovery.


### Live reconcile promotion accepted — September 22, 2026

The guarded activation from `reconcile-cutover-20260923T011701Z` succeeded.

Accepted deployed binary:

```text
a8867ea5dd719dd252ef294706737dcbb6faa7601ea4ee6a51df78ce92250c2e
```

Accepted periodic command:

```text
ExecStart="/home/dad/.local/libexec/logiclab-statememory/statememoryd" reconcile
```

The activation-triggered first reconciliation returned:

```text
Result=success
ExecMainStatus=0
observer=active
timer=active
```

A later timer-triggered reconciliation independently proved normal scheduled
operation:

```text
timer LastTriggerUSec:      2026-09-22 21:25:44 EDT
service start:              2026-09-22 21:25:44 EDT
service exit:               2026-09-22 21:26:28 EDT
Result:                     success
ExecMainStatus:             0
timer state after run:      active/waiting
```

Both `current-v1.json` and `current-v2.json` were refreshed at 21:26:28 EDT.
The emitted reconciliation result was `overall_status=healthy`, with healthy
compatibility-v1, core-v2, developer-v2, toolchain-v2, context-v2, and
snapshot-v2 adapters.

The timer-fired pass also demonstrated stable/idempotent behavior: unchanged Core,
Developer, Toolchain, and Context observations produced no unnecessary
transitions while the bounded evidence rows remained available.

The rollback bundle remains preserved. Do not delete it during the immediate
post-promotion period. Normal scheduling rollback restores the exact prior
binary and unit files but does not automatically replace the database.

Rollback was not deliberately invoked against the healthy live deployment. Its
safety is accepted from exact hash-pinned rollback artifacts plus the isolated
repository verifier fixture. If future operational evidence requires a rollback,
use the preserved generated `ROLLBACK_PLAN.sh` rather than reconstructing one
by hand.

Issue #13 is complete. Future service-affecting changes must repeat the same
principle: repository verification plus explicit real-machine rollout and
rollback evidence.
