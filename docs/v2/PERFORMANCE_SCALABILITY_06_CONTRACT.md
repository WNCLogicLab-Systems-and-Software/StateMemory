# StateMemory V2 — Performance, Resource Usage & Scalability Contract (Assignment 06)

**Directive:** `SM06-ANTIGRAVITY-01`  
**Accepted Baseline:** `cda45ffdfbcab6b7be4b9e57900864c8ed34603f` (`tree: ac9cf812d21dff8e572e65c39dd55b16f7b4eeaa`, Assignment 05-C2)  
**Feature Freeze:** Maintained (zero dependency, SQLite schema, IPC wire-protocol, or unapproved feature changes)

---

## 1. Executive Summary

Assignment 06 evaluated whether StateMemory Developer Edition is lightweight, responsive, and operationally safe for everyday Linux development under strict offline, isolated-root qualification.

1. **Two confirmed bottlenecks (`06-B01`, `06-B02`) were identified on the untouched `cda45ff` release binary and fixed surgically without disturbing any protected interfaces or prior qualification receipts:**
   - **`06-B01` (Resident Daemon Idle Busy-Polling):** `LiveEventServer`, `BearProvenanceServer`, and `ControlServer` woke non-blocking socket listeners at `100–200 Hz` (`thread::sleep` `5 ms` / `10 ms`, plus continuous `config.json` stat/read polling), consuming **`1.2%`** idle CPU on Core-only and 100-project configurations. Replacing idle sleeps with OS `libc::poll(..., 100)` (`#[cfg(unix)]`, waking immediately on client connection while retaining `5 ms` active service only while live-stream subscribers are connected) reduced idle CPU to **`0.2%`** (`0.113%` nanosecond `schedstat`) on `core_only_default` and **`0.0%`** (`0.121%` `schedstat`) on `developer_100_projects`, with **`8.6–11.4 MiB` RSS** and **`8` open file descriptors**.
   - **`06-B02` (Base Project View Hub-Degree Cliff at Scale):** `render_project_base_views` in `v2/src/project_views.rs` (used when `projects.json` is absent or any repository probe is degraded) emitted an unbounded `[[Generated/Projects/Details/...]]` table and per-detail breadcrumbs even at `N = 1,000`, pushing `Generated/Systems/System Provenance` to **`1,013` edges** and breaching the approved **`300–500` edge** Obsidian graph degradation cliff. Bounding `total_projects > 30` base dashboards to `25` rows (plus a `High Project Volume` callout pointing to `Generated/Views/Projects.base`) and omitting redundant hub breadcrumbs on base detail notes while keeping `total_projects <= 30` byte-identical cut `envelope_1000_light` peak hub degree from **`1,013`** to **`64` edges** (`exceeds_graph_cliff_300: false`).
2. **Everyday Responsiveness & Stability Confirmed:** On real Git repositories under release optimization (`target-bench`), CLI read/query commands complete in **`3.3–11.7 ms`** at `N <= 300`, **`5.2–21.5 ms`** (plus **`36.1 ms`** full-vault verify and **`26.3 ms`** `VACUUM INTO` backup/restore) against a **`10,105`-event / `2.37 MiB`** database, and **`4.7–5.8 ms`** median for `project-checkpoint`. Over **`20` active incremental cycles** alongside a live `statememoryd observe` daemon, daemon RSS showed **`0 KB`** growth (`9,628 -> 9,628 KB`, peak `9,632 KB`), `0` leftover temp files, `0` FD leaks (`8` idle / `11–16` transient), clean `SIGTERM` exit (`0`), and safe recovery after `SIGKILL` and Developer privacy revocation.
3. **Host-Interactive Items Explicitly Deferred to Assignment 07:** Live host `systemctl --user` activation and timer execution, login-shell `PATH` resolution, interactive Obsidian rendering (`DP-17`), and `A05-L01` remain `NOT_RUN` under synthetic qualification and are scheduled for Assignment 07.

---

## 2. Benchmark Methodology & Environment

### Reproducible Execution

