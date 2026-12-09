//! Native Performance, Resource Usage, and Scalability qualification suite (Assignment 06, SM06-ANTIGRAVITY-01).
//! Covers bottlenecks 06-B01..06-B02, scaling bounds, degraded collectors, long history, extended cycles,
//! interrupted cleanup, and privacy enforcement inside disposable synthetic fixtures only.

use rusqlite::Connection;
use serde_json::{json, Value};
use statememory::control_server::send_control_command;
use statememory::doctor::run_doctor;
use statememory::generated_manifest::MANIFEST_FILENAME;
use statememory::project_views::render_project_base_views;
use statememory::v2_storage::initialize_v2_extension;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use tempfile::tempdir;

const T0: &str = "2026-12-07T02:00:00Z";

fn statememoryd_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_statememoryd"))
}

fn isolated_cmd(bin: &Path, root: &Path) -> Command {
    let mut cmd = Command::new(bin);
    let home = root.join("home");
    let cfg_dir = root.join("xdg-config");
    let data_dir = root.join("xdg-data");
    let state_dir = root.join("xdg-state");
    let rt_dir = root.join("xdg-runtime");
    for d in [&home, &cfg_dir, &data_dir, &state_dir, &rt_dir] {
        fs::create_dir_all(d).unwrap();
    }
    fs::set_permissions(&rt_dir, fs::Permissions::from_mode(0o700)).unwrap();
    cmd.env("HOME", &home)
        .env("XDG_CONFIG_HOME", &cfg_dir)
        .env("XDG_DATA_HOME", &data_dir)
        .env("XDG_STATE_HOME", &state_dir)
        .env("XDG_RUNTIME_DIR", &rt_dir)
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env_remove("MISE_SHELL")
        .env_remove("__MISE_DIFF")
        .env_remove("__MISE_SESSION")
        .env_remove("__MISE_ORIG_PATH")
        .env_remove("__MISE_ZSH_ACTIVATE_ENV")
        .env_remove("__MISE_ZSH_ACTIVATE_PATH")
        .env_remove("__MISE_ZSH_PRECMD_RUN")
        .env_remove("MISE_CONFIG_DIR")
        .env_remove("MISE_GLOBAL_CONFIG_FILE")
        .env_remove("MISE_DATA_DIR")
        .env("MISE_AUTO_INSTALL", "false")
        .env("MISE_NOT_FOUND_AUTO_INSTALL", "false")
        .env("MISE_YES", "false")
        .env("STATEMEMORY_DEV", "1")
        .env("STATEMEMORY_ISOLATED", "1");
    cmd
}

fn run_cli_json(bin: &Path, args: &[&str], root: &Path) -> Value {
    let out: Output = isolated_cmd(bin, root).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "command {:?} failed: stdout={} stderr={}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn count_wikilink_targets(root: &Path) -> BTreeMap<String, usize> {
    fn walk(dir: &Path, out: &mut BTreeMap<String, usize>) {
        for entry in fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().and_then(|e| e.to_str()) == Some("md") {
                let text = fs::read_to_string(&p).unwrap();
                let mut rest = text.as_str();
                while let Some(start) = rest.find("[[") {
                    let after = &rest[start + 2..];
                    let Some(end) = after.find("]]") else {
                        break;
                    };
                    let inner = &after[..end];
                    let target = inner
                        .split('|')
                        .next()
                        .unwrap_or("")
                        .split('#')
                        .next()
                        .unwrap_or("")
                        .trim();
                    if !target.is_empty() {
                        *out.entry(target.to_owned()).or_insert(0) += 1;
                    }
                    rest = &after[end + 2..];
                }
            }
        }
    }
    let mut counts = BTreeMap::new();
    walk(root, &mut counts);
    counts
}

fn synthetic_project(name: &str) -> Value {
    json!({
        "name": name,
        "path": format!("/tmp/synthetic-projects/{name}"),
        "types": ["rust"],
        "git": {
            "is_repo": true,
            "branch": "main",
            "head": "0123456789abcdef0123456789abcdef01234567",
            "last_commit_at": T0,
            "remote": null,
            "dirty": false
        }
    })
}

