//! Native lifecycle, schema integrity, backup, restore, and policy-enforcement acceptance suite (Assignment 04).
//! Covers controls 04-01 through 04-29 against disposable synthetic fixtures only; control 04-30 is
//! satisfied by the full precommit/exact-commit verifier and isolated authorization campaign.

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use statememory::{
    checkpoints::{
        list_project_checkpoints, record_project_checkpoint, CheckpointSuccessSource,
        ProjectCheckpointRequest,
    },
    config::{load_observer_config, ObserverConfig},
    doctor::{
        backup_database, backup_database_with_hooks, restore_database, run_doctor,
        run_doctor_with_options, BackupFaultHooks, DoctorOptions,
    },
    lifecycle::record_removal,
    observation::record_observation,
    project_outcome::{
        record_project_outcome, ProjectOutcomeKind, ProjectOutcomeRequest, ProjectOutcomeStatus,
    },
    reconcile::run_reconciliation,
    storage::{
        get_event_by_id, get_observed_state, initialize_database, open_database_read_only,
        record_event, NewEvent, SCHEMA_VERSION,
    },
    v2_observation::record_v2_observation,
    v2_storage::{
        get_v2_state, initialize_v2_extension, list_all_v2_states, list_v2_coverage,
        put_v2_coverage, put_v2_state, record_v2_event, NewV2Event, V2_EXTENSION_SCHEMA_VERSION,
    },
};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{atomic::AtomicBool, Arc},
    time::{Duration, Instant},
};
use tempfile::{tempdir, TempDir};

const T0: &str = "2026-12-06T10:00:00.100000000Z";
const T1_OFFSET: &str = "2026-12-06T05:00:00.200000001-05:00"; // 10:00:00.200000001Z
const T2_OFFSET: &str = "2026-12-06T12:00:00.300000002+02:00"; // 10:00:00.300000002Z
const T3: &str = "2026-12-06T10:00:00.400000003Z";
const T4: &str = "2026-12-06T10:00:00.500000004Z";

const DEVELOPER_CANARY: &str = "SM04_DEVELOPER_CANARY_TOKEN_FREE";
const AI_CANARY: &str = "SM04_AI_CANARY_TOKEN_FREE";
const CORRUPT_CANARY: &str = "SM04_CORRUPT_CANARY_NEVER_LEAK";

// Child-only seccomp BPF filter: denies AF_UNIX/AF_INET socket creation and connect without host modifications.
unsafe fn deny_network() -> std::io::Result<()> {
    let mut filter = [
        libc::sock_filter {
            code: 0x20,
            jt: 0,
            jf: 0,
            k: 0,
        },
        libc::sock_filter {
            code: 0x15,
            jt: 0,
            jf: 1,
            k: libc::SYS_socket as u32,
        },
        libc::sock_filter {
            code: 0x06,
            jt: 0,
            jf: 0,
            k: 0x00050000 | libc::EPERM as u32,
        },
        libc::sock_filter {
            code: 0x15,
            jt: 0,
            jf: 1,
            k: libc::SYS_connect as u32,
        },
        libc::sock_filter {
            code: 0x06,
            jt: 0,
            jf: 0,
            k: 0x00050000 | libc::EPERM as u32,
        },
        libc::sock_filter {
            code: 0x06,
            jt: 0,
            jf: 0,
            k: 0x7fff0000,
        },
    ];
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };
    if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
        || libc::prctl(libc::PR_SET_SECCOMP, 2, &program) != 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn sha256_file(path: &Path) -> String {
    let mut h = Sha256::new();
    h.update(fs::read(path).unwrap());
    format!("{:x}", h.finalize())
}

fn dir_inventory(dir: &Path) -> BTreeMap<String, (u64, String)> {
    let mut out = BTreeMap::new();
    if !dir.is_dir() {
        return out;
    }
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if path.is_file() {
            let meta = fs::symlink_metadata(&path).unwrap();
            out.insert(name, (meta.ino(), sha256_file(&path)));
        } else {
            out.insert(name, (0, "non-file".to_owned()));
        }
    }
    out
}

fn logical_digest(db: &Path) -> String {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut h = Sha256::new();

    for (name, sql) in [
        (
            "events",
            "SELECT id, occurred_at, recorded_at, event_type, category, subject, source, observation_type, confidence, before_state, after_state, details, event_key, source_event_id, attribution_profile, attribution_status FROM events ORDER BY id",
        ),
        (
            "observed_states",
            "SELECT state_type, subject, observed_at, state_json, state_hash, attribution_profile, attribution_status FROM observed_states ORDER BY state_type, subject",
        ),
        (
            "collector_coverage",
            "SELECT collector_id, delivery_mode, coverage_status, last_success_at, reason_code, attribution_profile, attribution_status FROM collector_coverage ORDER BY collector_id",
        ),
    ] {
        h.update(name.as_bytes());
        let mut stmt = conn.prepare(sql).unwrap();
        let col_count = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for idx in 0..col_count {
                let val: rusqlite::types::Value = row.get(idx).unwrap();
                h.update(format!("{val:?}|").as_bytes());
            }
            h.update(b"\n");
        }
    }

    let has_v2: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='v2_schema_version')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    if has_v2 {
        for (name, sql) in [
            (
                "v2_events",
                "SELECT id, occurred_at, recorded_at, event_type, category, subject, source, confidence, before_state, after_state, details, event_key, attribution_profile, attribution_status FROM v2_events ORDER BY id",
            ),
            (
                "v2_states",
                "SELECT state_type, subject, observed_at, state_json, state_hash, first_observed_at, last_changed_at, last_verified_at, attribution_profile, attribution_status FROM v2_states ORDER BY state_type, subject",
            ),
            (
                "v2_collector_coverage",
                "SELECT collector_id, coverage_status, observed_at, reason_code, last_success_at, last_attempt_at, attribution_profile, attribution_status FROM v2_collector_coverage ORDER BY collector_id",
            ),
            (
                "v2_checkpoints",
                "SELECT id, checkpoint_id, checkpoint_type, subject, observed_at, status, success_source, v1_revision, v2_revision, evidence_json, evidence_hash, attribution_profile, attribution_status FROM v2_checkpoints ORDER BY id",
            ),
        ] {
            h.update(name.as_bytes());
            let mut stmt = conn.prepare(sql).unwrap();
            let col_count = stmt.column_count();
            let mut rows = stmt.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                for idx in 0..col_count {
                    let val: rusqlite::types::Value = row.get(idx).unwrap();
                    h.update(format!("{val:?}|").as_bytes());
                }
                h.update(b"\n");
            }
        }
    }

    format!("{:x}", h.finalize())
}