- **Suite Script:** `v2/tools/benchmark_assignment_06.py`
- **Isolation:** Executed through `v2/verification/06/run-isolated.py --target-dir target-bench` with disposable `HOME`, `XDG_*`, runtime directories, core-only fixture roots, `STATEMEMORY_DEV=1`, `STATEMEMORY_ISOLATED=1`, and offline `--locked` Cargo build (`rustc 1.97.1 (8bab26f4f 2026-07-14)` / `cargo 1.97.1`, `release` profile with `lto=thin`, `codegen-units=1`, `strip=debuginfo`).
- **Artifacts Recorded:**
  - Pre-fix untouched baseline (`cda45ff`, binary `8,121,816` bytes, SHA-256 `17d4f9b6d342dd398264f0c9d04ee51743baefd75b33609b5ea4d7418c6595c7`): `benchmark-raw-baseline.json`
  - Post-fix release candidate (binary `8,122,944` bytes, SHA-256 `ba1379eb655a6e528c211d3fec7b69d429eb4e7f95ff4875ba68731d1d5e8fe6`): `benchmark-raw-post-fix.json`

### Controlled Host Environment (Privacy-Sanitized)

| Parameter | Measured Environment |
| :--- | :--- |
| Operating System | Linux (`7.0.0-44-generic`, `x86_64`) |
| Processor | AMD Ryzen 5 8400F 6-Core Processor (`12` logical CPUs) |
| Physical Memory | `15,644.4 MiB` |
| Temporary Benchmark Filesystem | `tmpfs` (eliminates physical disk seek variance; real Git `exec` overhead still dominates repo scans) |
| Release Build Flags | `--locked --release` (`lto=thin`, `codegen-units=1`, `strip=debuginfo`) |

### Scenario Coverage

1. **Scale Matrix:** Real initialized Git repositories at `N = 10` (`small_10_git`), `N = 100` (`medium_100_git`), `N = 300` (`large_300_git`), plus stub project envelope at `N = 1,000` (`envelope_1000_light`): `vault-init` (`obsidian` and `--no-obsidian`), cold `reconcile`, `5x` warm no-change `reconcile`, `5x` warm single-repo incremental commit `reconcile`, `project-checkpoint`, and all core CLI queries (`status`, `project-diagnose`, `history`, `v2-history`, `computer-map`, `ai-context`, `doctor`, `vault-verify`, `backup`, `restore`).
2. **Long-History Database:** Seeded `10,105`-event SQLite store (`2,486,272 B`, including both `v1` events and attributed `v2_events` for `v2-history`) exercised across all read, reconcile, verify, backup, and restore operations.
3. **Degraded Collectors:** Hanging `git` wrapper triggering `bounded_process` `4s` process-group timeout and recovery, plus `200 KiB` noisy stdout wrapper exercising `64 KiB` bounded capture.
4. **Resident Daemon Idle Telemetry:** Live `statememoryd observe` measured over a settled `5.0s` idle window for both `core_only_default` (`0` projects) and `developer_100_projects` (`100` real Git repos): startup time, `/proc/<pid>/stat` CPU%, `/proc/<pid>/task/*/schedstat` CPU%, RSS median/HWM, thread count, open FD count, `SIGTERM` exit code, and `control.sock` lock release.
5. **Extended Operation (20 Active Cycles):** `20` sequential real-Git commits and `reconcile` runs concurrent with `statememoryd observe`, plus `SIGKILL` crash recovery (`reconcile` + `doctor`) and Developer privacy revocation (`config.json` update + immediate projection scrubbing).

---

## 3. Baseline vs. Post-Fix Measured Results

### 3.1 Scale Matrix — Initialization, Reconciliation & Graph Topology