fn init_real_git_repo(repo: &Path, name: &str) {
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n"),
    )
    .unwrap();
    fs::write(repo.join("src/main.rs"), "fn main() {}\n").unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["add", "."],
        vec!["commit", "-q", "-m", "init"],
    ] {
        let st = Command::new("git")
            .args([
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=synthetic@example.invalid",
            ])
            .args(&args)
            .current_dir(repo)
            .status()
            .unwrap();
        assert!(st.success(), "git {:?} failed", args);
    }
}

fn read_proc_cpu_seconds(pid: u32) -> f64 {
    let task_dir = PathBuf::from(format!("/proc/{pid}/task"));
    if let Ok(entries) = fs::read_dir(&task_dir) {
        let mut total_ns: u64 = 0;
        let mut saw_schedstat = false;
        for entry in entries.flatten() {
            let sched_path = entry.path().join("schedstat");
            if let Ok(content) = fs::read_to_string(&sched_path) {
                if let Some(first) = content.split_whitespace().next() {
                    if let Ok(ns) = first.parse::<u64>() {
                        total_ns = total_ns.saturating_add(ns);
                        saw_schedstat = true;
                    }
                }
            }
        }
        if saw_schedstat {
            return total_ns as f64 / 1_000_000_000.0;
        }
    }

    let clk_tck = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let rparen = text.rfind(')').unwrap();
    let fields: Vec<&str> = text[rparen + 2..].split_whitespace().collect();
    let utime: u64 = fields[11].parse().unwrap();
    let stime: u64 = fields[12].parse().unwrap();
    (utime + stime) as f64 / clk_tck
}

fn read_proc_rss_kb(pid: u32) -> u64 {
    for line in fs::read_to_string(format!("/proc/{pid}/status"))
        .unwrap()
        .lines()
    {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            if let Some(num) = rest.split_whitespace().next() {
                return num.parse().unwrap_or(0);
            }
        }
    }
    0
}

#[test]
fn c06_01_base_project_views_bound_hub_degree_at_scale() {
    // Part A: Small N <= 30 keeps exact full table & breadcrumb links unchanged.
    let small_dir = tempdir().unwrap();
    let small_gen = small_dir.path().join("Generated");
    let small_projects: Vec<Value> = (1..=5)
        .map(|i| synthetic_project(&format!("proj-{i:03}")))
        .collect();
    render_project_base_views(&small_gen, T0, &small_projects, &[], &[], &[]).unwrap();
    let small_dash = fs::read_to_string(small_gen.join("Projects/Dashboard.md")).unwrap();
    assert!(small_dash.contains("[[Generated/Projects/Details/proj-005\\|proj-005]]"));
    let small_detail = fs::read_to_string(small_gen.join("Projects/Details/proj-001.md")).unwrap();
    assert!(small_detail.contains("[[Generated/Systems/System Provenance|System Provenance]]"));

    // Part B: Large N = 350 > 30 must bound Dashboard table rows (<= 25) and avoid O(N) hub links
    // so no note reaches the 300-500 edge Obsidian graph degradation cliff.
    let large_dir = tempdir().unwrap();
    let large_gen = large_dir.path().join("Generated");
    let large_projects: Vec<Value> = (1..=350)
        .map(|i| synthetic_project(&format!("project-{i:04}")))
        .collect();
    render_project_base_views(&large_gen, T0, &large_projects, &[], &[], &[]).unwrap();

    let large_dash = fs::read_to_string(large_gen.join("Projects/Dashboard.md")).unwrap();
    assert!(
        large_dash.contains("High Project Volume (350 projects)")
            && large_dash.contains("Projects.base"),
        "bounded large base dashboard must link to Projects.base"
    );
    let detail_links_in_dash = large_dash.matches("[[Generated/Projects/Details/").count();
    assert!(
        detail_links_in_dash <= 25,
        "base dashboard must cap direct project detail links <= 25 (got {detail_links_in_dash})"
    );

    let targets = count_wikilink_targets(&large_gen);
    let max_entry = targets
        .iter()
        .max_by_key(|(_, count)| *count)
        .map(|(k, v)| (k.clone(), *v))
        .unwrap_or_default();
    assert!(
        max_entry.1 < 300,
        "06-B02: base project views exceeded 300-edge Obsidian graph cliff: max target '{}' has {} incoming links",
        max_entry.0,
        max_entry.1
    );
}

