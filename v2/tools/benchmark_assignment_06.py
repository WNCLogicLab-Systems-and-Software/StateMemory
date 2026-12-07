#!/usr/bin/env python3
"""
StateMemory Assignment 06 Reproducible Benchmark Harness (SM06-ANTIGRAVITY-01).

Measures baseline performance, CPU/RSS/disk consumption, scaling (small/medium/large/envelope),
long-history (10,000-event) query latencies, bounded degraded-collector behavior, resident daemon
idle footprint, and 20-cycle extended operation using strictly isolated disposable fixtures.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import platform
import re
import shutil
import signal
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

WORKSPACE_ROOT = Path(__file__).resolve().parents[2]


def find_binary(custom_bin: str | None) -> Path:
    if custom_bin:
        p = Path(custom_bin)
        if p.is_file() and os.access(p, os.X_OK):
            return p
        raise FileNotFoundError(f"Custom binary not executable: {p}")
    candidates = [
        WORKSPACE_ROOT / "v2/verification/06/target-bench/release/statememoryd",
        WORKSPACE_ROOT / "v2/target/release/statememoryd",
    ]
    for c in candidates:
        if c.is_file() and os.access(c, os.X_OK):
            return c
    raise FileNotFoundError(f"Could not locate release statememoryd in {candidates}")


def summarize(values: list[float]) -> dict:
    if not values:
        return {"n": 0, "min": 0.0, "median": 0.0, "p95": 0.0, "max": 0.0, "mean": 0.0}
    ordered = sorted(values)
    idx_95 = min(len(ordered) - 1, max(0, math.ceil(0.95 * len(ordered)) - 1))
    return {
        "n": len(ordered),
        "min": round(ordered[0], 3),
        "median": round(statistics.median(ordered), 3),
        "p95": round(ordered[idx_95], 3),
        "max": round(ordered[-1], 3),
        "mean": round(statistics.mean(ordered), 3),
    }


def make_isolated_env(root: Path, core_fixture_root: Path | None = None) -> dict[str, str]:
    home = root / "home"
    home.mkdir(parents=True, exist_ok=True)
    for d in ["xdg-config", "xdg-data", "xdg-state", "xdg-runtime"]:
        p = root / d
        p.mkdir(parents=True, exist_ok=True)
        if d == "xdg-runtime":
            os.chmod(p, 0o700)

    if core_fixture_root is None:
        core_fixture_root = root / "core-sources"
        for sub in [
            "etc",
            "proc/sys/kernel/random",
            "sys/class/dmi/id",
            "sys/block",
            "sys/class/drm",
            "sys/class/net",
            "sys/class/power_supply",
            "sys/class/thermal",
            "sys/class/sound",
            "sys/class/input",
            "sys/bus/usb/devices",
            "proc/pressure",
            "proc/self",
        ]:
            (core_fixture_root / sub).mkdir(parents=True, exist_ok=True)
        (core_fixture_root / "etc/os-release").write_text(
            "ID=fixture\nVERSION_ID=1\nPRETTY_NAME=Synthetic Linux\n"
        )
        (core_fixture_root / "proc/sys/kernel/osrelease").write_text("1.0-fixture\n")
        (core_fixture_root / "proc/sys/kernel/random/boot_id").write_text(
            "00000000-0000-0000-0000-000000000000\n"
        )
        (core_fixture_root / "proc/cpuinfo").write_text(
            "processor: 0\nmodel name: Synthetic CPU\nphysical id: 0\ncore id: 0\nflags: sse2\n"
        )
        (core_fixture_root / "proc/meminfo").write_text("MemTotal: 1024 kB\n")
        (core_fixture_root / "sys/class/dmi/id/sys_vendor").write_text("Fixture\n")
        (core_fixture_root / "proc/self/mountinfo").write_text("")

    return {
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(root / "xdg-config"),
        "XDG_DATA_HOME": str(root / "xdg-data"),
        "XDG_STATE_HOME": str(root / "xdg-state"),
        "XDG_RUNTIME_DIR": str(root / "xdg-runtime"),
        "STATEMEMORY_DEV": "1",
        "STATEMEMORY_ISOLATED": "1",
        "STATEMEMORY_CORE_FIXTURE_ROOT": str(core_fixture_root),
        "NVM_DIR": str(root / "nvm"),
        "UV_PYTHON_INSTALL_DIR": str(root / "uv"),
        "RUSTUP_HOME": str(root / "rustup"),
    }


def run_measured(
    cmd: list[str], env: dict[str, str], cwd: Path, allow_nonzero: bool = False
) -> dict:
    with tempfile.NamedTemporaryFile(prefix="sm06-time-", delete=True) as tf:
        wrapped = ["/usr/bin/time", "-v", "-o", tf.name, *cmd]
        t0 = time.perf_counter()
        proc = subprocess.run(
            wrapped,
            env=env,
            cwd=cwd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        wall_ms = (time.perf_counter() - t0) * 1000.0
        time_text = Path(tf.name).read_text(errors="replace") if Path(tf.name).exists() else ""

    if proc.returncode != 0 and not allow_nonzero:
        raise RuntimeError(
            f"Command failed (rc={proc.returncode}): {' '.join(cmd[:4])}\nstderr={proc.stderr}"
        )

    user_s = 0.0
    sys_s = 0.0
    peak_rss_kb = 0
    for line in time_text.splitlines():
        s = line.strip()
        if s.startswith("User time (seconds):"):
            user_s = float(s.split(":", 1)[1].strip())
        elif s.startswith("System time (seconds):"):
            sys_s = float(s.split(":", 1)[1].strip())
        elif s.startswith("Maximum resident set size (kbytes):"):
            peak_rss_kb = int(s.split(":", 1)[1].strip())

    return {
        "returncode": proc.returncode,
        "wall_ms": round(wall_ms, 3),
        "user_s": round(user_s, 3),
        "sys_s": round(sys_s, 3),
        "cpu_s": round(user_s + sys_s, 3),
        "peak_rss_kb": peak_rss_kb,
        "stdout": proc.stdout,
        "stderr": proc.stderr,
    }


def collect_environment(binary: Path, tmp_root: Path) -> dict:
    cpu_model = "unknown"
    cpuinfo = Path("/proc/cpuinfo")
    if cpuinfo.is_file():
        for line in cpuinfo.read_text(errors="replace").splitlines():
            if line.startswith("model name"):
                cpu_model = line.split(":", 1)[1].strip()
                break

    mem_total_kb = 0
    meminfo = Path("/proc/meminfo")
    if meminfo.is_file():
        for line in meminfo.read_text(errors="replace").splitlines():
            if line.startswith("MemTotal:"):
                parts = line.split()
                if len(parts) >= 2:
                    mem_total_kb = int(parts[1])
                break

    fs_type = subprocess.run(
        ["stat", "-f", "-c", "%T", str(tmp_root)],
        capture_output=True,
        text=True,
        check=False,
    ).stdout.strip() or "unknown"

    rustc_ver = subprocess.run(
        ["rustc", "--version"], capture_output=True, text=True, check=False
    ).stdout.strip()
    cargo_ver = subprocess.run(
        ["cargo", "--version"], capture_output=True, text=True, check=False
    ).stdout.strip()
    bin_bytes = binary.read_bytes()

    return {
        "os": platform.system(),
        "kernel_release": platform.release(),
        "architecture": platform.machine(),
        "cpu_model": cpu_model,
        "logical_cpus": os.cpu_count() or 1,
        "memory_total_mib": round(mem_total_kb / 1024.0, 1),
        "temp_filesystem": fs_type,
        "rustc_version": rustc_ver,
        "cargo_version": cargo_ver,
        "build_profile": "release (lto=thin, codegen-units=1, strip=debuginfo)",
        "binary_bytes": len(bin_bytes),
        "binary_sha256": hashlib.sha256(bin_bytes).hexdigest(),
    }


def git_run(repo: Path, args: list[str], env: dict[str, str]) -> None:
    subprocess.run(
        [
            "git",
            "-c",
            "user.name=Synthetic Engineer",
            "-c",
            "user.email=synthetic@example.invalid",
            *args,
        ],
        cwd=repo,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=True,
    )


def populate_projects(
    projects_root: Path,
    count: int,
    metadata_path: Path,
    real_git: bool,
    env: dict[str, str],
) -> float:
    t0 = time.perf_counter()
    projects_root.mkdir(parents=True, exist_ok=True)
    metadata = {"schema_version": 1, "projects": {}}

    for i in range(1, count + 1):
        proj = projects_root / f"project-{i:04d}"
        proj.mkdir(exist_ok=True)
        kind = ("rust", "node", "python", "generic")[(i - 1) % 4]
        if kind == "rust":
            (proj / "Cargo.toml").write_text(
                f'[package]\nname = "rust-proj-{i:04d}"\nversion = "0.1.0"\n'
            )
            (proj / "src").mkdir(exist_ok=True)
            (proj / "src/main.rs").write_text(
                f'fn main() {{ println!("rust-proj-{i:04d}"); }}\n'
            )
        elif kind == "node":
            (proj / "package.json").write_text(
                f'{{\n  "name": "node-proj-{i:04d}",\n  "version": "1.0.0"\n}}\n'
            )
            (proj / "index.js").write_text(f'console.log("node-proj-{i:04d}");\n')
        elif kind == "python":
            (proj / "pyproject.toml").write_text(
                f'[project]\nname = "py-proj-{i:04d}"\nversion = "0.1.0"\n'
            )
            (proj / "main.py").write_text(f'print("py-proj-{i:04d}")\n')
            if i <= 16:
                (proj / ".venv").mkdir(exist_ok=True)
                (proj / ".venv/pyvenv.cfg").write_text(
                    "home = /usr/bin\ninclude-system-site-packages = false\nversion = 3.12.3\n"
                )
        else:
            (proj / "README.md").write_text(f"# Generic Project {i:04d}\n")

        if real_git:
            git_run(proj, ["init", "-q", "-b", "main"], env)
            git_run(proj, ["add", "."], env)
            git_run(proj, ["commit", "-q", "-m", "Initial synthetic commit"], env)
        elif kind == "generic":
            (proj / ".git").mkdir(exist_ok=True)
            (proj / ".git/config").write_text("[core]\nrepositoryformatversion = 0\n")

        cat_idx = ((i - 1) // 25) + 1
        metadata["projects"][f"project-{i:04d}"] = {
            "category": f"{kind.capitalize()} Subsystem {cat_idx}",
            "status": "active" if i % 10 == 0 else "maintenance",
        }

    metadata_path.write_text(json.dumps(metadata, indent=2) + "\n")
    return round((time.perf_counter() - t0) * 1000.0, 3)


def analyze_vault_and_storage(db_path: Path, gen_root: Path) -> dict:
    db_bytes = db_path.stat().st_size if db_path.exists() else 0
    wal_p = Path(f"{db_path}-wal")
    shm_p = Path(f"{db_path}-shm")
    wal_bytes = wal_p.stat().st_size if wal_p.exists() else 0
    shm_bytes = shm_p.stat().st_size if shm_p.exists() else 0

    v1_events = v2_events = v2_states = 0
    if db_path.exists():
        con = sqlite3.connect(str(db_path))
        cur = con.cursor()
        v1_events = cur.execute("SELECT COUNT(*) FROM events").fetchone()[0]
        v2_events = cur.execute("SELECT COUNT(*) FROM v2_events").fetchone()[0]
        v2_states = cur.execute("SELECT COUNT(*) FROM v2_states").fetchone()[0]
        con.close()

    gen_files = 0
    gen_bytes = 0
    temp_leftovers = 0
    nodes: set[str] = set()
    edge_count = 0
    degrees: dict[str, int] = {}
    link_re = re.compile(r"\[\[([^\]|#]+)(?:#[^\]|]+)?(?:\|[^\]]+)?\]\]")

    for p in gen_root.rglob("*"):
        if not p.is_file():
            continue
        if p.name.startswith(".statememory-tmp-"):
            temp_leftovers += 1
        gen_files += 1
        gen_bytes += p.stat().st_size
        if p.suffix == ".md":
            stem = p.stem
            nodes.add(p.relative_to(gen_root).as_posix())
            txt = p.read_text(errors="replace")
            for m in link_re.findall(txt):
                target = m.strip()
                if target:
                    edge_count += 1
                    degrees[stem] = degrees.get(stem, 0) + 1
                    degrees[target] = degrees.get(target, 0) + 1
        elif p.suffix == ".canvas":
            try:
                data = json.loads(p.read_text())
                nodes.add(p.stem)
                degrees[p.stem] = degrees.get(p.stem, 0) + len(data.get("nodes", [])) + len(
                    data.get("edges", [])
                )
            except Exception:
                pass

    max_node, max_deg = max(degrees.items(), key=lambda x: x[1]) if degrees else ("none", 0)
    return {
        "db_bytes": db_bytes,
        "wal_bytes": wal_bytes,
        "shm_bytes": shm_bytes,
        "v1_events": v1_events,
        "v2_events": v2_events,
        "v2_states": v2_states,
        "generated_files": gen_files,
        "generated_bytes": gen_bytes,
        "leftover_temps": temp_leftovers,
        "vault_nodes": len(nodes),
        "vault_edges": edge_count,
        "max_hub_node": max_node,
        "max_hub_degree": max_deg,
        "exceeds_graph_cliff_300": max_deg >= 300,
    }


def benchmark_commands(
    binary: Path,
    cfg_path: Path,
    db_path: Path,
    gen_root: Path,
    proj_name: str,
    env: dict[str, str],
    work_root: Path,
    warm_samples: int,
    include_reconcile: bool = False,
) -> dict:
    cmds: dict[str, list[str]] = {
        "status": [
            str(binary),
            "status",
            "--config",
            str(cfg_path),
            "--database",
            str(db_path),
            "--coverage",
            "--format",
            "json",
        ],
        "project_diagnose_text": [
            str(binary),
            "project-diagnose",
            "--project",
            proj_name,
            "--config",
            str(cfg_path),
            "--database",
            str(db_path),
            "--format",
            "text",
        ],
        "project_diagnose_json": [
            str(binary),
            "project-diagnose",
            "--project",
            proj_name,
            "--config",
            str(cfg_path),
            "--database",
            str(db_path),
            "--format",
            "json",
        ],
        "history_events_50": [
            str(binary),
            "history",
            "--config",
            str(cfg_path),
            "--database",
            str(db_path),
            "--events",
            "--limit",
            "50",
            "--format",
            "json",
        ],
        "v2_history_events_50": [
            str(binary),
            "v2-history",
            "--config",
            str(cfg_path),
            "--database",
            str(db_path),
            "--events",
            "--limit",
            "50",
            "--format",
            "json",
        ],
        "computer_map": [
            str(binary),
            "computer-map",
            "--config",
            str(cfg_path),
            "--database",
            str(db_path),
            "--format",
            "json",
        ],
        "ai_context": [
            str(binary),
            "ai-context",
            "--project",
            proj_name,
            "--authorize-export",
            "--config",
            str(cfg_path),
            "--format",
            "json",
        ],
        "doctor": [
            str(binary),
            "doctor",
            "--config",
            str(cfg_path),
            "--database",
            str(db_path),
            "--format",
            "json",
        ],
        "vault_verify": [
            str(binary),
            "vault-verify",
            "--config",
            str(cfg_path),
            "--generated-root",
            str(gen_root),
        ],
    }
    if include_reconcile:
        cmds["reconcile_warm"] = [
            str(binary),
            "reconcile",
            "--config",
            str(cfg_path),
            "--database",
            str(db_path),
        ]

    out = {}
    for name, argv in cmds.items():
        cold = run_measured(argv, env, work_root)
        warms = [run_measured(argv, env, work_root) for _ in range(warm_samples)]
        out[name] = {
            "cold_wall_ms": cold["wall_ms"],
            "cold_peak_rss_kb": cold["peak_rss_kb"],
            "warm_wall_ms": summarize([w["wall_ms"] for w in warms]),
            "warm_cpu_s": summarize([w["cpu_s"] for w in warms]),
            "warm_peak_rss_kb": summarize([float(w["peak_rss_kb"]) for w in warms]),
            "raw_warm_wall_ms": [w["wall_ms"] for w in warms],
        }

    # Backup & restore into fresh destinations per iteration
    backup_dir = work_root / "backups"
    backup_dir.mkdir(exist_ok=True)
    b_runs = []
    r_runs = []
    for idx in range(1 + warm_samples):
        dst_b = backup_dir / f"backup-{idx}.db"
        b_runs.append(
            run_measured(
                [
                    str(binary),
                    "backup",
                    "--database",
                    str(db_path),
                    "--destination",
                    str(dst_b),
                ],
                env,
                work_root,
            )
        )
        dst_r = backup_dir / f"restored-{idx}.db"
        r_runs.append(
            run_measured(
                [
                    str(binary),
                    "restore",
                    "--backup-path",
                    str(dst_b),
                    "--database",
                    str(dst_r),
                ],
                env,
                work_root,
            )
        )
    out["backup"] = {
        "cold_wall_ms": b_runs[0]["wall_ms"],
        "cold_peak_rss_kb": b_runs[0]["peak_rss_kb"],
        "warm_wall_ms": summarize([w["wall_ms"] for w in b_runs[1:]]),
        "warm_peak_rss_kb": summarize([float(w["peak_rss_kb"]) for w in b_runs[1:]]),
        "raw_warm_wall_ms": [w["wall_ms"] for w in b_runs[1:]],
    }
    out["restore"] = {
        "cold_wall_ms": r_runs[0]["wall_ms"],
        "cold_peak_rss_kb": r_runs[0]["peak_rss_kb"],
        "warm_wall_ms": summarize([w["wall_ms"] for w in r_runs[1:]]),
        "warm_peak_rss_kb": summarize([float(w["peak_rss_kb"]) for w in r_runs[1:]]),
        "raw_warm_wall_ms": [w["wall_ms"] for w in r_runs[1:]],
    }
    return out


def benchmark_scale(binary: Path, label: str, count: int, real_git: bool, warm_samples: int) -> dict:
    with tempfile.TemporaryDirectory(prefix=f"sm06-scale-{label}-") as td:
        root = Path(td)
        env = make_isolated_env(root)
        db_path = root / "state/statememory.db"
        projects_root = root / "Projects"
        vault_obs = root / "VaultObsidian"
        vault_noobs = root / "VaultNoObs"
        gen_root = vault_obs / "Generated"
        meta_path = root / "projects.json"
        cfg_path = root / "cfg/config.json"
        cfg_path.parent.mkdir(parents=True, exist_ok=True)
        db_path.parent.mkdir(parents=True, exist_ok=True)

        fixture_setup_ms = populate_projects(projects_root, count, meta_path, real_git, env)
        cfg_data = {
            "first_run_notice_acknowledged": True,
            "consented_profiles": ["core", "developer"],
            "profiles": ["core", "developer"],
            "projects_root": str(projects_root),
            "generated_root": str(gen_root),
            "database_path": str(db_path),
            "project_metadata_path": str(meta_path),
            "provenance": {
                "project_descriptors": True,
                "project_environments": {"enabled": True, "names": [".venv", "venv"]},
                "repository_relationships": False,
                "runtime_managers": {
                    "nvm": {"enabled": False},
                    "uv": {"enabled": False},
                    "rustup": {"enabled": False},
                },
            },
        }
        cfg_path.write_text(json.dumps(cfg_data, indent=2) + "\n")

        # Measure vault-init with and without Obsidian
        vinit_obs = run_measured(
            [str(binary), "vault-init", "--vault", str(vault_obs), "--config", str(cfg_path)],
            env,
            root,
        )
        vinit_noobs = run_measured(
            [
                str(binary),
                "vault-init",
                "--vault",
                str(vault_noobs),
                "--config",
                str(cfg_path),
                "--no-obsidian",
            ],
            env,
            root,
        )

        # Cold initial reconcile
        reconcile_cmd = [
            str(binary),
            "reconcile",
            "--config",
            str(cfg_path),
            "--database",
            str(db_path),
            "--projects-root",
            str(projects_root),
            "--generated-root",
            str(gen_root),
            "--project-metadata",
            str(meta_path),
        ]
        cold_rec = run_measured(reconcile_cmd, env, root)
        cold_storage = analyze_vault_and_storage(db_path, gen_root)

        # Repeated no-change warm reconciles
        nochange_runs = []
        before_ev = (cold_storage["v1_events"], cold_storage["v2_events"])
        before_db = cold_storage["db_bytes"]
        for _ in range(warm_samples):
            nochange_runs.append(run_measured(reconcile_cmd, env, root))
        after_nochange = analyze_vault_and_storage(db_path, gen_root)

        # Warm incremental reconciles (modify 1 descriptor + 1 git commit per cycle)
        inc_runs = []
        inc_v1_deltas = []
        inc_v2_deltas = []
        if real_git:
            prev_s = after_nochange
            target_proj = projects_root / "project-0001"
            for idx in range(warm_samples):
                (target_proj / "Cargo.toml").write_text(
                    f'[package]\nname = "rust-proj-0001"\nversion = "0.1.{idx + 1}"\n'
                )
                git_run(target_proj, ["add", "Cargo.toml"], env)
                git_run(target_proj, ["commit", "-q", "-m", f"inc-{idx + 1}"], env)
                r = run_measured(reconcile_cmd, env, root)
                cur_s = analyze_vault_and_storage(db_path, gen_root)
                inc_runs.append(r)
                inc_v1_deltas.append(cur_s["v1_events"] - prev_s["v1_events"])
                inc_v2_deltas.append(cur_s["v2_events"] - prev_s["v2_events"])
                prev_s = cur_s

        # Checkpoint creation (cold + warm with distinct observed_at timestamps)
        cp_runs = []
        for idx in range(1 + warm_samples):
            cp_runs.append(
                run_measured(
                    [
                        str(binary),
                        "project-checkpoint",
                        "--project",
                        "project-0001",
                        "--config",
                        str(cfg_path),
                        "--database",
                        str(db_path),
                        "--success-source",
                        "build-and-tests-passed",
                        "--observed-at",
                        f"2026-12-07T03:{idx:02d}:00Z",
                    ],
                    env,
                    root,
                )
            )

        user_cmds = {}
        if real_git:
            # Record one degraded project outcome first so project-diagnose exercises real correlation
            run_measured(
                [
                    str(binary),
                    "project-outcome",
                    "--project",
                    "project-0001",
                    "--kind",
                    "tests",
                    "--status",
                    "failed",
                    "--source",
                    "synthetic-ci",
                    "--config",
                    str(cfg_path),
                    "--database",
                    str(db_path),
                    "--observed-at",
                    "2026-12-07T04:00:00Z",
                ],
                env,
                root,
            )
            user_cmds = benchmark_commands(
                binary, cfg_path, db_path, gen_root, "project-0001", env, root, warm_samples
            )

        return {
            "label": label,
            "project_count": count,
            "real_git": real_git,
            "fixture_setup_ms": fixture_setup_ms,
            "vault_init_obsidian_ms": vinit_obs["wall_ms"],
            "vault_init_no_obsidian_ms": vinit_noobs["wall_ms"],
            "cold_reconcile": {
                "wall_ms": cold_rec["wall_ms"],
                "cpu_s": cold_rec["cpu_s"],
                "peak_rss_kb": cold_rec["peak_rss_kb"],
                **cold_storage,
            },
            "warm_no_change_reconcile": {
                "wall_ms": summarize([r["wall_ms"] for r in nochange_runs]),
                "cpu_s": summarize([r["cpu_s"] for r in nochange_runs]),
                "peak_rss_kb": summarize([float(r["peak_rss_kb"]) for r in nochange_runs]),
                "v1_event_delta": after_nochange["v1_events"] - before_ev[0],
                "v2_event_delta": after_nochange["v2_events"] - before_ev[1],
                "db_bytes_delta": after_nochange["db_bytes"] - before_db,
            },
            "warm_incremental_reconcile": {
                "wall_ms": summarize([r["wall_ms"] for r in inc_runs]),
                "cpu_s": summarize([r["cpu_s"] for r in inc_runs]),
                "peak_rss_kb": summarize([float(r["peak_rss_kb"]) for r in inc_runs]),
                "v1_event_deltas": inc_v1_deltas,
                "v2_event_deltas": inc_v2_deltas,
            }
            if inc_runs
            else None,
            "project_checkpoint": {
                "cold_wall_ms": cp_runs[0]["wall_ms"],
                "warm_wall_ms": summarize([r["wall_ms"] for r in cp_runs[1:]]),
                "warm_peak_rss_kb": summarize([float(r["peak_rss_kb"]) for r in cp_runs[1:]]),
            },
            "user_commands": user_cmds,
        }


def benchmark_long_history(binary: Path) -> dict:
    """Seed 5,000 V1 + 5,000 V2 events (10,000 total) across 50 real Git projects and time queries."""
    with tempfile.TemporaryDirectory(prefix="sm06-longhist-") as td:
        root = Path(td)
        env = make_isolated_env(root)
        db_path = root / "state/statememory.db"
        projects_root = root / "Projects"
        vault_root = root / "Vault"
        gen_root = vault_root / "Generated"
        meta_path = root / "projects.json"
        cfg_path = root / "cfg/config.json"
        cfg_path.parent.mkdir(parents=True, exist_ok=True)
        db_path.parent.mkdir(parents=True, exist_ok=True)

        populate_projects(projects_root, 50, meta_path, True, env)
        cfg_path.write_text(
            json.dumps(
                {
                    "first_run_notice_acknowledged": True,
                    "consented_profiles": ["core", "developer"],
                    "profiles": ["core", "developer"],
                    "projects_root": str(projects_root),
                    "generated_root": str(gen_root),
                    "database_path": str(db_path),
                    "project_metadata_path": str(meta_path),
                },
                indent=2,
            )
            + "\n"
        )
        run_measured([str(binary), "vault-init", "--vault", str(vault_root), "--config", str(cfg_path)], env, root)
        run_measured([str(binary), "reconcile", "--config", str(cfg_path), "--database", str(db_path)], env, root)

        # Checkpoint + failure outcome for project-0001
        run_measured(
            [
                str(binary),
                "project-checkpoint",
                "--project",
                "project-0001",
                "--config",
                str(cfg_path),
                "--database",
                str(db_path),
                "--success-source",
                "build-and-tests-passed",
                "--observed-at",
                "2026-06-01T00:00:00Z",
            ],
            env,
            root,
        )

        con = sqlite3.connect(str(db_path))
        cur = con.cursor()
        v1_rows = []
        v2_rows = []
        for idx in range(5000):
            proj_num = (idx % 50) + 1
            proj = f"project-{proj_num:04d}"
            day = (idx // 200) + 1
            hour = (idx % 200) // 10
            minute = (idx % 10) * 5
            ts = f"2026-07-{day:02d}T{hour:02d}:{minute:02d}:00Z"
            payload = json.dumps({"project_id": proj, "seq": idx})
            v1_rows.append(
                (
                    ts,
                    ts,
                    "project_change",
                    "project",
                    f"project:{proj}",
                    "statememory-v2-developer",
                    "observed",
                    "direct",
                    None,
                    payload,
                    None,
                    f"lh-v1-{idx}",
                    None,
                    "developer",
                    "resolved",
                )
            )
            v2_rows.append(
                (
                    ts,
                    ts,
                    "project_change",
                    "project",
                    proj,
                    "statememory-v2-developer",
                    "high",
                    None,
                    payload,
                    None,
                    f"lh-v2-{idx}",
                    "developer",
                    "resolved",
                )
            )
        cur.executemany(
            "INSERT INTO events (occurred_at, recorded_at, event_type, category, subject, source, "
            "observation_type, confidence, before_state, after_state, details, event_key, "
            "source_event_id, attribution_profile, attribution_status) "
            "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            v1_rows,
        )
        cur.executemany(
            "INSERT INTO v2_events (occurred_at, recorded_at, event_type, category, subject, source, "
            "confidence, before_state, after_state, details, event_key, attribution_profile, "
            "attribution_status) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            v2_rows,
        )
        con.commit()
        con.close()

        run_measured(
            [
                str(binary),
                "project-outcome",
                "--project",
                "project-0001",
                "--kind",
                "tests",
                "--status",
                "failed",
                "--source",
                "synthetic-longhist",
                "--config",
                str(cfg_path),
                "--database",
                str(db_path),
                "--observed-at",
                "2026-12-01T00:00:00Z",
            ],
            env,
            root,
        )

        storage_before = analyze_vault_and_storage(db_path, gen_root)
        cmds = benchmark_commands(
            binary,
            cfg_path,
            db_path,
            gen_root,
            "project-0001",
            env,
            root,
            warm_samples=5,
            include_reconcile=True,
        )
        return {
            "v1_events": storage_before["v1_events"],
            "v2_events": storage_before["v2_events"],
            "total_events": storage_before["v1_events"] + storage_before["v2_events"],
            "db_bytes": storage_before["db_bytes"],
            "commands": cmds,
        }


def benchmark_degraded_collectors(binary: Path) -> dict:
    """Measure bounded timeout (~4s) on hanging git and 64KiB truncation on noisy git."""
    results = {}
    for mode in ["hanging_git", "noisy_git"]:
        with tempfile.TemporaryDirectory(prefix=f"sm06-deg-{mode}-") as td:
            root = Path(td)
            env = make_isolated_env(root)
            fake_bin = root / "fake-bin"
            fake_bin.mkdir()
            if mode == "hanging_git":
                # Keep timeout strictly within a 2-repo fixture so total test completes fast cleanly.
                (fake_bin / "git").write_text("#!/bin/sh\nsleep 30\n")
            else:
                (fake_bin / "git").write_text(
                    "#!/bin/sh\ndd if=/dev/zero bs=204800 count=1 2>/dev/null | tr '\\0' 'A'\nexit 0\n"
                )
            os.chmod(fake_bin / "git", 0o755)

            projects_root = root / "Projects"
            meta_path = root / "projects.json"
            # Populate 1 real git repo while real git is still first on PATH
            populate_projects(projects_root, 1, meta_path, True, env)

            vault_root = root / "Vault"
            gen_root = vault_root / "Generated"
            db_path = root / "state/statememory.db"
            db_path.parent.mkdir(parents=True, exist_ok=True)
            cfg_path = root / "cfg/config.json"
            cfg_path.parent.mkdir(parents=True, exist_ok=True)
            cfg_path.write_text(
                json.dumps(
                    {
                        "first_run_notice_acknowledged": True,
                        "consented_profiles": ["core", "developer"],
                        "profiles": ["core", "developer"],
                        "projects_root": str(projects_root),
                        "generated_root": str(gen_root),
                        "database_path": str(db_path),
                        "project_metadata_path": str(meta_path),
                    },
                    indent=2,
                )
                + "\n"
            )
            run_measured([str(binary), "vault-init", "--vault", str(vault_root), "--config", str(cfg_path)], env, root)

            deg_env = dict(env)
            deg_env["PATH"] = f"{fake_bin}:{env['PATH']}"
            res = run_measured(
                [str(binary), "reconcile", "--config", str(cfg_path), "--database", str(db_path)],
                deg_env,
                root,
                allow_nonzero=True,
            )
            status = run_measured(
                [str(binary), "status", "--config", str(cfg_path), "--database", str(db_path), "--coverage"],
                env,
                root,
            )
            results[mode] = {
                "returncode": res["returncode"],
                "wall_ms": res["wall_ms"],
                "peak_rss_kb": res["peak_rss_kb"],
                "status_ok": status["returncode"] == 0,
            }
    return results


def sample_proc(pid: int) -> dict:
    stat_text = Path(f"/proc/{pid}/stat").read_text()
    rparen = stat_text.rfind(")")
    fields = stat_text[rparen + 2 :].split()
    utime = int(fields[11])
    stime = int(fields[12])
    vm_rss_kb = 0
    vm_hwm_kb = 0
    threads = 0
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith("VmRSS:"):
            vm_rss_kb = int(line.split()[1])
        elif line.startswith("VmHWM:"):
            vm_hwm_kb = int(line.split()[1])
        elif line.startswith("Threads:"):
            threads = int(line.split()[1])
    fd_count = len(list(Path(f"/proc/{pid}/fd").iterdir()))
    schedstat_ns = 0
    saw_schedstat = False
    task_root = Path(f"/proc/{pid}/task")
    if task_root.is_dir():
        for entry in task_root.iterdir():
            sp = entry / "schedstat"
            try:
                parts = sp.read_text().split()
                if parts:
                    schedstat_ns += int(parts[0])
                    saw_schedstat = True
            except OSError:
                pass
    return {
        "cpu_ticks": utime + stime,
        "schedstat_ns": schedstat_ns if saw_schedstat else None,
        "vm_rss_kb": vm_rss_kb,
        "vm_hwm_kb": vm_hwm_kb,
        "threads": threads,
        "fd_count": fd_count,
    }


def benchmark_resident_idle(binary: Path, profiles: list[str], project_count: int) -> dict:
    with tempfile.TemporaryDirectory(prefix="sm06-idle-") as td:
        root = Path(td)
        env = make_isolated_env(root)
        db_path = root / "state/statememory.db"
        projects_root = root / "Projects"
        gen_root = root / "Generated"
        meta_path = root / "projects.json"
        rt_dir = root / "xdg-runtime"
        cfg_path = root / "cfg/config.json"
        cfg_path.parent.mkdir(parents=True, exist_ok=True)
        db_path.parent.mkdir(parents=True, exist_ok=True)
        if project_count > 0:
            populate_projects(projects_root, project_count, meta_path, True, env)
        else:
            projects_root.mkdir(parents=True, exist_ok=True)
        cfg_path.write_text(
            json.dumps(
                {
                    "first_run_notice_acknowledged": True,
                    "consented_profiles": profiles,
                    "profiles": profiles,
                    "projects_root": str(projects_root),
                    "generated_root": str(gen_root),
                    "database_path": str(db_path),
                    "project_metadata_path": str(meta_path),
                    "provenance": {
                        "project_descriptors": True,
                        "project_environments": {"enabled": True, "names": [".venv", "venv"]},
                        "repository_relationships": False,
                        "runtime_managers": {
                            "nvm": {"enabled": False},
                            "uv": {"enabled": False},
                            "rustup": {"enabled": False},
                        },
                    },
                },
                indent=2,
            )
            + "\n"
        )

        t_start = time.perf_counter()
        proc = subprocess.Popen(
            [
                str(binary),
                "observe",
                "--config",
                str(cfg_path),
                "--database",
                str(db_path),
                "--projects-root",
                str(projects_root),
                "--generated-root",
                str(gen_root),
                "--runtime-dir",
                str(rt_dir),
            ],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        ctrl_sock = rt_dir / "control.sock"
        deadline = time.perf_counter() + 10.0
        while not ctrl_sock.exists() and time.perf_counter() < deadline:
            if proc.poll() is not None:
                raise RuntimeError(f"observe exited early: {proc.stderr.read()}")
            time.sleep(0.02)
        startup_ms = round((time.perf_counter() - t_start) * 1000.0, 3)

        time.sleep(0.5)
        clk_tck = os.sysconf("SC_CLK_TCK")
        s0 = sample_proc(proc.pid)
        t0 = time.monotonic()
        samples = [s0]
        for _ in range(5):
            time.sleep(1.0)
            samples.append(sample_proc(proc.pid))
        t1 = time.monotonic()
        s_end = samples[-1]
        cpu_pct = round(
            ((s_end["cpu_ticks"] - s0["cpu_ticks"]) / float(clk_tck)) / max(0.001, (t1 - t0)) * 100.0,
            3,
        )
        sched_pct = None
        if s0.get("schedstat_ns") is not None and s_end.get("schedstat_ns") is not None:
            sched_pct = round(
                max(0, s_end["schedstat_ns"] - s0["schedstat_ns"]) / 1_000_000_000.0 / max(0.001, (t1 - t0)) * 100.0,
                3,
            )

        proc.send_signal(signal.SIGTERM)
        rc = proc.wait(timeout=10)
        return {
            "profiles": profiles,
            "project_count": project_count,
            "startup_ms": startup_ms,
            "idle_window_sec": round(t1 - t0, 3),
            "idle_cpu_percent": cpu_pct,
            "idle_cpu_schedstat_percent": sched_pct,
            "idle_rss_kb": summarize([float(s["vm_rss_kb"]) for s in samples]),
            "peak_hwm_kb": s_end["vm_hwm_kb"],
            "threads": s_end["threads"],
            "fd_count": s_end["fd_count"],
            "clean_shutdown_exit": rc,
            "lock_released": not ctrl_sock.exists(),
        }


def benchmark_extended_operation(binary: Path) -> dict:
    """20 active cycles with concurrent resident observe daemon, SIGKILL recovery, and privacy revocation."""
    with tempfile.TemporaryDirectory(prefix="sm06-extended-") as td:
        root = Path(td)
        env = make_isolated_env(root)
        db_path = root / "state/statememory.db"
        projects_root = root / "Projects"
        vault_root = root / "Vault"
        gen_root = vault_root / "Generated"
        meta_path = root / "projects.json"
        rt_dir = root / "xdg-runtime"
        cfg_path = root / "cfg/config.json"
        cfg_path.parent.mkdir(parents=True, exist_ok=True)
        db_path.parent.mkdir(parents=True, exist_ok=True)

        populate_projects(projects_root, 10, meta_path, True, env)
        cfg_data = {
            "first_run_notice_acknowledged": True,
            "consented_profiles": ["core", "developer"],
            "profiles": ["core", "developer"],
            "projects_root": str(projects_root),
            "generated_root": str(gen_root),
            "database_path": str(db_path),
            "project_metadata_path": str(meta_path),
            "provenance": {
                "project_descriptors": True,
                "project_environments": {"enabled": True, "names": [".venv", "venv"]},
                "repository_relationships": False,
                "runtime_managers": {
                    "nvm": {"enabled": False},
                    "uv": {"enabled": False},
                    "rustup": {"enabled": False},
                },
            },
        }
        cfg_path.write_text(json.dumps(cfg_data, indent=2) + "\n")
        run_measured([str(binary), "vault-init", "--vault", str(vault_root), "--config", str(cfg_path)], env, root)

        proc = subprocess.Popen(
            [
                str(binary),
                "observe",
                "--config",
                str(cfg_path),
                "--database",
                str(db_path),
                "--projects-root",
                str(projects_root),
                "--generated-root",
                str(gen_root),
                "--runtime-dir",
                str(rt_dir),
            ],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        ctrl_sock = rt_dir / "control.sock"
        deadline = time.perf_counter() + 10.0
        while not ctrl_sock.exists() and time.perf_counter() < deadline:
            time.sleep(0.02)

        cycles = []
        target_proj = projects_root / "project-0001"
        for cycle in range(1, 21):
            if cycle % 2 == 0:
                (target_proj / "Cargo.toml").write_text(
                    f'[package]\nname = "rust-proj-0001"\nversion = "0.2.{cycle}"\n'
                )
                git_run(target_proj, ["add", "Cargo.toml"], env)
                git_run(target_proj, ["commit", "-q", "-m", f"ext-{cycle}"], env)
            r = run_measured(
                [str(binary), "reconcile", "--config", str(cfg_path), "--database", str(db_path)],
                env,
                root,
            )
            pstat = sample_proc(proc.pid)
            stor = analyze_vault_and_storage(db_path, gen_root)
            cycles.append(
                {
                    "cycle": cycle,
                    "reconcile_ms": r["wall_ms"],
                    "daemon_rss_kb": pstat["vm_rss_kb"],
                    "daemon_hwm_kb": pstat["vm_hwm_kb"],
                    "daemon_fds": pstat["fd_count"],
                    "db_bytes": stor["db_bytes"],
                    "wal_bytes": stor["wal_bytes"],
                    "leftover_temps": stor["leftover_temps"],
                }
            )

        # Clean daemon shutdown
        proc.send_signal(signal.SIGTERM)
        rc = proc.wait(timeout=10)

        # Simulated interrupted reconcile recovery (orphan temp + doctor + subsequent reconcile)
        orphan_tmp = gen_root / ".statememory-tmp-simulated-interrupt"
        orphan_tmp.write_text("interrupted\n")
        rec_proc = subprocess.Popen(
            [str(binary), "reconcile", "--config", str(cfg_path), "--database", str(db_path)],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        time.sleep(0.03)
        if rec_proc.poll() is None:
            rec_proc.kill()
            rec_proc.wait(timeout=5)
        post_kill_reconcile = run_measured(
            [str(binary), "reconcile", "--config", str(cfg_path), "--database", str(db_path)],
            env,
            root,
        )
        post_kill_doctor = run_measured(
            [str(binary), "doctor", "--database", str(db_path)],
            env,
            root,
        )
        doc_json = json.loads(post_kill_doctor["stdout"])
        sqlite_ok = any(
            c.get("name") == "sqlite_integrity" and c.get("status") == "ok"
            for c in doc_json.get("checks", [])
        )

        # Mid-run privacy revocation check
        cfg_data["profiles"] = ["core"]
        cfg_data["consented_profiles"] = ["core"]
        cfg_path.write_text(json.dumps(cfg_data, indent=2) + "\n")
        revoke_reconcile = run_measured(
            [str(binary), "reconcile", "--config", str(cfg_path), "--database", str(db_path)],
            env,
            root,
        )
        cmap = run_measured(
            [str(binary), "computer-map", "--config", str(cfg_path), "--database", str(db_path)],
            env,
            root,
        )
        cmap_json = json.loads(cmap["stdout"])
        proj_dom = cmap_json.get("domains", {}).get("projects")
        proj_domain_hidden = proj_dom is None or (
            not proj_dom.get("collections") and proj_dom.get("implemented") is not True
        )
        developer_hidden = (
            proj_domain_hidden
            and not (gen_root / "Projects/Dashboard.md").exists()
        )

        return {
            "cycles": cycles,
            "reconcile_wall_ms": summarize([c["reconcile_ms"] for c in cycles]),
            "rss_start_kb": cycles[0]["daemon_rss_kb"],
            "rss_end_kb": cycles[-1]["daemon_rss_kb"],
            "rss_growth_kb": cycles[-1]["daemon_rss_kb"] - cycles[0]["daemon_rss_kb"],
            "peak_hwm_kb": max(c["daemon_hwm_kb"] for c in cycles),
            "fd_start": cycles[0]["daemon_fds"],
            "fd_end": cycles[-1]["daemon_fds"],
            "db_start_bytes": cycles[0]["db_bytes"],
            "db_end_bytes": cycles[-1]["db_bytes"],
            "max_leftover_temps": max(c["leftover_temps"] for c in cycles),
            "daemon_clean_shutdown_exit": rc,
            "interrupted_recovery": {
                "reconcile_ms": post_kill_reconcile["wall_ms"],
                "doctor_ms": post_kill_doctor["wall_ms"],
                "doctor_status": doc_json.get("status"),
                "sqlite_integrity_ok": sqlite_ok,
                "orphan_temp_preserved_safely": orphan_tmp.is_file(),
            },
            "privacy_revocation": {
                "reconcile_ms": revoke_reconcile["wall_ms"],
                "developer_hidden": developer_hidden,
            },
        }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=None)
    parser.add_argument(
        "--out",
        default=str(WORKSPACE_ROOT / "v2/verification/06/evidence/benchmark-raw-baseline.json"),
    )
    args = parser.parse_args()

    binary = find_binary(args.binary)
    t_suite_start = time.perf_counter()
    with tempfile.TemporaryDirectory(prefix="sm06-env-") as td:
        env_info = collect_environment(binary, Path(td))

    results = {
        "directive": "SM06-ANTIGRAVITY-01",
        "environment": env_info,
        "scales": {
            "small_10_git": benchmark_scale(binary, "small", 10, real_git=True, warm_samples=5),
            "medium_100_git": benchmark_scale(binary, "medium", 100, real_git=True, warm_samples=5),
            "large_300_git": benchmark_scale(binary, "large", 300, real_git=True, warm_samples=3),
            "envelope_1000_light": benchmark_scale(binary, "envelope", 1000, real_git=False, warm_samples=3),
        },
        "long_history_10k_events": benchmark_long_history(binary),
        "degraded_collectors": benchmark_degraded_collectors(binary),
        "resident_daemon_idle": {
            "core_only_default": benchmark_resident_idle(binary, ["core"], 0),
            "developer_100_projects": benchmark_resident_idle(binary, ["core", "developer"], 100),
        },
        "extended_operation_20_cycles": benchmark_extended_operation(binary),
        "total_benchmark_seconds": round(time.perf_counter() - t_suite_start, 2),
    }

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(results, indent=2) + "\n")

    print(f"Wrote {out_path} in {results['total_benchmark_seconds']}s")
    for k, s in results["scales"].items():
        cr = s["cold_reconcile"]
        nc = s["warm_no_change_reconcile"]
        print(
            f"SCALE {k}: cold={cr['wall_ms']}ms rss={cr['peak_rss_kb']}KB db={cr['db_bytes']}B "
            f"hub={cr['max_hub_degree']} | warm_no_chg med={nc['wall_ms']['median']}ms "
            f"ev_delta=({nc['v1_event_delta']},{nc['v2_event_delta']})"
        )
    lh = results["long_history_10k_events"]
    print(f"LONG_HISTORY ({lh['total_events']} events, {lh['db_bytes']}B):")
    for cmd_name, cmd_res in lh["commands"].items():
        print(f"  {cmd_name}: cold={cmd_res['cold_wall_ms']}ms warm_med={cmd_res['warm_wall_ms']['median']}ms p95={cmd_res['warm_wall_ms']['p95']}ms")
    deg = results["degraded_collectors"]
    print("DEGRADED:", {k: (v["returncode"], v["wall_ms"], v["status_ok"]) for k, v in deg.items()})
    for k, r in results["resident_daemon_idle"].items():
        print(f"IDLE {k}: startup={r['startup_ms']}ms cpu%={r['idle_cpu_percent']} rss_med={r['idle_rss_kb']['median']}KB hwm={r['peak_hwm_kb']}KB fds={r['fd_count']}")
    ext = results["extended_operation_20_cycles"]
    print(
        f"EXTENDED 20x: rec_med={ext['reconcile_wall_ms']['median']}ms rss_start={ext['rss_start_kb']}KB "
        f"rss_end={ext['rss_end_kb']}KB growth={ext['rss_growth_kb']}KB fds={ext['fd_start']}->{ext['fd_end']} "
        f"db={ext['db_start_bytes']}->{ext['db_end_bytes']}B rev_hidden={ext['privacy_revocation']['developer_hidden']}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