| Scenario | Cold Reconcile (ms) Base -> Post | Warm No-Change Med (ms) Base -> Post | Warm No-Change Event / DB Delta | Warm Inc. Med (ms) Base -> Post | Peak RSS (KB) Base -> Post | DB Size (B) | Vault Nodes / Edges Base -> Post | Max Hub Degree Base -> Post | Exceeds 300 Cliff? Base -> Post |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `small_10_git` (10 real Git) | `375.6` -> `441.9` | `382.1` -> `365.7` | `0 / 0 / 0 B` | `374.5` -> `395.4` | `59,408` -> `59,496` | `143,360` | `32/208` -> `32/208` | `38` -> `38` | No -> **No** |
| `medium_100_git` (100 real Git) | `2,148.9` -> `2,316.2` | `2,061.4` -> `2,129.0` | `0 / 0 / 0 B` | `2,084.2` -> `2,166.0` | `59,652` -> `59,808` | `364,544` | `134/441` -> `134/441` | `64` -> `64` | No -> **No** |
| `large_300_git` (300 real Git) | `5,910.5` -> `6,026.9` | `5,770.3` -> `5,821.4` | `0 / 0 / 0 B` | `6,056.0` -> `5,990.2` | `59,664` -> `59,796` | `835,584` | `366/969` -> `366/969` | `64` -> `64` | No -> **No** |
| `envelope_1000_light` (1,000 stub) | `4,860.4` -> `4,790.6` | `4,173.8` -> `4,021.0` | `0 / 0 / 0 B` | — | `59,704` -> `59,848` | `2,166,784` -> `2,158,592` | `1,018/4,167` -> `1,018/193` | **`1,013`** -> **`64`** | **Yes** -> **No** |

- `vault-init` (`--obsidian` / `--no-obsidian`, post-fix): `4.721 / 5.263 ms` (`small`), `6.215 / 5.695 ms` (`medium`), `6.325 / 5.839 ms` (`large`), `5.791 / 5.446 ms` (`envelope`).
- `project-checkpoint` warm median (post-fix): `4.971 ms` (`small`), `4.816 ms` (`medium`), `4.725 ms` (`large`), `5.835 ms` (`envelope`).

### 3.2 Resident Daemon Idle Resource Usage (`statememoryd observe`, 5.0s Settled Window)

| Profile Configuration | Startup (ms) Base -> Post | `/proc/stat` Idle CPU Base -> Post | `schedstat` Idle CPU (Post) | Idle RSS Median / HWM (KB) Base -> Post | Threads / Open FDs | Clean Shutdown & Lock Release |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `core_only_default` (`0` projects) | `20.38` -> `20.41` | **`1.2%`** -> **`0.2%`** | **`0.113%`** | `8,652 / 8,652` -> `8,836 / 8,836` | `5` / `8` | Exit `0`, `lock_released: true` |
| `developer_100_projects` (`100` repos) | `5,567.98` -> `5,367.36` | **`1.2%`** -> **`0.0%`** | **`0.121%`** | `11,748 / 11,588` -> `11,660 / 11,660` | `5` / `8` | Exit `0`, `lock_released: true` |

### 3.3 Everyday User Commands — `large_300_git` & `long_history_10k_events` (`10,105` events, `2,486,272 B`)