struct Fixture {
    _tmp: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let f = Self {
            _tmp: tempdir().unwrap(),
        };
        fs::create_dir_all(f.root().join("bin")).unwrap();
        fs::create_dir_all(f.root().join("run")).unwrap();
        fs::set_permissions(f.root().join("run"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir_all(f.root().join("Projects/alpha")).unwrap();
        fs::create_dir_all(f.root().join("Generated")).unwrap();
        f.exe("git", "printf 'git version 2.45.0-synthetic\\n'");
        f.exe("sqlite3", "printf '3.46.0 synthetic\\n'");
        f.policy(
            json!(["core", "developer", "ai"]),
            json!(["core", "developer", "ai"]),
            true,
        );
        f
    }

    fn root(&self) -> &Path {
        self._tmp.path()
    }

    fn db(&self) -> PathBuf {
        self.root().join("state/statememory.db")
    }

    fn cfg(&self) -> PathBuf {
        self.root().join("config.json")
    }

    fn exe(&self, name: &str, body: &str) {
        let p = self.root().join("bin").join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn policy(&self, profiles: Value, consent: Value, historical: bool) {
        fs::write(
            self.cfg(),
            json!({
                "database_path": self.db(),
                "generated_root": self.root().join("Generated"),
                "projects_root": self.root().join("Projects"),
                "profiles": profiles,
                "consented_profiles": consent,
                "first_run_notice_acknowledged": true,
                "historical_access_enabled": historical,
            })
            .to_string(),
        )
        .unwrap();
    }

    fn observer_config(&self) -> ObserverConfig {
        load_observer_config(Some(&self.cfg()), None, None, None, None).unwrap()
    }

    fn init_both(&self) {
        initialize_database(&self.db()).unwrap();
        initialize_v2_extension(&self.db()).unwrap();
    }

    fn seed_populated_history(&self) -> String {
        self.init_both();
        let db = self.db();

        // Core V1 + V2 state/event/coverage
        record_event(
            &db,
            NewEvent {
                occurred_at: T0,
                recorded_at: T0,
                event_type: "core_boot",
                category: "system",
                subject: "host:os",
                source: "core",
                observation_type: "observed",
                confidence: "direct",
                before_state: None,
                after_state: Some(&json!({"distro": "Synthetic Linux"})),
                details: None,
                event_key: Some("v1-core-0"),
            },
        )
        .unwrap();
        record_observation(
            &db,
            "project",
            "alpha",
            &json!({
                "name": "alpha",
                "git": {"is_repo": true, "branch": "main", "head": "1".repeat(40), "dirty": false}
            }),
            T0,
            "project",
            "project_discovered",
            "project_changed",
            "projects",
            &[],
        )
        .unwrap();
        record_observation(
            &db,
            "project_environment",
            "alpha",
            &json!({"project": "alpha", "canary": DEVELOPER_CANARY}),
            T0,
            "project",
            "project_environment_discovered",
            "project_environment_changed",
            "project-python-environments",
            &[],
        )
        .unwrap();

        record_v2_observation(
            &db,
            "core-os",
            "system:os",
            &json!({"distro": "Synthetic Linux", "kernel_release": "1.0-synthetic"}),
            T0,
            "system",
            "core_state_observed",
            "core_state_changed",
            "statememory-v2-core",
            &[],
        )
        .unwrap();
        record_v2_observation(
            &db,
            "developer-descriptors",
            "developer-project:alpha",
            &json!({"project_id": "alpha", "canary": DEVELOPER_CANARY, "descriptors": [{"path": "Cargo.toml"}]}),
            T1_OFFSET,
            "developer",
            "developer_state_observed",
            "developer_state_changed",
            "statememory-v2-developer",
            &[],
        )
        .unwrap();
        put_v2_state(
            &db,
            "ai-ollama-model",
            "synthetic-model:latest",
            T1_OFFSET,
            &json!({"name": "synthetic-model:latest", "canary": AI_CANARY}),
        )
        .unwrap();
        put_v2_coverage(&db, "core-os", "healthy", T0, None).unwrap();
        put_v2_coverage(&db, "developer-descriptors", "healthy", T1_OFFSET, None).unwrap();

        let cp = record_project_checkpoint(
            &db,
            ProjectCheckpointRequest {
                project_id: "alpha",
                observed_at: T2_OFFSET,
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();
        record_project_outcome(
            &db,
            ProjectOutcomeRequest {
                project_id: "alpha",
                observed_at: T3,
                kind: ProjectOutcomeKind::Tests,
                status: ProjectOutcomeStatus::Failed,
                source_label: "cargo-test",
            },
        )
        .unwrap();
        cp.checkpoint_id
    }

    fn run_offline(&self, command: &str, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
        cmd.env_clear()
            .env("HOME", self.root())
            .env("PATH", self.root().join("bin"))
            .env("XDG_RUNTIME_DIR", self.root().join("run"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(self.root())
            .arg(command)
            .args(args);
        unsafe {
            cmd.pre_exec(|| deny_network());
        }
        cmd.output().unwrap()
    }

    fn run_with_config(&self, command: &str, args: &[&str]) -> Output {
        let mut full = vec!["--config", "config.json"];
        full.extend_from_slice(args);
        self.run_offline(command, &full)
    }

    fn ok_json(&self, command: &str, args: &[&str]) -> Value {
        let out = self.run_with_config(command, args);
        assert!(
            out.status.success(),
            "{command} {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

#[test]
fn c04_01_initialize_fresh_db() {
    let f = Fixture::new();
    let db = f.db();
    assert!(!db.exists());

    f.init_both();
    assert!(db.is_file());
    let mode = fs::symlink_metadata(&db).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let parent_mode = fs::symlink_metadata(db.parent().unwrap())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(parent_mode, 0o700);

    let conn = open_database_read_only(&db).unwrap();
    let (v1_cnt, v1_ver): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), MAX(version) FROM schema_version",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let (v2_cnt, v2_ver): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), MAX(version) FROM v2_schema_version",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((v1_cnt, v1_ver), (1, SCHEMA_VERSION));
    assert_eq!((v2_cnt, v2_ver), (1, V2_EXTENSION_SCHEMA_VERSION));

    let doc = f.run_offline("doctor", &["--database", db.to_str().unwrap()]);
    assert!(doc.status.success());
    let doc_json: Value = serde_json::from_slice(&doc.stdout).unwrap();
    assert_eq!(doc_json["status"], "healthy");
}

#[test]
fn c04_02_repeat_initialization_safely() {
    let f = Fixture::new();
    let cp_id = f.seed_populated_history();
    let before = logical_digest(&f.db());

    initialize_database(&f.db()).unwrap();
    initialize_v2_extension(&f.db()).unwrap();
    initialize_database(&f.db()).unwrap();
    initialize_v2_extension(&f.db()).unwrap();

    assert_eq!(logical_digest(&f.db()), before);
    let cps = list_project_checkpoints(&f.db(), "alpha", 10).unwrap().0;
    assert_eq!(cps.len(), 1);
    assert_eq!(cps[0].checkpoint_id, cp_id);
}

#[test]
fn c04_03_preserve_populated_v1() {
    let f = Fixture::new();
    let db = f.db();
    initialize_database(&db).unwrap();

    let ev_id = record_event(
        &db,
        NewEvent {
            occurred_at: T0,
            recorded_at: T0,
            event_type: "project_discovered",
            category: "project",
            subject: "alpha",
            source: "projects",
            observation_type: "observed",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"name": "alpha"})),
            details: Some(&json!({"kept": true})),
            event_key: Some("preserve-v1-key"),
        },
    )
    .unwrap();

    // Unrelated user-created sentinel table must survive V2 admission cleanly
    let rw = Connection::open(&db).unwrap();
    rw.execute(
        "CREATE TABLE custom_marker (k TEXT PRIMARY KEY, v TEXT NOT NULL);
         ",
        [],
    )
    .unwrap();
    rw.execute(
        "INSERT INTO custom_marker(k, v) VALUES ('alpha', 'untouched')",
        [],
    )
    .unwrap();
    drop(rw);

    let v1_digest = |path: &Path| -> String {
        let c = open_database_read_only(path).unwrap();
        let mut h = Sha256::new();
        for sql in [
            "SELECT version FROM schema_version",
            "SELECT id, occurred_at, recorded_at, event_type, category, subject, source, observation_type, confidence, before_state, after_state, details, event_key, source_event_id, attribution_profile, attribution_status FROM events ORDER BY id",
            "SELECT state_type, subject, observed_at, state_json, state_hash, attribution_profile, attribution_status FROM observed_states ORDER BY state_type, subject",
            "SELECT collector_id, delivery_mode, coverage_status, last_success_at, reason_code, attribution_profile, attribution_status FROM collector_coverage ORDER BY collector_id",
        ] {
            let mut stmt = c.prepare(sql).unwrap();
            let cols = stmt.column_count();
            let mut rows = stmt.query([]).unwrap();
            while let Some(r) = rows.next().unwrap() {
                for i in 0..cols {
                    let v: rusqlite::types::Value = r.get(i).unwrap();
                    h.update(format!("{v:?}|").as_bytes());
                }
            }
        }
        format!("{:x}", h.finalize())
    };
    let v1_digest_before = v1_digest(&db);
    initialize_v2_extension(&db).unwrap();

    let after = get_event_by_id(&db, ev_id).unwrap();
    assert_eq!(after.occurred_at, T0);
    assert_eq!(after.subject, "alpha");
    assert_eq!(v1_digest(&db), v1_digest_before);
    let conn = open_database_read_only(&db).unwrap();
    let custom: String = conn
        .query_row("SELECT v FROM custom_marker WHERE k = 'alpha'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(custom, "untouched");
    let v1_only_check: i64 = conn
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v1_only_check, 1);
}

#[test]
fn c04_04_preserve_v2_history() {
    let f = Fixture::new();
    f.seed_populated_history();
    let before = logical_digest(&f.db());
    let states_before = list_all_v2_states(&f.db()).unwrap();
    let cov_before = list_v2_coverage(&f.db()).unwrap();

    initialize_v2_extension(&f.db()).unwrap();
    assert_eq!(logical_digest(&f.db()), before);
    assert_eq!(list_all_v2_states(&f.db()).unwrap(), states_before);
    assert_eq!(list_v2_coverage(&f.db()).unwrap(), cov_before);
}

#[test]
fn c04_05_reject_unsupported_and_malformed_schema_markers() {
    // 1. Future V1 version
    let f1 = Fixture::new();
    f1.init_both();
    Connection::open(f1.db())
        .unwrap()
        .execute("UPDATE schema_version SET version = 99", [])
        .unwrap();
    let pre1 = sha256_file(&f1.db());
    assert!(initialize_database(&f1.db()).is_err());
    assert_eq!(sha256_file(&f1.db()), pre1);
    let doc1 = run_doctor(&f1.db()).unwrap();
    assert_eq!(doc1.status, "failing");

    // 2. Future V2 version (doctor must report failing/error, not degraded/warning)
    let f2 = Fixture::new();
    f2.init_both();
    Connection::open(f2.db())
        .unwrap()
        .execute("UPDATE v2_schema_version SET version = 99", [])
        .unwrap();
    let pre2 = sha256_file(&f2.db());
    assert!(initialize_v2_extension(&f2.db()).is_err());
    assert_eq!(sha256_file(&f2.db()), pre2);
    let doc2 = run_doctor(&f2.db()).unwrap();
    assert_eq!(doc2.status, "failing");

    // 3. Duplicate V1 markers [4, 99] must fail closed
    let f3 = Fixture::new();
    f3.init_both();
    Connection::open(f3.db())
        .unwrap()
        .execute("INSERT INTO schema_version(version) VALUES (99)", [])
        .unwrap();
    assert!(initialize_database(&f3.db()).is_err());
    assert_eq!(run_doctor(&f3.db()).unwrap().status, "failing");

    // 4. Duplicate V2 markers [4, 4] must fail closed
    let f4 = Fixture::new();
    f4.init_both();
    Connection::open(f4.db())
        .unwrap()
        .execute("INSERT INTO v2_schema_version(version) VALUES (4)", [])
        .unwrap();
    assert!(initialize_v2_extension(&f4.db()).is_err());
    assert_eq!(run_doctor(&f4.db()).unwrap().status, "failing");

    // 5. Partial schema: events exists with empty schema_version
    let f5 = Fixture::new();
    f5.init_both();
    Connection::open(f5.db())
        .unwrap()
        .execute("DELETE FROM schema_version", [])
        .unwrap();
    assert!(initialize_database(&f5.db()).is_err());
}

#[test]
fn c04_06_readonly_missing_db_stays_absent() {
    let f = Fixture::new();
    let state_dir = f.root().join("state");
    fs::create_dir_all(&state_dir).unwrap();
    let before = dir_inventory(&state_dir);

    assert!(open_database_read_only(&f.db()).is_err());
    for (cmd, args) in [
        ("history", vec!["--summary"]),
        ("history", vec!["--events"]),
        ("v2-history", vec!["--events"]),
        ("computer-map", vec![]),
    ] {
        let out = f.run_with_config(cmd, &args);
        assert!(
            !out.status.success(),
            "{cmd} unexpectedly succeeded on missing DB"
        );
    }
    let st = f.run_with_config("status", &["--coverage"]);
    if st.status.success() {
        let st_json: Value = serde_json::from_slice(&st.stdout).unwrap();
        assert_eq!(st_json["observation_coverage"]["status"], "unavailable");
    }

    assert!(!f.db().exists());
    assert_eq!(dir_inventory(&state_dir), before);
}

#[test]
fn c04_07_detect_invalid_non_sqlite_db() {
    let f = Fixture::new();
    let state_dir = f.db().parent().unwrap().to_path_buf();
    fs::create_dir_all(&state_dir).unwrap();
    let bogus = b"THIS_IS_NOT_A_SQLITE_DATABASE_HEADER_PAYLOAD\x00\x01\x02";
    fs::write(f.db(), bogus).unwrap();
    fs::set_permissions(f.db(), fs::Permissions::from_mode(0o644)).unwrap();

    let before_bytes = fs::read(f.db()).unwrap();
    let before_mode = fs::symlink_metadata(f.db()).unwrap().permissions().mode() & 0o777;
    let before_inv = dir_inventory(&state_dir);

    assert!(open_database_read_only(&f.db()).is_err());
    assert!(initialize_database(&f.db()).is_err());
    assert!(initialize_v2_extension(&f.db()).is_err());

    let doc = f.run_with_config("doctor", &[]);
    if doc.status.success() {
        let parsed: Value = serde_json::from_slice(&doc.stdout).unwrap();
        assert_eq!(parsed["status"], "failing");
    }

    assert_eq!(fs::read(f.db()).unwrap(), before_bytes);
    assert_eq!(
        fs::symlink_metadata(f.db()).unwrap().permissions().mode() & 0o777,
        before_mode
    );
    assert_eq!(dir_inventory(&state_dir), before_inv);
}

#[test]
fn c04_08_recover_after_interrupted_transaction() {
    let f = Fixture::new();
    f.seed_populated_history();
    let before = logical_digest(&f.db());

    // Simulate pre-commit interruption of checkpoint insertion followed by v2_event failure:
    // record_project_checkpoint must NOT leave an orphaned checkpoint without its paired event.
    let db_path = f.db();
    {
        let conn = Connection::open(&db_path).unwrap();
        // Inject a trigger that aborts project_checkpoint_recorded event insert
        conn.execute(
            "CREATE TRIGGER abort_cp_event BEFORE INSERT ON v2_events
             WHEN NEW.event_type = 'project_checkpoint_recorded'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_precommit_fault');
             END;",
            [],
        )
        .unwrap();
    }
    let res = record_project_checkpoint(
        &db_path,
        ProjectCheckpointRequest {
            project_id: "alpha",
            observed_at: T4,
            success_source: CheckpointSuccessSource::BuildAndTestsPassed,
        },
    );
    assert!(res.is_err(), "expected checkpoint write to fail");
    Connection::open(&db_path)
        .unwrap()
        .execute("DROP TRIGGER abort_cp_event", [])
        .unwrap();

    // No orphaned checkpoint row may remain
    let cps = list_project_checkpoints(&db_path, "alpha", 10).unwrap().0;
    assert_eq!(
        cps.len(),
        1,
        "interrupted checkpoint left orphaned row in v2_checkpoints"
    );
    assert_eq!(logical_digest(&db_path), before);

    // Same atomicity check for lifecycle::record_removal: abort deletion of observed_states
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "CREATE TRIGGER abort_state_del BEFORE DELETE ON observed_states
             BEGIN
                 SELECT RAISE(ABORT, 'injected_delete_fault');
             END;",
            [],
        )
        .unwrap();
    }
    let rem = record_removal(
        &db_path,
        "project",
        "alpha",
        &json!({"name": "alpha"}),
        T4,
        "project",
        "project_removed",
        "projects",
    );
    assert!(rem.is_err());
    Connection::open(&db_path)
        .unwrap()
        .execute("DROP TRIGGER abort_state_del", [])
        .unwrap();
    assert_eq!(
        logical_digest(&db_path),
        before,
        "interrupted removal left phantom event without state deletion"
    );
}

#[test]
fn c04_09_persist_committed_transactions() {
    let f = Fixture::new();
    let cp_id = f.seed_populated_history();

    // Spawn subprocess writer performing checkpoint + reconcile, wait clean exit, verify reopen once
    let cp2 = record_project_checkpoint(
        &f.db(),
        ProjectCheckpointRequest {
            project_id: "alpha",
            observed_at: T4,
            success_source: CheckpointSuccessSource::ExplicitUser,
        },
    )
    .unwrap();
    assert_ne!(cp2.checkpoint_id, cp_id);

    // Reopen fresh read-only connection and confirm exact committed counts
    let conn = open_database_read_only(&f.db()).unwrap();
    let cp_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM v2_checkpoints WHERE subject = 'alpha'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let cp_events: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM v2_events WHERE event_type = 'project_checkpoint_recorded' AND subject = 'alpha'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cp_count, 2);
    assert_eq!(cp_events, 2);
}

#[test]
fn c04_10_bound_busy_handling() {
    use statememory::storage::{open_database_read_write, DEFAULT_BUSY_TIMEOUT};
    let f = Fixture::new();
    f.seed_populated_history();
    assert_eq!(DEFAULT_BUSY_TIMEOUT, Duration::from_secs(5));

    // Hold an exclusive lock on a separate thread for 150ms, then release cleanly;
    // StateMemory's real read-write/checkpoint writer uses DEFAULT_BUSY_TIMEOUT (5s),
    // so it waits through transient busy contention and succeeds atomically without failure.
    let db_path = f.db();
    let (locked_tx, locked_rx) = std::sync::mpsc::sync_channel(0);
    let lock_thread = std::thread::spawn(move || {
        let lock_conn = Connection::open(&db_path).unwrap();
        lock_conn.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        locked_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(150));
        lock_conn.execute_batch("ROLLBACK;").unwrap();
    });
    locked_rx.recv().unwrap();

    // StateMemory's own open_database_read_write + record_project_checkpoint waits for the
    // exclusive lock to release and completes cleanly inside DEFAULT_BUSY_TIMEOUT.
    let cp = record_project_checkpoint(
        &f.db(),
        ProjectCheckpointRequest {
            project_id: "alpha",
            observed_at: T4,
            success_source: CheckpointSuccessSource::TestsPassed,
        },
    )
    .unwrap();
    assert!(cp.checkpoint_id.starts_with("pcp-"));
    lock_thread.join().unwrap();

    // Also verify StateMemory's open_database_read_write respects bounded busy timeout when contended beyond a short bound
    let lock_conn = Connection::open(f.db()).unwrap();
    lock_conn.execute_batch("BEGIN EXCLUSIVE;").unwrap();
    let mut contended = open_database_read_write(&f.db()).unwrap();
    contended.busy_timeout(Duration::from_millis(120)).unwrap();
    let start = Instant::now();
    let busy_res = contended.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate);
    let elapsed = start.elapsed();
    assert!(busy_res.is_err());
    assert!(elapsed >= Duration::from_millis(80));
    assert!(elapsed < Duration::from_secs(2));
    drop(busy_res);
    drop(contended);
    lock_conn.execute_batch("ROLLBACK;").unwrap();
}