#[test]
fn c06_02_resident_idle_cpu_stays_bounded_with_event_driven_sockets() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin = statememoryd_bin();

    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let rt_dir = root.join("xdg-runtime");
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&gen).unwrap();
    fs::create_dir_all(&rt_dir).unwrap();
    fs::set_permissions(&rt_dir, fs::Permissions::from_mode(0o700)).unwrap();

    fs::write(
        &cfg,
        serde_json::to_vec_pretty(&json!({
            "profiles": ["core"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core"],
            "database_path": db,
            "projects_root": proj,
            "generated_root": gen,
        }))
        .unwrap(),
    )
    .unwrap();

    struct ChildGuard(Option<std::process::Child>);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if let Some(mut c) = self.0.take() {
                unsafe {
                    libc::kill(c.id() as libc::pid_t, libc::SIGTERM);
                }
                let _ = c.wait();
            }
        }
    }

    let mut guard = ChildGuard(Some(
        isolated_cmd(&bin, root)
            .args([
                "observe",
                "--config",
                &cfg.to_string_lossy(),
                "--database",
                &db.to_string_lossy(),
                "--projects-root",
                &proj.to_string_lossy(),
                "--generated-root",
                &gen.to_string_lossy(),
                "--runtime-dir",
                &rt_dir.to_string_lossy(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    ));
    let child_pid = guard.0.as_ref().unwrap().id();

    let ctrl_sock = rt_dir.join("control.sock");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ctrl_sock.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ctrl_sock.exists(), "control.sock failed to bind in time");

    // Allow startup settle, then measure idle CPU over a 2.0-second window.
    std::thread::sleep(Duration::from_millis(300));
    let cpu_before_s = read_proc_cpu_seconds(child_pid);
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs(2));
    let elapsed_s = t0.elapsed().as_secs_f64();
    let cpu_after_s = read_proc_cpu_seconds(child_pid);
    let cpu_pct = ((cpu_after_s - cpu_before_s).max(0.0) / elapsed_s) * 100.0;
    let rss_kb = read_proc_rss_kb(child_pid);

    // Control socket must remain responsive even while event-driven polling sleeps longer.
    let ctrl_t0 = Instant::now();
    let ctrl_status = send_control_command(&ctrl_sock, "status").unwrap();
    let ctrl_ms = ctrl_t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(ctrl_status["paused"], false);
    assert!(
        ctrl_ms < 250.0,
        "control.sock status took unexpectedly long: {ctrl_ms:.1}ms"
    );

    let mut child = guard.0.take().unwrap();
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }
    let exit_status = child.wait().unwrap();
    assert!(exit_status.success(), "observe did not exit cleanly");
    assert!(!ctrl_sock.exists(), "control.sock leaked after SIGTERM");

    assert!(
        rss_kb < 32 * 1024,
        "idle Core RSS exceeded 32 MiB budget: {rss_kb} KB"
    );
    assert!(
        cpu_pct < 0.5,
        "06-B01: idle resident daemon CPU ({cpu_pct:.2}%) exceeded 0.5% bound due to busy polling"
    );
}