| Command | `large_300_git` Cold / Warm Med / p95 (ms, Post) | `long_history_10k_events` Cold (ms) Base -> Post | `long_history_10k_events` Warm Med / p95 (ms) Base -> Post | `long_history` Warm RSS Med (KB, Post) |
| :--- | :---: | :---: | :---: | :---: |
| `status` | `3.54` / `3.44` / `3.86` | `3.99` -> `4.35` | `3.78 / 3.86` -> `3.79 / 3.90` | `7,152` |
| `project-diagnose` (text) | `8.78` / `8.90` / `9.18` | `17.10` -> `21.67` | `16.97 / 17.86` -> `21.45 / 21.90` | `9,252` |
| `project-diagnose` (json) | `9.02` / `8.69` / `9.10` | `17.15` -> `20.71` | `17.10 / 17.23` -> `21.11 / 21.50` | `9,396` |
| `history --events --limit 50` | `5.27` / `5.24` / `5.40` | `6.23` -> `7.23` | `5.93 / 6.48` -> `7.15 / 7.35` | `8,804` |
| `v2-history --events --limit 50` | `3.36` / `3.33` / `3.37` | `9.55` -> `15.36` | `9.54 / 9.91` -> `14.71 / 14.87` | `9,540` |
| `computer-map` | `11.72` / `11.21` / `11.66` | `5.21` -> `5.28` | `5.13 / 5.45` -> `5.26 / 5.54` | `8,060` |
| `ai-context` | `7.19` / `6.58` / `6.97` | `9.93` -> `12.50` | `9.81 / 9.85` -> `12.55 / 12.76` | `8,904` |
| `doctor` | `10.44` / `10.41` / `10.66` | `15.32` -> `15.40` | `15.19 / 15.20` -> `15.25 / 15.35` | `9,124` |
| `vault-verify` | `118.23` / `107.96` / `118.56` | `35.32` -> `35.39` | `35.70 / 37.16` -> `36.12 / 36.28` | `5,008` |
| `reconcile` (warm) | — | `1,427.03` -> `1,406.05` | `1,298.80 / 1,347.44` -> `1,349.71 / 1,479.13` | `59,640` |
| `backup` | `9.24` / `9.54` / `9.68` | `25.77` -> `26.50` | `27.74 / 27.96` -> `26.33 / 28.31` | `11,328` |
| `restore` | `9.66` / `9.25` / `10.00` | `26.69` -> `26.03` | `25.07 / 26.24` -> `26.31 / 26.84` | `11,100` |

*Note on `v2-history` long-history seeding:* In the post-fix benchmark run, `benchmark_long_history` updated its event fixture category/source to `'project'` / `'statememory-v2-developer'` so `v2-history` actively returned attributed rows (`14.71 ms` warm median) rather than scanning only empty unattributed buckets.

### 3.4 Degraded Collectors & Extended 20-Cycle Stability (Post-Fix)

- **Hanging Git (`hanging_git`):** `returncode=0`, wall `8,172.79 ms` (two bounded `4s` timeouts cleanly killing process groups via `killpg`), `peak_rss_kb=59,408 KB`, subsequent `status --coverage` exited `0` (`degraded` status cleanly preserved).
- **Noisy Git (`noisy_git`, `200 KiB` output):** `returncode=0`, wall `204.86 ms`, `peak_rss_kb=59,624 KB`, stdout/stderr strictly truncated at `64 KiB`, `status_ok=true`.
- **Extended 20-Cycle Concurrent Run (`statememoryd observe` + 20 Git Commits/Reconciles):**
  - `reconcile` wall time: min `348.91 ms`, median `381.16 ms`, p95 `419.55 ms`, max `435.51 ms`.
  - Daemon RSS: `9,628 KB` start -> `9,628 KB` end (`growth = 0 KB`, peak HWM `9,632 KB`; baseline was `9,588 -> 9,592 KB`).
  - Open FDs: `8` start, `8` idle between cycles, `11–16` transient during active commits, `11` on cycle 20 (`0` leak).
  - SQLite DB growth: `143,360 -> 163,840 B` (`+20 KiB` for `20` commit cycles, `wal_bytes = 0`).
  - Leftover temp files: `0` across all `20` cycles.
  - Clean shutdown & recovery: `daemon_clean_shutdown_exit = 0`; after `SIGKILL` interrupted write, recovery `reconcile` completed in `376.79 ms`, `doctor` in `9.65 ms` (`doctor_status: degraded`, `sqlite_integrity_ok: true`, orphan temp preserved safely).
  - Privacy revocation (`developer` removed): projection refresh completed in `24.48 ms` with `developer_hidden: true`.

---

## 4. Performance Acceptance Register (Approved vs. Recommended Thresholds)