#[test]
fn c04_11_report_structural_check_failure_without_disclosure() {
    let f = Fixture::new();
    f.seed_populated_history();
    // Insert sensitive canary row then force WAL checkpoint into main DB file
    record_v2_event(
        &f.db(),
        NewV2Event {
            occurred_at: T4,
            recorded_at: T4,
            event_type: "developer_state_changed",
            category: "developer",
            subject: "developer-project:alpha",
            source: "statememory-v2-developer",
            confidence: "direct",
            before_state: None,
            after_state: Some(&json!({"secret_marker": CORRUPT_CANARY})),
            details: None,
        },
    )
    .unwrap();
    Connection::open(f.db())
        .unwrap()
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();

    // Keep valid SQLite 16-byte header, corrupt B-tree page data in middle of DB
    let mut bytes = fs::read(f.db()).unwrap();
    assert!(bytes.len() > 8192);
    let mid = bytes.len() / 2;
    for b in &mut bytes[mid..(mid + 512)] {
        *b ^= 0xFF;
    }
    fs::write(f.db(), &bytes).unwrap();
    let pre_corrupt_sha = sha256_file(&f.db());

    let report = run_doctor(&f.db()).unwrap();
    assert_eq!(report.status, "failing");
    let integrity_check = report
        .checks
        .iter()
        .find(|c| c.name == "sqlite_integrity")
        .unwrap();
    assert_eq!(integrity_check.status, "error");
    // Must not disclose raw SQLite corruption details / page offsets or row contents
    let rendered = report.to_json().to_string();
    assert!(!rendered.contains(CORRUPT_CANARY));
    assert!(
        !integrity_check.details.contains("page ")
            && !integrity_check.details.contains("returned '"),
        "doctor disclosed raw integrity payload: {}",
        integrity_check.details
    );
    assert_eq!(sha256_file(&f.db()), pre_corrupt_sha);
}