#[test]
fn c06_03_no_change_reconcile_produces_zero_events_and_zero_temp_leftovers() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin = statememoryd_bin();

    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    init_real_git_repo(&proj.join("alpha"), "alpha");
    init_real_git_repo(&proj.join("beta"), "beta");

    fs::write(
        &cfg,
        serde_json::to_vec_pretty(&json!({
            "profiles": ["core", "developer"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core", "developer"],
            "database_path": db,
            "projects_root": proj,
            "generated_root": gen,
        }))
        .unwrap(),
    )
    .unwrap();

    run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
        ],
        root,
    );

    let con = Connection::open(&db).unwrap();
    let v1_initial: i64 = con
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    let v2_initial: i64 = con
        .query_row("SELECT COUNT(*) FROM v2_events", [], |r| r.get(0))
        .unwrap();
    drop(con);
    let size_initial = fs::metadata(&db).unwrap().len();

    for _ in 0..3 {
        run_cli_json(
            &bin,
            &[
                "reconcile",
                "--config",
                &cfg.to_string_lossy(),
                "--database",
                &db.to_string_lossy(),
            ],
            root,
        );
    }

    let con = Connection::open(&db).unwrap();
    let v1_after: i64 = con
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    let v2_after: i64 = con
        .query_row("SELECT COUNT(*) FROM v2_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        v1_after, v1_initial,
        "no-change reconcile emitted V1 events"
    );
    assert_eq!(
        v2_after, v2_initial,
        "no-change reconcile emitted V2 events"
    );
    assert_eq!(
        fs::metadata(&db).unwrap().len(),
        size_initial,
        "no-change reconcile grew DB file unnecessarily"
    );

    for entry in fs::read_dir(&gen).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            !name.starts_with(".statememory-tmp-"),
            "leftover temp artifact found: {name}"
        );
    }
    assert!(gen.join(MANIFEST_FILENAME).is_file());
}

#[test]
fn c06_04_bounded_subprocess_and_degraded_collector_resilience() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin = statememoryd_bin();

    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let fake_bin = root.join("fake-bin");
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    fs::create_dir_all(&fake_bin).unwrap();
    init_real_git_repo(&proj.join("noisy"), "noisy");

    // Synthetic noisy git exceeding 64 KiB cap (200 KiB stdout).
    let fake_git = fake_bin.join("git");
    fs::write(
        &fake_git,
        "#!/bin/sh\ndd if=/dev/zero bs=204800 count=1 2>/dev/null | tr '\\0' 'X'\nexit 0\n",
    )
    .unwrap();
    fs::set_permissions(&fake_git, fs::Permissions::from_mode(0o755)).unwrap();

    fs::write(
        &cfg,
        serde_json::to_vec_pretty(&json!({
            "profiles": ["core", "developer"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core", "developer"],
            "database_path": db,
            "projects_root": proj,
            "generated_root": gen,
        }))
        .unwrap(),
    )
    .unwrap();

    let path_env = format!(
        "{}:{}",
        fake_bin.display(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_owned())
    );
    let out = isolated_cmd(&bin, root)
        .env("PATH", path_env)
        .args([
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "noisy degraded collector crashed reconcile: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let status = run_cli_json(
        &bin,
        &[
            "status",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--coverage",
        ],
        root,
    );
    assert_eq!(status["authority"], "observation-only");
}

#[test]
fn c06_05_long_history_queries_and_backup_restore_stay_responsive() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin = statememoryd_bin();

    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    init_real_git_repo(&proj.join("longproj"), "longproj");

    fs::write(
        &cfg,
        serde_json::to_vec_pretty(&json!({
            "profiles": ["core", "developer"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core", "developer"],
            "database_path": db,
            "projects_root": proj,
            "generated_root": gen,
        }))
        .unwrap(),
    )
    .unwrap();

    run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
        ],
        root,
    );

    initialize_v2_extension(&db).unwrap();
    {
        let mut con = Connection::open(&db).unwrap();
        let tx = con.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO v2_events (occurred_at, recorded_at, event_type, category, subject, source, confidence, before_state, after_state, details, event_key, attribution_profile, attribution_status) VALUES (?1, ?2, 'project_change', 'project', 'longproj', 'statememory-v2-developer', 'high', NULL, ?3, NULL, ?4, 'developer', 'resolved')",
                )
                .unwrap();
            for idx in 0..1000 {
                let ts = format!("2026-11-{:02}T12:{:02}:00Z", (idx / 60) + 1, idx % 60);
                let payload = json!({"project_id": "longproj", "seq": idx}).to_string();
                let key = format!("lh-v2-{idx}");
                stmt.execute(rusqlite::params![ts, ts, payload, key])
                    .unwrap();
            }
        }
        tx.commit().unwrap();
    }

    let hist = run_cli_json(
        &bin,
        &[
            "v2-history",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
            "--events",
            "--limit",
            "50",
        ],
        root,
    );
    assert_eq!(hist["events"].as_array().unwrap().len(), 50);

    let diag = run_cli_json(
        &bin,
        &[
            "project-diagnose",
            "--project",
            "longproj",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
        ],
        root,
    );
    assert_eq!(diag["project"], "longproj");
    assert!(
        diag.to_string().contains("\"causation\":\"not-inferred\""),
        "expected causation: not-inferred in diagnosis payload: {diag}"
    );

    let backup_path = root.join("backup.db");
    let restore_path = root.join("restored.db");
    run_cli_json(
        &bin,
        &[
            "backup",
            "--database",
            &db.to_string_lossy(),
            "--destination",
            &backup_path.to_string_lossy(),
        ],
        root,
    );
    run_cli_json(
        &bin,
        &[
            "restore",
            "--backup-path",
            &backup_path.to_string_lossy(),
            "--database",
            &restore_path.to_string_lossy(),
        ],
        root,
    );
    assert!(run_doctor(&restore_path).is_ok());
}