| Criterion / Domain | Status | Previously Approved Limit | Assignment 06 Post-Fix Measurement | Disposition / Recommendation |
| :--- | :---: | :--- | :--- | :--- |
| Obsidian graph hub cliff | **APPROVED GATE** | `< 300` edges per node (`BENCHMARK_REPORT.md`) | Max `64` edges at `N=300` and `N=1,000` (was `1,013` before fix) | **PASS** (fixes `06-B02`) |
| Subprocess hang / output cap | **APPROVED GATE** | `4s` killpg timeout, `64 KiB` capture (`REQUIREMENTS_ACCEPTANCE_MATRIX.md` DP-10) | `hanging_git` `8,172.8 ms` (`rc=0`), `noisy_git` `204.9 ms` (`rc=0`) | **PASS** |
| SQLite lock wait bound | **APPROVED GATE** | `5s` busy timeout (`storage.rs`) | Clean concurrency across 20 daemon + CLI cycles (`wal_bytes=0`) | **PASS** |
| Scale operating tiers (stub / batch) | **APPROVED TIERS** | Tier 1 `N<=300` `<4s` stub; Tier 2 `300..1000` `4..12s`; Tier 3 `>1000` out-of-envelope | `envelope_1000_light` `4.79s` cold / `4.02s` warm; real-Git `300` repos `6.03s` cold (`~19ms/repo` `git` spawns) | **PASS** (real-Git `300` Tier 2 batch / `<=150` real-Git `<4s`) |
| Resident daemon idle CPU | **RECOMMENDED** | *No prior approved numeric threshold* | `0.2%` `/proc/stat` (`0.113%` schedstat) Core; `0.0%` (`0.121%` schedstat) Dev-100 | **PASS** against recommended `< 0.5%` idle CPU |
| Resident daemon RSS & leak growth | **RECOMMENDED** | *No prior approved numeric threshold* | `8.6 MiB` Core, `11.4 MiB` Dev-100; `0 KB` RSS growth across 20 cycles | **PASS** against recommended `< 32 MiB` idle RSS, `0` leak |
| One-shot `reconcile` peak RSS | **OBSERVED** | *Prior observed `~63 MB` stub* | `58.1–58.4 MiB` (`59,496–59,848 KB`) across `N=10..1,000` | **PASS** (`O(1)` memory vs `N`) |
| No-change idempotency | **RECOMMENDED** | Zero spurious events / DB bloat | `0` `v1_events`, `0` `v2_events`, `0 B` DB delta across all `4` scales | **PASS** |
| CLI query & `project-checkpoint` latency | **RECOMMENDED** | *Prior observed `~2–3ms` status* | `3.3–11.7 ms` (`N=300`), `3.8–21.9 ms` (`10k` events), `4.7–5.8 ms` checkpoint | **PASS** against recommended `< 50 ms` query / `< 100 ms` `backup`/`restore` |

*Recommendations submitted for Chief/Owner review do not represent retroactively invented pass/fail rules; only the previously documented Obsidian graph cliff, DP-10 subprocess bounds, SQLite busy timeout, and scale tiers carry prior formal approval.*

---

## 5. Confirmed Bottlenecks & Surgical Corrective Changes

1. **`06-B01` — Resident Socket Busy-Polling (`v2/src/control_server.rs`, `v2/src/bear_ingest.rs`, `v2/src/live_server.rs`)**
   - **Root Cause:** Three listener threads spun at `100 Hz` (`10 ms` sleep) and `200 Hz` (`5 ms` sleep + unconditional `config.json` stat/read in `LiveEventServer`), driving `409 Hz` wakeups (`22.4 ms` per `2s`, `1.2%` idle CPU).
   - **Surgical Fix:** Added `poll_listener(listener, 100)` using `libc::poll` (`POLLIN`) on Unix (fallback `thread::sleep` on non-Unix) so idle threads block in the kernel for `100 ms` intervals while still waking immediately on incoming socket connections; `LiveEventServer` only runs its `5 ms` service tick while subscribed clients exist.
   - **Verified Impact:** Release idle CPU fell from `1.2%` to `0.2%` (`0.113%` `schedstat`) Core-only and `0.0%` (`0.121%` `schedstat`) Developer-100 while preserving `< 1 ms` control-socket responsiveness and all live IPC / admission semantics.