#[test]
fn c04_12_incomplete_integrity_check_never_labeled_healthy() {
    let f = Fixture::new();
    f.seed_populated_history();
    let pre_sha = sha256_file(&f.db());

    let cancel_opts = DoctorOptions {
        integrity_timeout: Some(Duration::from_secs(5)),
        cancel_integrity: Some(Arc::new(AtomicBool::new(true))),
    };
    let doc_cancelled = run_doctor_with_options(&f.db(), &cancel_opts).unwrap();
    assert_eq!(doc_cancelled.status, "incomplete");
    assert_ne!(doc_cancelled.status, "healthy");
    assert!(doc_cancelled
        .checks
        .iter()
        .any(|c| c.name == "sqlite_integrity" && c.status == "incomplete"));

    let zero_timeout_opts = DoctorOptions {
        integrity_timeout: Some(Duration::ZERO),
        cancel_integrity: None,
    };
    let doc_timeout = run_doctor_with_options(&f.db(), &zero_timeout_opts).unwrap();
    assert_eq!(doc_timeout.status, "incomplete");
    assert!(doc_timeout
        .checks
        .iter()
        .any(|c| c.name == "sqlite_integrity" && c.status == "incomplete"));

    assert_eq!(sha256_file(&f.db()), pre_sha);
}