#[test]
fn c06_06_extended_cycles_resource_cleanup_and_privacy_enforcement() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin = statememoryd_bin();

    let cfg = root.join("cfg/config.json");
    let db = root.join("state/statememory.db");
    let proj = root.join("Projects");
    let gen = root.join("Generated");
    let rt_dir = root.join("xdg-runtime");
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    fs::create_dir_all(&gen).unwrap();
    fs::create_dir_all(&rt_dir).unwrap();
    fs::set_permissions(&rt_dir, fs::Permissions::from_mode(0o700)).unwrap();
    init_real_git_repo(&proj.join("extproj"), "extproj");

    fs::write(
        &cfg,
        serde_json::to_vec_pretty(&json!({
            "profiles": ["core", "developer"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core", "developer"],
            "database_path": db,
            "projects_root": proj,
            "generated_root": gen,
        }))
        .unwrap(),
    )
    .unwrap();

    for cycle in 1..=5 {
        fs::write(
            proj.join("extproj/Cargo.toml"),
            format!("[package]\nname = \"extproj\"\nversion = \"0.1.{cycle}\"\n"),
        )
        .unwrap();
        run_cli_json(
            &bin,
            &[
                "reconcile",
                "--config",
                &cfg.to_string_lossy(),
                "--database",
                &db.to_string_lossy(),
            ],
            root,
        );
    }

    // Interrupted staging artifact must remain preserved safely and DB stays healthy.
    let orphan = gen.join(".statememory-tmp-orphan");
    fs::write(&orphan, "partial").unwrap();
    run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
        ],
        root,
    );
    assert!(orphan.is_file());
    let doc = run_cli_json(&bin, &["doctor", "--database", &db.to_string_lossy()], root);
    assert_ne!(doc["status"], "failing");
    let checks = doc["checks"].as_array().unwrap();
    assert!(
        checks
            .iter()
            .any(|c| c["name"] == "sqlite_integrity" && c["status"] == "ok"),
        "expected sqlite_integrity ok: {doc}"
    );
    assert!(
        !checks.iter().any(|c| c["status"] == "error"),
        "unexpected doctor error check: {doc}"
    );

    // Revoke developer consent mid-operation and confirm immediate hiding.
    fs::write(
        &cfg,
        serde_json::to_vec_pretty(&json!({
            "profiles": ["core"],
            "first_run_notice_acknowledged": true,
            "consented_profiles": ["core"],
            "database_path": db,
            "projects_root": proj,
            "generated_root": gen,
        }))
        .unwrap(),
    )
    .unwrap();
    run_cli_json(
        &bin,
        &[
            "reconcile",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
        ],
        root,
    );
    let cmap = run_cli_json(
        &bin,
        &[
            "computer-map",
            "--config",
            &cfg.to_string_lossy(),
            "--database",
            &db.to_string_lossy(),
        ],
        root,
    );
    let proj_domain_hidden = match cmap.pointer("/domains/projects") {
        None => true,
        Some(dom) => {
            dom.get("collections")
                .and_then(Value::as_object)
                .is_none_or(|c| c.is_empty())
                && dom.get("implemented").and_then(Value::as_bool) != Some(true)
        }
    };
    assert!(
        proj_domain_hidden,
        "projects domain must be hidden from computer-map after revocation: {cmap}"
    );
    assert!(!gen.join("Projects/Dashboard.md").exists());
}