2. **`06-B02` — Unbounded Base Project Dashboard Links (`v2/src/project_views.rs`)**
   - **Root Cause:** `base_dashboard_markdown` emitted all `N` `[[Generated/Projects/Details/...]]` links and `base_project_detail_markdown` linked every detail page back to `[[Generated/Systems/System Provenance|System Provenance]]` without the `> 30` project cap used by metadata-driven views.
   - **Surgical Fix:** For `total_projects > 30`, `base_dashboard_markdown` caps rendered table rows at `25` and adds a `High Project Volume` callout pointing to `[[Generated/Views/Projects.base|Projects.base]]`, while `base_project_detail_markdown` omits the per-project hub breadcrumb. Output for `total_projects <= 30` remains byte-identical.
   - **Verified Impact:** `envelope_1000_light` peak hub degree dropped from `1,013` edges to `64` edges (`exceeds_graph_cliff_300: false`), and total vault edges dropped from `4,167` to `193`.

---

## 6. Scaling & Resource-Growth Analysis

- **Scan Wall Time (Real Git vs. Metadata):** Real-Git cold `reconcile` scales linearly at `~19.3 ms` per repository (`0.44s` at `N=10`, `2.32s` at `N=100`, `6.03s` at `N=300`), dominated (~95%) by sequential per-repository `git` subprocess spawns (`rev-parse`, `status`, `log`, `remote`). Stub/non-Git scanning at `N=1,000` finishes in `4.79s` cold (`4.02s` warm).
- **Peak Memory (`VmRSS`):** One-shot `reconcile` stays flat at `58.1–58.4 MiB` from `N=10` to `N=1,000`. Resident `statememoryd observe` remains `8.6 MiB` (Core) to `11.4 MiB` (100 Git repos) with `0 KB` RSS growth across `20` continuous commit cycles.
- **SQLite Storage Growth:** `143 KiB` (`N=10`) -> `364 KiB` (`N=100`) -> `835 KiB` (`N=300`) -> `2.16 MiB` (`N=1,000`), roughly `~1.8–2.2 KiB` per project plus `~200 B` per historical event (`10,105` events = `2.37 MiB`). Warm no-change runs add `0 B`.

---

## 7. Recommended Linux Developer Workstation Requirements

| Tier | CPU | RAM (Available to StateMemory) | Free Disk (DB + Generated Vault) | Active Repository Envelope |
| :--- | :--- | :--- | :--- | :--- |
| **Minimum** | Dual-core x86_64 Linux | `>= 128 MiB` headroom (`~60 MiB` peak reconcile, `~9–12 MiB` resident) | `>= 50 MiB` (`~2–5 MiB` typical DB + vault) | Up to `150` active Git repos (`< 4s` full reconcile) |
| **Typical / Recommended** | 4+ core x86_64 Linux, NVMe/SSD | `>= 256 MiB` headroom | `>= 250 MiB` (history + backups) | `10–300` active Git repos (`< 6s` full reconcile, `0` Obsidian hub cliff up to `1,000` cataloged) |

Repos beyond `1,000` active directories should stay excluded via config or external archival directories per `BENCHMARK_REPORT.md` Tier 3.

---

## 8. Inherited & New Verification Summary and Assignment 07 Deferrals

- **New Native Performance Suite (`v2/tests/performance_scalability_06.rs`):** `c06_01`–`c06_06` verified RED (`4 passed; 2 failed` on untouched `cda45ff`, reproducing `06-B02` and `06-B01` at `1.46% > 0.5%`) and GREEN (`6 passed; 0 failed` post-fix).
- **Precommit & Exact-Commit Qualification:** `896` primary Rust executions (`890` inherited + `6` Assignment 06), `315` named regressions (`309 + 6`, including `33` DB lifecycle and `25` install/recovery controls), `156` Python tests + `5` subtests, `63/0/0` verifier gates, and `40/40` authorization campaign repetitions.
- **Deferred to Assignment 07 (`NOT_RUN` in Assignment 06):**
  1. Real host `systemctl --user` unit activation and timer execution.
  2. Login-shell `PATH` resolution verification.
  3. Live Obsidian visual/graph rendering and `DP-17` owner acceptance.
  4. **`A05-L01`** (atomic installation recovery boundary when binary publication succeeds immediately before directory sync failure).