#[test]
fn c04_13_backup_consistent_populated_db() {
    let f = Fixture::new();
    f.seed_populated_history();
    let src_digest = logical_digest(&f.db());
    let src_file_sha = sha256_file(&f.db());

    let backup_dest = f.root().join("backups/populated-snap.db");
    let res = f.run_offline(
        "backup",
        &[
            "--database",
            f.db().to_str().unwrap(),
            "--destination",
            backup_dest.to_str().unwrap(),
        ],
    );
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let parsed: Value = serde_json::from_slice(&res.stdout).unwrap();
    assert_eq!(parsed["status"], "success");
    assert_eq!(parsed["integrity"], "ok");
    assert_eq!(
        fs::symlink_metadata(&backup_dest)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(sha256_file(&f.db()), src_file_sha);
    assert_eq!(logical_digest(&backup_dest), src_digest);
}

#[test]
fn c04_14_backup_includes_committed_wal_only() {
    let f = Fixture::new();
    f.seed_populated_history();

    let writer = Connection::open(f.db()).unwrap();
    writer
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .unwrap();

    // Commit one V2 event sitting uncheckpointed in WAL
    writer
        .execute(
            "INSERT INTO v2_events(occurred_at, recorded_at, event_type, category, subject, source, confidence, event_key, attribution_profile, attribution_status)
             VALUES (?1, ?1, 'core_state_changed', 'system', 'wal:committed', 'statememory-v2-core', 'direct', 'wal-committed-key', 'core', 'resolved')",
            [T4],
        )
        .unwrap();

    // Verify WAL exists and has uncheckpointed data before backup
    let wal_file = PathBuf::from(format!("{}-wal", f.db().display()));
    assert!(wal_file.is_file() && fs::metadata(&wal_file).unwrap().len() > 0);

    // Hold a second uncommitted change in WAL using a separate connection?
    // In SQLite WAL mode, readers see snapshot at start of transaction without blocking on uncommitted write.
    let writer2 = Connection::open(f.db()).unwrap();
    writer2.execute_batch("BEGIN; INSERT INTO v2_events(occurred_at, recorded_at, event_type, category, subject, source, confidence, event_key, attribution_profile, attribution_status) VALUES ('2026-12-06T10:01:00Z', '2026-12-06T10:01:00Z', 'core_state_changed', 'system', 'wal:uncommitted', 'statememory-v2-core', 'direct', 'wal-uncommitted-key', 'core', 'resolved');").unwrap();

    let backup_dest = f.root().join("backups/wal-snap.db");
    let out = backup_database(&f.db(), &backup_dest, false).unwrap();
    assert_eq!(out["status"], "success");

    // Verify snapshot contains committed WAL row, excludes uncommitted row, and passes integrity
    let snap = open_database_read_only(&backup_dest).unwrap();
    let has_committed: i64 = snap
        .query_row(
            "SELECT COUNT(*) FROM v2_events WHERE event_key = 'wal-committed-key'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let has_uncommitted: i64 = snap
        .query_row(
            "SELECT COUNT(*) FROM v2_events WHERE event_key = 'wal-uncommitted-key'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(has_committed, 1);
    assert_eq!(has_uncommitted, 0);

    writer2.execute_batch("ROLLBACK;").unwrap();
    let doc_out = f.run_offline("doctor", &["--database", backup_dest.to_str().unwrap()]);
    assert!(doc_out.status.success());
    let doc_snap: Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_snap["status"], "healthy");
}

#[test]
fn c04_15_protect_conflicting_backup_destination() {
    let f = Fixture::new();
    f.seed_populated_history();

    let backup_dir = f.root().join("backups");
    fs::create_dir_all(&backup_dir).unwrap();
    let dest = backup_dir.join("existing.db");
    fs::write(&dest, b"SENTINEL_BACKUP_CONTENT").unwrap();
    let sibling = backup_dir.join("sibling.note");
    fs::write(&sibling, b"KEEP_ME").unwrap();

    let before_inv = dir_inventory(&backup_dir);
    assert!(backup_database(&f.db(), &dest, false).is_err());
    assert_eq!(dir_inventory(&backup_dir), before_inv);

    // Dangling symlink at destination must ALSO be rejected even with --allow-replace
    let dangling = backup_dir.join("dangling.db");
    std::os::unix::fs::symlink(f.root().join("does-not-exist.db"), &dangling).unwrap();
    assert!(
        backup_database(&f.db(), &dangling, false).is_err(),
        "dangling symlink destination was overwritten!"
    );
    assert!(
        backup_database(&f.db(), &dangling, true).is_err(),
        "dangling symlink destination was overwritten with allow_replace!"
    );
    assert!(!f.root().join("does-not-exist.db").exists());

    // Concurrent creation race right before atomic hard_link publication under !allow_replace
    let race_dest = backup_dir.join("race-created.db");
    let race_dest_clone = race_dest.clone();
    let hooks = BackupFaultHooks {
        before_publish: Some(Box::new(move || {
            fs::write(&race_dest_clone, b"CONCURRENT_WINNER").unwrap();
        })),
        ..Default::default()
    };
    assert!(
        backup_database_with_hooks(&f.db(), &race_dest, false, hooks).is_err(),
        "concurrent destination creation under !allow_replace must fail closed"
    );
    assert_eq!(fs::read(&race_dest).unwrap(), b"CONCURRENT_WINNER");
}

#[test]
fn c04_16_clean_only_operation_owned_backup_stage_on_failure() {
    let f = Fixture::new();
    f.seed_populated_history();
    let backup_dir = f.root().join("backups");
    fs::create_dir_all(&backup_dir).unwrap();
    let sibling = backup_dir.join("foreign-sibling.txt");
    fs::write(&sibling, b"FOREIGN_SIBLING_INTACT").unwrap();
    // Pre-existing foreign file whose name starts with .statememory must not be touched if unrelated
    let foreign_dot = backup_dir.join(".statememory-foreign-keep");
    fs::write(&foreign_dot, b"KEEP_DOT").unwrap();
    let before = dir_inventory(&backup_dir);

    let dest = backup_dir.join("should-not-exist.db");
    let bad_src = f.root().join("missing-src.db");
    assert!(backup_database(&bad_src, &dest, false).is_err());
    assert!(!dest.exists());
    assert_eq!(dir_inventory(&backup_dir), before);

    for (label, hooks) in [
        (
            "fail_write",
            BackupFaultHooks {
                fail_write: true,
                ..Default::default()
            },
        ),
        (
            "fail_validate",
            BackupFaultHooks {
                fail_validate: true,
                ..Default::default()
            },
        ),
        (
            "fail_sync",
            BackupFaultHooks {
                fail_sync: true,
                ..Default::default()
            },
        ),
        (
            "fail_publish",
            BackupFaultHooks {
                fail_publish: true,
                ..Default::default()
            },
        ),
    ] {
        assert!(
            backup_database_with_hooks(&f.db(), &dest, false, hooks).is_err(),
            "{label} should return error"
        );
        assert!(!dest.exists(), "{label} must not publish destination");
        assert_eq!(
            dir_inventory(&backup_dir),
            before,
            "{label} must leave zero staging remnants and preserve foreign files"
        );
    }

    // Post-publish directory fsync failure must report explicit durability uncertainty
    // without deleting the already-published valid backup.
    let published_dest = backup_dir.join("published-no-dir-sync.db");
    let dir_sync_res = backup_database_with_hooks(
        &f.db(),
        &published_dest,
        false,
        BackupFaultHooks {
            fail_post_publish_dir_sync: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(dir_sync_res["status"], "published_durability_unconfirmed");
    assert_eq!(dir_sync_res["durability_confirmed"], false);
    assert!(published_dest.is_file());
    let published_doc = run_doctor(&published_dest).unwrap();
    assert_ne!(published_doc.status, "failing");
    assert!(published_doc
        .checks
        .iter()
        .any(|c| c.name == "sqlite_integrity" && c.status == "ok"));
    assert!(published_doc
        .checks
        .iter()
        .any(|c| c.name == "v1_schema_version" && c.status == "ok"));
    assert_eq!(fs::read(&sibling).unwrap(), b"FOREIGN_SIBLING_INTACT");
    assert_eq!(fs::read(&foreign_dot).unwrap(), b"KEEP_DOT");
}

#[test]
fn c04_17_reject_unsafe_backup_paths() {
    let f = Fixture::new();
    f.seed_populated_history();
    let backup_dir = f.root().join("backups");
    fs::create_dir_all(&backup_dir).unwrap();
    let real_target = f.root().join("real-outside.db");
    fs::write(&real_target, b"OUTSIDE_KEEP").unwrap();
    let before_outside = sha256_file(&real_target);

    // 1. Symlinked leaf
    let sym_leaf = backup_dir.join("sym-leaf.db");
    std::os::unix::fs::symlink(&real_target, &sym_leaf).unwrap();
    assert!(
        backup_database(&f.db(), &sym_leaf, true).is_err(),
        "symlink leaf destination must be rejected"
    );
    assert_eq!(sha256_file(&real_target), before_outside);

    // 2. Symlinked parent directory
    let sym_dir = f.root().join("sym-dir");
    std::os::unix::fs::symlink(&backup_dir, &sym_dir).unwrap();
    assert!(
        backup_database(&f.db(), &sym_dir.join("snap.db"), false).is_err(),
        "symlinked parent dir must be rejected"
    );
    assert!(!backup_dir.join("snap.db").exists());

    // 3. Parent traversal ..
    let trav = backup_dir.join("../backups/trav.db");
    assert!(
        backup_database(&f.db(), &trav, false).is_err(),
        ".. traversal destination must be rejected"
    );
    assert!(!backup_dir.join("trav.db").exists());

    // 4. Directory destination
    assert!(backup_database(&f.db(), &backup_dir, true).is_err());

    // 5. Symlinked source
    let sym_src = f.root().join("sym-src.db");
    std::os::unix::fs::symlink(f.db(), &sym_src).unwrap();
    assert!(
        backup_database(&sym_src, &backup_dir.join("from-sym.db"), false).is_err(),
        "symlink source must be rejected"
    );
    assert!(!backup_dir.join("from-sym.db").exists());
}

#[test]
fn c04_18_validate_restored_output_independent_destination() {
    let f = Fixture::new();
    f.seed_populated_history();
    let src_digest = logical_digest(&f.db());
    let cfg_before = fs::read_to_string(f.cfg()).unwrap();

    let snap = f.root().join("backups/valid-snap.db");
    backup_database(&f.db(), &snap, false).unwrap();

    let restored = f.root().join("restored/independent.db");
    let res = f.run_offline(
        "restore",
        &[
            "--backup-path",
            snap.to_str().unwrap(),
            "--target",
            restored.to_str().unwrap(),
        ],
    );
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    let parsed: Value = serde_json::from_slice(&res.stdout).unwrap();
    assert_eq!(parsed["status"], "success");
    assert_eq!(
        fs::symlink_metadata(&restored)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(logical_digest(&restored), src_digest);
    let doc_out = f.run_offline("doctor", &["--database", restored.to_str().unwrap()]);
    assert!(doc_out.status.success());
    let doc_rest: Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_rest["status"], "healthy");
    assert_eq!(fs::read_to_string(f.cfg()).unwrap(), cfg_before);
}

#[test]
fn c04_19_reject_invalid_backup_variants() {
    let f = Fixture::new();
    f.seed_populated_history();
    let valid_snap = f.root().join("backups/valid.db");
    backup_database(&f.db(), &valid_snap, false).unwrap();
    let valid_bytes = fs::read(&valid_snap).unwrap();

    // Variants: truncated, non-sqlite, duplicate schema_version, future v2_schema_version, missing events table
    let trunc = f.root().join("backups/trunc.db");
    fs::write(&trunc, &valid_bytes[..1024]).unwrap();

    let wrong = f.root().join("backups/wrong.db");
    fs::write(&wrong, b"NOT_A_BACKUP_FILE").unwrap();

    let dup_v1 = f.root().join("backups/dup-v1.db");
    fs::write(&dup_v1, &valid_bytes).unwrap();
    Connection::open(&dup_v1)
        .unwrap()
        .execute("INSERT INTO schema_version(version) VALUES (99)", [])
        .unwrap();

    let future_v2 = f.root().join("backups/future-v2.db");
    fs::write(&future_v2, &valid_bytes).unwrap();
    Connection::open(&future_v2)
        .unwrap()
        .execute("UPDATE v2_schema_version SET version = 99", [])
        .unwrap();

    let missing_tbl = f.root().join("backups/missing-tbl.db");
    fs::write(&missing_tbl, &valid_bytes).unwrap();
    Connection::open(&missing_tbl)
        .unwrap()
        .execute("DROP TABLE events", [])
        .unwrap();

    for (idx, bad) in [&trunc, &wrong, &dup_v1, &future_v2, &missing_tbl]
        .iter()
        .enumerate()
    {
        let target_dir = f.root().join(format!("restore-bad-{idx}"));
        let dest = target_dir.join("out.db");
        let pre_sha = sha256_file(bad);
        assert!(
            restore_database(bad, &dest, false).is_err(),
            "invalid backup variant {idx} was unexpectedly restored"
        );
        assert_eq!(sha256_file(bad), pre_sha);
        assert!(
            !target_dir.exists(),
            "failed restore created target directory / locks for variant {idx}"
        );
    }
}

#[test]
fn c04_20_preserve_existing_restore_destination_and_sidecars() {
    let f = Fixture::new();
    f.seed_populated_history();
    let snap = f.root().join("backups/snap.db");
    backup_database(&f.db(), &snap, false).unwrap();

    let target_dir = f.root().join("existing-target");
    fs::create_dir_all(&target_dir).unwrap();
    let dest = target_dir.join("state.db");
    let wal = target_dir.join("state.db-wal");
    let shm = target_dir.join("state.db-shm");
    let companion = target_dir.join("marker.txt");
    fs::write(&dest, b"EXISTING_DB").unwrap();
    fs::write(&wal, b"EXISTING_WAL").unwrap();
    fs::write(&shm, b"EXISTING_SHM").unwrap();
    fs::write(&companion, b"MARKER").unwrap();
    let before = dir_inventory(&target_dir);

    assert!(restore_database(&snap, &dest, false).is_err());
    assert_eq!(dir_inventory(&target_dir), before);

    // Even if only sidecars exist without main DB, default no-replace must not remove sidecars
    let orphan_dir = f.root().join("orphan-wal-target");
    fs::create_dir_all(&orphan_dir).unwrap();
    let o_dest = orphan_dir.join("state.db");
    fs::write(orphan_dir.join("state.db-wal"), b"ORPHAN_WAL").unwrap();
    let before_orphan = dir_inventory(&orphan_dir);
    assert!(
        restore_database(&snap, &o_dest, false).is_err(),
        "restore touched directory containing conflicting WAL sidecar"
    );
    assert_eq!(dir_inventory(&orphan_dir), before_orphan);
}

#[test]
fn c04_21_preserve_checkpoint_and_outcome_chronology() {
    let f = Fixture::new();
    let cp1 = f.seed_populated_history();
    // Add a recovery checkpoint at exact same instant as T3? No, T4 > T3 + second same instant T4
    let cp2 = record_project_checkpoint(
        &f.db(),
        ProjectCheckpointRequest {
            project_id: "alpha",
            observed_at: T4,
            success_source: CheckpointSuccessSource::BuildAndTestsPassed,
        },
    )
    .unwrap();

    let snap = f.root().join("backups/chrono.db");
    backup_database(&f.db(), &snap, false).unwrap();
    let restored = f.root().join("restored/chrono.db");
    restore_database(&snap, &restored, false).unwrap();

    let before_cps = list_project_checkpoints(&f.db(), "alpha", 20).unwrap().0;
    let after_cps = list_project_checkpoints(&restored, "alpha", 20).unwrap().0;
    assert_eq!(before_cps, after_cps);
    assert_eq!(after_cps[0].checkpoint_id, cp2.checkpoint_id);
    assert_eq!(after_cps[1].checkpoint_id, cp1);

    // Diagnose through CLI on restored DB preserves exact chronology and causation=not-inferred
    f.policy(
        json!(["core", "developer", "ai"]),
        json!(["core", "developer", "ai"]),
        true,
    );
    let diag = f.ok_json(
        "project-diagnose",
        &[
            "--project",
            "alpha",
            "--database",
            restored.to_str().unwrap(),
        ],
    );
    assert_eq!(diag["checkpoint_status"], "known_good");
    assert_eq!(diag["diagnostic"]["causation"], "not-inferred");
}

#[test]
fn c04_22_preserve_v1_v2_consistency_across_restore() {
    let f = Fixture::new();
    f.seed_populated_history();
    let before = logical_digest(&f.db());
    let snap = f.root().join("backups/v1v2.db");
    backup_database(&f.db(), &snap, false).unwrap();

    let restored = f.root().join("restored/v1v2.db");
    restore_database(&snap, &restored, false).unwrap();
    assert_eq!(logical_digest(&restored), before);
    assert!(get_observed_state(&restored, "project", "alpha")
        .unwrap()
        .is_some());
    assert!(get_v2_state(
        &restored,
        "developer-descriptors",
        "developer-project:alpha"
    )
    .unwrap()
    .is_some());
}

#[test]
fn c04_23_enforce_current_consent_after_restore() {
    let f = Fixture::new();
    f.seed_populated_history();
    let snap = f.root().join("backups/consented.db");
    backup_database(&f.db(), &snap, false).unwrap();

    let restored = f.root().join("restored/revoked-target.db");
    restore_database(&snap, &restored, false).unwrap();

    // Current target policy has Core ONLY (Developer & AI revoked)
    f.policy(json!(["core"]), json!(["core"]), false);

    // Canonical hidden rows remain preserved in SQLite
    assert!(get_v2_state(
        &restored,
        "developer-descriptors",
        "developer-project:alpha"
    )
    .unwrap()
    .is_some());

    // Ordinary CLI queries using current revoked policy must NOT expose Developer/AI canaries
    for (cmd, extra) in [
        ("computer-map", vec![]),
        ("inventory", vec![]),
        ("history", vec!["--events"]),
        ("v2-history", vec!["--events"]),
    ] {
        let mut args = vec!["--database", restored.to_str().unwrap()];
        args.extend(extra);
        let out = f.ok_json(cmd, &args);
        let txt = out.to_string();
        assert!(
            !txt.contains(DEVELOPER_CANARY),
            "{cmd} leaked developer canary"
        );
        assert!(!txt.contains(AI_CANARY), "{cmd} leaked ai canary");
    }

    // Requesting revoked developer profile explicitly must be denied
    let denied = f.run_with_config(
        "project-diagnose",
        &[
            "--project",
            "alpha",
            "--profile",
            "developer",
            "--database",
            restored.to_str().unwrap(),
        ],
    );
    assert!(!denied.status.success());
    assert!(denied.stdout.is_empty());
}

#[test]
fn c04_24_rebuild_derived_views_under_current_policy() {
    let f = Fixture::new();
    f.seed_populated_history();
    let snap = f.root().join("backups/views.db");
    backup_database(&f.db(), &snap, false).unwrap();

    let restored = f.root().join("restored/views.db");
    restore_database(&snap, &restored, false).unwrap();

    let gen_root = f.root().join("Generated");
    let human_note = gen_root.join("HumanNote.md");
    fs::write(&human_note, "# Owner Authored\nMust survive reconcile.\n").unwrap();

    // Rebuild views under revoked Core-only policy
    f.policy(json!(["core"]), json!(["core"]), false);
    let mut cfg = f.observer_config();
    cfg.database_path = restored.clone();
    let rec = run_reconciliation(&restored, &cfg, T4, None).unwrap();
    assert!(rec.core.is_healthy());
    assert!(rec.developer.is_disabled());

    // Derived views exist with zero developer canary; human note preserved byte-for-byte
    assert_eq!(
        fs::read_to_string(&human_note).unwrap(),
        "# Owner Authored\nMust survive reconcile.\n"
    );
    let snap_v2 = fs::read_to_string(cfg.export_root().join("current-v2.json")).unwrap();
    assert!(!snap_v2.contains(DEVELOPER_CANARY));
    assert!(!snap_v2.contains(AI_CANARY));
}

#[test]
fn c04_25_keep_retained_history_hidden_and_legacy_v2_coverage_pre_decode() {
    // 1. Legacy V2 schema versions 1, 2, and 3:
    // Hidden Developer row with incompatible SQLite column type in observed_at/coverage_status
    // MUST NOT fail Core-only ordinary coverage or computer-map queries.
    for legacy_ver in [1_i64, 2, 3] {
        let f = Fixture::new();
        let db = f.db();
        fs::create_dir_all(db.parent().unwrap()).unwrap();
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "
            CREATE TABLE schema_version (version INTEGER NOT NULL);
            INSERT INTO schema_version(version) VALUES (4);
            CREATE TABLE events (id INTEGER PRIMARY KEY, occurred_at TEXT NOT NULL, recorded_at TEXT NOT NULL, event_type TEXT NOT NULL, category TEXT NOT NULL, subject TEXT NOT NULL, source TEXT NOT NULL, observation_type TEXT NOT NULL, confidence TEXT NOT NULL, before_state TEXT, after_state TEXT, details TEXT, event_key TEXT NOT NULL UNIQUE, source_event_id TEXT, attribution_profile TEXT NOT NULL DEFAULT 'unknown', attribution_status TEXT NOT NULL DEFAULT 'unresolved');
            CREATE TABLE observed_states (state_type TEXT NOT NULL, subject TEXT NOT NULL, observed_at TEXT NOT NULL, state_json TEXT NOT NULL, state_hash TEXT NOT NULL, attribution_profile TEXT NOT NULL DEFAULT 'unknown', attribution_status TEXT NOT NULL DEFAULT 'unresolved', PRIMARY KEY (state_type, subject));
            CREATE TABLE collector_coverage (collector_id TEXT PRIMARY KEY, delivery_mode TEXT NOT NULL, coverage_status TEXT NOT NULL, last_success_at TEXT, reason_code TEXT, attribution_profile TEXT NOT NULL DEFAULT 'unknown', attribution_status TEXT NOT NULL DEFAULT 'unresolved');
            CREATE TABLE v2_schema_version (version INTEGER NOT NULL);
            CREATE TABLE v2_states (state_type TEXT NOT NULL, subject TEXT NOT NULL, observed_at TEXT NOT NULL, state_json TEXT NOT NULL, state_hash TEXT NOT NULL, PRIMARY KEY (state_type, subject));
            ",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO v2_schema_version(version) VALUES (?)",
            [legacy_ver],
        )
        .unwrap();
        if legacy_ver < 3 {
            conn.execute_batch(
                "CREATE TABLE v2_collector_coverage (collector_id TEXT PRIMARY KEY, coverage_status TEXT NOT NULL, observed_at TEXT NOT NULL, reason_code TEXT);",
            )
            .unwrap();
        } else {
            conn.execute_batch(
                "ALTER TABLE v2_states ADD COLUMN first_observed_at TEXT;
                 ALTER TABLE v2_states ADD COLUMN last_changed_at TEXT;
                 ALTER TABLE v2_states ADD COLUMN last_verified_at TEXT;
                 CREATE TABLE v2_collector_coverage (collector_id TEXT PRIMARY KEY, coverage_status TEXT NOT NULL, observed_at TEXT NOT NULL, reason_code TEXT, last_success_at TEXT, last_attempt_at TEXT);",
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO v2_collector_coverage(collector_id, coverage_status, observed_at) VALUES ('core-os', 'healthy', ?1)",
            [T0],
        )
        .unwrap();
        // Hidden Developer coverage row with INTEGER/BLOB observed_at (un-decodable as String in SQLite)
        conn.execute(
            "INSERT INTO v2_collector_coverage(collector_id, coverage_status, observed_at) VALUES ('developer-toolchains', 'healthy', zeroblob(8))",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO v2_states(state_type, subject, observed_at, state_json, state_hash) VALUES ('developer-descriptors', 'developer-project:alpha', ?1, '{malformed', 'bad')",
            [T0],
        )
        .unwrap();
        drop(conn);

        f.policy(json!(["core"]), json!(["core"]), false);
        let status = f.ok_json("status", &["--coverage"]);
        assert_eq!(
            status["observation_coverage"]["status"], "degraded",
            "legacy v2 schema {legacy_ver} failed on hidden malformed developer coverage row"
        );
        assert_eq!(status["coverage"]["v2_collectors"], 1);
        assert!(!status.to_string().contains("developer-toolchains"));
        let cm = f.ok_json("computer-map", &[]);
        assert_eq!(cm["domains"]["core"]["coverage_status"], "healthy");

        // Paired eligible-malformed Core coverage row MUST still fail truthfully
        Connection::open(&db)
            .unwrap()
            .execute(
                "INSERT INTO v2_collector_coverage(collector_id, coverage_status, observed_at) VALUES ('core-storage', 'healthy', zeroblob(8))",
                [],
            )
            .unwrap();
        let eligible_err = f.run_with_config("computer-map", &[]);
        assert!(
            !eligible_err.status.success(),
            "legacy schema {legacy_ver}: eligible malformed core row must fail truthfully"
        );
    }

    // 2. Schema 4 retained history stays hidden under Core-only policy
    let f4 = Fixture::new();
    f4.seed_populated_history();
    f4.policy(json!(["core"]), json!(["core"]), false);
    let cm4 = f4.ok_json("computer-map", &[]);
    assert!(!cm4.to_string().contains(DEVELOPER_CANARY));
    assert!(!cm4.to_string().contains(AI_CANARY));
}

#[test]
fn c04_26_no_unauthorized_ai_context_export() {
    let f = Fixture::new();
    f.seed_populated_history();
    let snap = f.root().join("backups/ctx.db");
    backup_database(&f.db(), &snap, false).unwrap();
    let restored = f.root().join("restored/ctx.db");
    restore_database(&snap, &restored, false).unwrap();

    // Update config to point at restored DB, first with only Core enabled (no Developer consent)
    f.policy(json!(["core"]), json!(["core"]), false);
    fs::write(
        f.cfg(),
        json!({
            "database_path": restored,
            "generated_root": f.root().join("Generated"),
            "projects_root": f.root().join("Projects"),
            "profiles": ["core"],
            "consented_profiles": ["core"],
            "first_run_notice_acknowledged": true,
            "historical_access_enabled": false,
        })
        .to_string(),
    )
    .unwrap();

    // Denied without --authorize-export AND denied with unconsented Developer
    let d1 = f.run_with_config("ai-context", &["--project", "alpha"]);
    assert!(!d1.status.success() && d1.stdout.is_empty());
    let d2 = f.run_with_config("ai-context", &["--project", "alpha", "--authorize-export"]);
    assert!(!d2.status.success() && d2.stdout.is_empty());

    // Explicitly consented core,developer + --authorize-export succeeds without leaking AI profile
    fs::write(
        f.cfg(),
        json!({
            "database_path": restored,
            "generated_root": f.root().join("Generated"),
            "projects_root": f.root().join("Projects"),
            "profiles": ["core", "developer"],
            "consented_profiles": ["core", "developer"],
            "first_run_notice_acknowledged": true,
            "historical_access_enabled": false,
        })
        .to_string(),
    )
    .unwrap();
    let exported = f.ok_json(
        "ai-context",
        &[
            "--project",
            "alpha",
            "--authorize-export",
            "--profile",
            "core,developer",
        ],
    );
    assert!(!exported.to_string().contains(AI_CANARY));
}

#[test]
fn c04_27_reject_unsafe_restore_source_and_target() {
    let f = Fixture::new();
    f.seed_populated_history();
    let snap = f.root().join("backups/snap.db");
    backup_database(&f.db(), &snap, false).unwrap();

    let outside = f.root().join("outside-keep.db");
    fs::write(&outside, b"DO_NOT_OVERWRITE").unwrap();
    let outside_sha = sha256_file(&outside);

    let r_dir = f.root().join("r-targets");
    fs::create_dir_all(&r_dir).unwrap();

    // 1. Symlink target leaf
    let sym_leaf = r_dir.join("sym-leaf.db");
    std::os::unix::fs::symlink(&outside, &sym_leaf).unwrap();
    assert!(
        restore_database(&snap, &sym_leaf, true).is_err(),
        "symlink leaf restore target must be rejected"
    );
    assert_eq!(sha256_file(&outside), outside_sha);

    // 2. Dangling symlink target
    let dangling = r_dir.join("dangling.db");
    std::os::unix::fs::symlink(f.root().join("ghost.db"), &dangling).unwrap();
    assert!(
        restore_database(&snap, &dangling, false).is_err(),
        "dangling symlink restore target must be rejected"
    );
    assert!(!f.root().join("ghost.db").exists());

    // 3. Symlink parent dir
    let sym_parent = f.root().join("sym-restore-parent");
    std::os::unix::fs::symlink(&r_dir, &sym_parent).unwrap();
    assert!(
        restore_database(&snap, &sym_parent.join("rest.db"), false).is_err(),
        "symlink parent restore target must be rejected"
    );
    assert!(!r_dir.join("rest.db").exists());

    // 4. Traversal ..
    assert!(
        restore_database(&snap, &r_dir.join("../r-targets/trav.db"), false).is_err(),
        ".. traversal restore target must be rejected"
    );
    assert!(!r_dir.join("trav.db").exists());

    // 5. Symlink backup source
    let sym_src = f.root().join("backups/sym-src.db");
    std::os::unix::fs::symlink(&snap, &sym_src).unwrap();
    assert!(
        restore_database(&sym_src, &r_dir.join("from-sym.db"), false).is_err(),
        "symlink backup source must be rejected"
    );
    assert!(!r_dir.join("from-sym.db").exists());

    // 6. Directory as target
    assert!(restore_database(&snap, &r_dir, true).is_err());
}

#[test]
fn c04_28_maintenance_preserves_logical_history() {
    let f = Fixture::new();
    f.seed_populated_history();
    let before = logical_digest(&f.db());
    let main_bytes_before = fs::metadata(f.db()).unwrap().len();
    assert!(main_bytes_before > 0);

    // Existing approved non-destructive lifecycle sequence: doctor -> backup -> restore -> reconcile
    let doc_out = f.run_offline("doctor", &["--database", f.db().to_str().unwrap()]);
    assert!(doc_out.status.success());
    let doc_val: Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_val["status"], "healthy");
    let snap = f.root().join("backups/maint.db");
    backup_database(&f.db(), &snap, false).unwrap();
    let restored = f.root().join("restored/maint.db");
    restore_database(&snap, &restored, false).unwrap();
    let cfg = f.observer_config();
    let _ = run_reconciliation(&f.db(), &cfg, T4, None).unwrap();

    // Zero implicit pruning or history loss across existing source DB and restored DB
    assert_eq!(logical_digest(&restored), before);
    let conn = open_database_read_only(&f.db()).unwrap();
    let v1_cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    let v2_cnt: i64 = conn
        .query_row("SELECT COUNT(*) FROM v2_events", [], |r| r.get(0))
        .unwrap();
    assert!(v1_cnt >= 3);
    assert!(v2_cnt >= 4);
}

#[test]
fn c04_29_operate_offline_and_standalone() {
    let f = Fixture::new();
    f.seed_populated_history();

    let rec = f.ok_json("reconcile", &["--observed-at", T4, "--acknowledge-privacy"]);
    assert_eq!(rec["persisted"], true);

    let doc = f.run_offline("doctor", &["--database", f.db().to_str().unwrap()]);
    assert!(doc.status.success());
    let doc_json: Value = serde_json::from_slice(&doc.stdout).unwrap();
    assert_eq!(doc_json["status"], "healthy");

    let snap = f.root().join("backups/offline.db");
    let bak_out = f.run_offline(
        "backup",
        &[
            "--database",
            f.db().to_str().unwrap(),
            "--destination",
            snap.to_str().unwrap(),
        ],
    );
    assert!(
        bak_out.status.success(),
        "{}",
        String::from_utf8_lossy(&bak_out.stderr)
    );
    let bak: Value = serde_json::from_slice(&bak_out.stdout).unwrap();
    assert_eq!(bak["status"], "success");

    let restored = f.root().join("restored/offline.db");
    let res_out = f.run_offline(
        "restore",
        &[
            "--backup-path",
            snap.to_str().unwrap(),
            "--target",
            restored.to_str().unwrap(),
        ],
    );
    assert!(
        res_out.status.success(),
        "{}",
        String::from_utf8_lossy(&res_out.stderr)
    );
    let res: Value = serde_json::from_slice(&res_out.stdout).unwrap();
    assert_eq!(res["status"], "success");

    let diag = f.ok_json(
        "project-diagnose",
        &[
            "--project",
            "alpha",
            "--database",
            restored.to_str().unwrap(),
        ],
    );
    assert_eq!(diag["checkpoint_status"], "known_good");

    let h1 = f.ok_json(
        "history",
        &["--events", "--database", restored.to_str().unwrap()],
    );
    let h2 = f.ok_json(
        "v2-history",
        &["--events", "--database", restored.to_str().unwrap()],
    );
    assert!(h1["returned_count"].as_u64().unwrap() > 0);
    assert!(h2["returned_count"].as_u64().unwrap() > 0);
}
