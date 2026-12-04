//! Disposable runtime/descriptor fixtures only; no owner environment sampling.
use serde_json::{json, Value};
use statememory::{
    collectors::{runtime::CollectorResult, toolchain::collect_toolchain_context},
    coverage::{CoverageRecord, CoverageStatus, DeliveryMode},
    runtime_identity::{reconcile_runtime_evidence, runtime_subject},
    storage::{initialize_database, put_collector_coverage, put_observed_state},
};
use std::path::Path;
use tempfile::tempdir;
const A: &str = "2026-12-04T00:00:00Z";
fn seed(db: &Path) {
    initialize_database(db).unwrap();
    for id in [
        "projects",
        "path",
        "nvm",
        "uv",
        "rustup",
        "project-python-environments",
        "project-descriptors",
    ] {
        put_collector_coverage(
            db,
            &CoverageRecord::new(
                id,
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some(A.into()),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    }
}
fn runtime(root: &str, source: &str, version: &str) -> Value {
    json!({"kind":"python","name":"python3","version":version,"manager":if source=="project-venv"{"venv"}else{"uv"},"scope":"user","source":source,"install_root":root,"executable_path":format!("{root}/bin/python"),"real_path":format!("{root}/bin/python"),"project":null,"active_on_path":true,"probe_status":null})
}
fn put_runtime(db: &Path, state: &Value) {
    put_observed_state(db, "runtime", &runtime_subject(state), A, state).unwrap();
}
fn request(db: &Path, requirement: &str) {
    put_observed_state(db,"project_environment","demo",A,&json!({"project":"demo","descriptors":[{"path":if requirement.starts_with("=="){"pyproject.toml"}else{".python-version"},"sha256":"a".repeat(64),"requirements":{"python":requirement}}]})).unwrap();
}
fn result(db: &Path, root: &Path) -> statememory::collectors::toolchain::ToolchainCollectorResult {
    collect_toolchain_context(db, Some(&root.join("absent-mise"))).unwrap()
}
fn comparison(db: &Path, root: &Path) -> Value {
    result(db, root)
        .evidence
        .into_iter()
        .find(|e| e.state_type == "developer-toolchain-project-request")
        .unwrap()
        .state["runtime_relationship"]
        .clone()
}
#[test]
fn r06_manager_merge_preserves_failed_path_probe() {
    let mut path = runtime("/fixture/python", "path", "");
    path["version"] = Value::Null;
    path["probe_status"] = json!("probe-failed");
    let manager = runtime("/fixture/python", "uv", "Python 3.12.1");
    let rows = reconcile_runtime_evidence(
        &[path],
        &[CollectorResult {
            collector_id: "uv".into(),
            complete: true,
            status: None,
            states: vec![manager],
        }],
    );
    assert_eq!(rows[0]["probe_status"], "probe-failed");
}
#[test]
fn r06_identical_versions_keep_distinct_installation_relationships() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.12.1"));
    put_runtime(&db, &runtime("/fixture/b", "uv", "Python 3.12.1"));
    let rows = result(&db, t.path())
        .evidence
        .into_iter()
        .filter(|e| e.state_type == "developer-toolchain-manager-installed")
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].state["runtime_ref"], rows[1].state["runtime_ref"]);
}
#[test]
fn r06_exact_declared_version_compatible_without_causation() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.12.1"));
    request(&db, "3.12.1");
    let c = comparison(&db, t.path());
    assert_eq!(c["status"], "observed_compatible");
    assert_eq!(c["association"], "observed_process_path");
    assert_eq!(c["causation"], "not-inferred");
    assert!(c["runtime_refs"][0]
        .as_str()
        .unwrap()
        .starts_with("runtime-ref:"));
    assert!(!c.to_string().contains("/fixture"));
}
#[test]
fn r06_exact_incompatible_version_is_observation_only() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.13.1"));
    request(&db, "==3.12.1");
    assert_eq!(comparison(&db, t.path())["status"], "observed_incompatible");
}
#[test]
fn r06_ranges_aliases_and_partial_versions_are_unsupported() {
    for req in [
        ">=3.12,<4",
        "3.12",
        "stable",
        "*",
        "^3.12.1",
        "3.12.1 || 3.13.1",
    ] {
        let t = tempdir().unwrap();
        let db = t.path().join("db");
        seed(&db);
        put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.12.1"));
        request(&db, req);
        assert_eq!(
            comparison(&db, t.path())["status"],
            "unsupported_requirement"
        );
    }
}
#[test]
fn r06_multiple_plausible_environments_are_ambiguous() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    for p in ["/fixture/a", "/fixture/b"] {
        let mut s = runtime(p, "project-venv", "Python 3.12.1");
        s["project"] = json!("demo");
        put_runtime(&db, &s);
    }
    request(&db, "3.12.1");
    assert_eq!(comparison(&db, t.path())["status"], "ambiguous_association");
}
#[test]
fn r06_failed_runtime_is_unavailable_even_with_retained_version() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    let mut s = runtime("/fixture/a", "uv", "Python 3.12.1");
    s["probe_status"] = json!("probe-failed");
    put_runtime(&db, &s);
    request(&db, "3.12.1");
    assert_eq!(comparison(&db, t.path())["status"], "runtime_unavailable");
}
#[test]
fn r06_inactive_runtime_is_not_claimed_project_selection() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    let mut s = runtime("/fixture/a", "uv", "Python 3.12.1");
    s["active_on_path"] = json!(false);
    put_runtime(&db, &s);
    request(&db, "3.12.1");
    assert_eq!(
        comparison(&db, t.path())["status"],
        "declared_without_verified_runtime"
    );
}
#[test]
fn r06_hidden_malformed_runtime_cannot_interfere() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.12.1"));
    request(&db, "3.12.1");
    let before = comparison(&db, t.path());
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute("INSERT INTO observed_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('runtime','hidden',?1,'malformed','fixture','work','resolved')",[A]).unwrap();
    assert_eq!(comparison(&db, t.path()), before);
}

#[test]
fn r06_unauthorized_environment_link_is_rejected_before_execution() {
    let t = tempdir().unwrap();
    let project = t.path().join("projects/demo");
    let outside = t.path().join("outside");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(outside.join("bin")).unwrap();
    let marker = t.path().join("executed");
    let executable = outside.join("bin/python");
    std::fs::write(
        &executable,
        format!(
            "#!/bin/sh\nprintf leaked > '{}'\nprintf 'Python 3.12.1\\n'\n",
            marker.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink(&outside, project.join(".venv")).unwrap();
    let rows = statememory::collectors::runtime::collect_project_python_environments(
        &[json!({"name":"demo","path":project})],
        &[".venv".into()],
    );
    assert!(!marker.exists(), "unauthorized environment executed");
    assert!(!rows.complete);
    assert!(rows.states.is_empty());
}

const B: &str = "2026-12-04T00:01:00Z";
const C: &str = "2026-12-04T00:02:00Z";
fn scan(db: &Path, t: &Path, stamp: &str) -> statememory::toolchain_scan::ToolchainScanResult {
    statememory::toolchain_scan::run_toolchain_scan(db, stamp, Some(&t.join("absent-mise")))
        .unwrap()
}
fn request_row(db: &Path) -> statememory::v2_storage::V2StateRecord {
    statememory::v2_storage::list_v2_states(db, "developer-toolchain-project-request")
        .unwrap()
        .pop()
        .unwrap()
}
#[test]
fn r06_partial_comparison_preserves_clock_and_recovery_is_not_change() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    let mut rt = runtime("/fixture/a", "uv", "Python 3.12.1");
    put_runtime(&db, &rt);
    request(&db, "3.12.1");
    scan(&db, t.path(), A);
    let before = request_row(&db);
    rt["probe_status"] = json!("probe-failed");
    put_runtime(&db, &rt);
    let failed = scan(&db, t.path(), B);
    let after = request_row(&db);
    assert_eq!(after.last_verified_at, before.last_verified_at);
    assert_eq!(
        after.state["runtime_relationship"]["status"],
        "runtime_unavailable"
    );
    assert_eq!(failed.changes, 0);
    rt["probe_status"] = Value::Null;
    put_runtime(&db, &rt);
    assert_eq!(scan(&db, t.path(), C).changes, 0);
    assert_eq!(request_row(&db).last_verified_at.as_deref(), Some(C));
}
#[test]
fn r06_runtime_upgrade_preserves_relationship_subject_and_is_changed() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    let mut rt = runtime("/fixture/a", "uv", "Python 3.12.1");
    put_runtime(&db, &rt);
    request(&db, "3.12.1");
    scan(&db, t.path(), A);
    let before =
        statememory::v2_storage::list_v2_states(&db, "developer-toolchain-manager-installed")
            .unwrap();
    rt["version"] = json!("Python 3.13.1");
    put_runtime(&db, &rt);
    let result = scan(&db, t.path(), B);
    let after =
        statememory::v2_storage::list_v2_states(&db, "developer-toolchain-manager-installed")
            .unwrap();
    assert_eq!(before[0].subject, after[0].subject);
    assert_eq!(after.len(), 1);
    assert!(result.changes > 0);
    assert_eq!(
        request_row(&db).state["runtime_relationship"]["status"],
        "observed_incompatible"
    );
}
#[test]
fn r06_hidden_v2_predecessor_does_not_enter_relationship_before_state() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.12.1"));
    request(&db, "3.12.1");
    scan(&db, t.path(), A);
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute("UPDATE v2_states SET attribution_profile='work',state_json='malformed' WHERE state_type='developer-toolchain-project-request'",[]).unwrap();
    scan(&db, t.path(), B);
    assert_eq!(
        request_row(&db).state["runtime_relationship"]["status"],
        "observed_compatible"
    );
}
#[test]
fn r06_hidden_coverage_cannot_authorize_comparison() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.12.1"));
    request(&db, "3.12.1");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute("UPDATE collector_coverage SET attribution_profile='work',coverage_status='malformed' WHERE collector_id='path'",[]).unwrap();
    assert_eq!(comparison(&db, t.path())["status"], "runtime_unavailable");
}

fn rooted(projects: &[Value], names: &[String], root: &Path, bases: &[Value]) -> CollectorResult {
    statememory::collectors::runtime::collect_project_python_environments_rooted_guarded(
        projects,
        names,
        root,
        bases,
        || true,
    )
}
fn env_fixture(t: &Path) -> (std::path::PathBuf, std::path::PathBuf, Value, Value) {
    let root = t.join("projects");
    let project = root.join("demo");
    let base = t.join("base/python");
    std::fs::create_dir_all(base.parent().unwrap()).unwrap();
    std::fs::write(&base, "synthetic-runtime-no-execution").unwrap();
    std::fs::create_dir_all(project.join(".venv/bin")).unwrap();
    std::fs::write(
        project.join(".venv/pyvenv.cfg"),
        "version = 3.12.1\nhome = PRIVATE_ENVIRONMENT_CANARY\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(&base, project.join(".venv/bin/python")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut runtime = runtime(
        base.parent().unwrap().to_str().unwrap(),
        "uv",
        "Python 3.12.1",
    );
    runtime["real_path"] = json!(base);
    (
        root,
        project.clone(),
        json!({"name":"demo","path":project}),
        runtime,
    )
}
#[test]
fn r06_project_local_uv_base_relationship_without_execution() {
    let t = tempdir().unwrap();
    let (root, _, p, b) = env_fixture(t.path());
    let rows = rooted(&[p], &[".venv".into()], &root, &[b]);
    assert!(rows.complete);
    assert_eq!(rows.states.len(), 1);
    assert_eq!(rows.states[0]["version"], "Python 3.12.1");
    assert_eq!(rows.states[0]["environment_scope"], "project_local");
    assert!(rows.states[0]["environment_ref"]
        .as_str()
        .unwrap()
        .starts_with("environment-ref:"));
    assert!(!format!("{:?}", rows).contains("PRIVATE_ENVIRONMENT_CANARY"));
}
#[test]
fn r06_authorized_shared_aliases_deduplicate_and_preserve_environment_ref() {
    let t = tempdir().unwrap();
    let (root, project, p, b) = env_fixture(t.path());
    let shared = root.join("shared");
    std::fs::rename(project.join(".venv"), &shared).unwrap();
    for alias in [".venv", "venv"] {
        std::os::unix::fs::symlink(&shared, project.join(alias)).unwrap();
    }
    let rows = rooted(&[p], &[".venv".into(), "venv".into()], &root, &[b]);
    assert!(rows.complete);
    assert_eq!(rows.states.len(), 1);
    assert_eq!(
        rows.states[0]["environment_scope"],
        "shared_authorized_root"
    );
}
#[test]
fn r06_shared_environment_has_same_ref_across_projects_and_distinct_project_runtime_ids() {
    let t = tempdir().unwrap();
    let (root, project, p, b) = env_fixture(t.path());
    let other = root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::os::unix::fs::symlink(project.join(".venv"), other.join(".venv")).unwrap();
    let rows = rooted(
        &[p, json!({"name":"other","path":other})],
        &[".venv".into()],
        &root,
        &[b],
    );
    assert_eq!(rows.states.len(), 2);
    assert_eq!(
        rows.states[0]["environment_ref"],
        rows.states[1]["environment_ref"]
    );
    assert_ne!(
        runtime_subject(&rows.states[0]),
        runtime_subject(&rows.states[1])
    );
}
#[test]
fn r06_production_metadata_path_never_executes_project_script() {
    let t = tempdir().unwrap();
    let (root, project, p, _) = env_fixture(t.path());
    let exe = project.join(".venv/bin/python");
    std::fs::remove_file(&exe).unwrap();
    let marker = t.path().join("executed");
    std::fs::write(
        &exe,
        format!("#!/bin/sh\nprintf yes > '{}'\n", marker.display()),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let rows = rooted(&[p], &[".venv".into()], &root, &[]);
    assert!(!marker.exists());
    assert!(!rows.complete);
    assert!(rows.states[0]["version"].is_null());
    assert_eq!(rows.states[0]["probe_status"], "probe-error");
}
#[test]
fn r06_unreadable_metadata_is_incomplete_but_authoritative_removal_is_empty() {
    let t = tempdir().unwrap();
    let (root, project, p, b) = env_fixture(t.path());
    std::fs::write(project.join(".venv/pyvenv.cfg"), [255]).unwrap();
    let failed = rooted(
        std::slice::from_ref(&p),
        &[".venv".into()],
        &root,
        std::slice::from_ref(&b),
    );
    assert!(!failed.complete);
    assert!(failed.states.is_empty());
    std::fs::remove_dir_all(project.join(".venv")).unwrap();
    let removed = rooted(&[p], &[".venv".into()], &root, &[b]);
    assert!(removed.complete);
    assert!(removed.states.is_empty());
}
#[test]
fn r06_project_requirement_without_runtime_is_not_claimed_absent() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    request(&db, "3.12.1");
    assert_eq!(
        comparison(&db, t.path())["status"],
        "declared_without_verified_runtime"
    );
}
#[test]
fn r06_missing_project_interpreter_is_explicit() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    let mut s = runtime("/fixture/a", "project-venv", "");
    s["project"] = json!("demo");
    s["version"] = Value::Null;
    s["probe_status"] = json!("probe-missing");
    put_runtime(&db, &s);
    request(&db, "3.12.1");
    assert_eq!(
        comparison(&db, t.path())["status"],
        "missing_required_runtime"
    );
}
#[test]
fn r06_initial_unavailable_comparison_has_no_verification_clock() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    let mut s = runtime("/fixture/a", "uv", "Python 3.12.1");
    s["probe_status"] = json!("probe-failed");
    put_runtime(&db, &s);
    request(&db, "3.12.1");
    scan(&db, t.path(), A);
    assert_eq!(request_row(&db).last_verified_at, None);
}
#[test]
fn r06_path_order_aliases_and_inactive_installations_preserve_native_contract() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempdir().unwrap();
    let first = t.path().join("one");
    let second = t.path().join("two");
    for (root, v) in [(&first, "3.12.1"), (&second, "3.13.1")] {
        std::fs::create_dir_all(root).unwrap();
        let p = root.join("python3");
        std::fs::write(&p, format!("#!/bin/sh\nprintf 'Python {v}\\n'\n")).unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let spec = &statememory::collectors::runtime::DEFAULT_RUNTIME_SPECS[1..2];
    let a = statememory::collectors::runtime::scan_path_runtimes(
        spec,
        Some(
            std::env::join_paths([&first, &second])
                .unwrap()
                .to_str()
                .unwrap(),
        ),
    );
    let b = statememory::collectors::runtime::scan_path_runtimes(
        spec,
        Some(
            std::env::join_paths([&second, &first])
                .unwrap()
                .to_str()
                .unwrap(),
        ),
    );
    assert_eq!(a.len(), 2);
    assert_eq!(b.len(), 2);
    assert!(a
        .iter()
        .any(|s| s["version"] == "Python 3.12.1" && s["active_on_path"] == true));
    assert!(b
        .iter()
        .any(|s| s["version"] == "Python 3.13.1" && s["active_on_path"] == true));
    assert_eq!(
        a.iter()
            .map(runtime_subject)
            .collect::<std::collections::BTreeSet<_>>(),
        b.iter().map(runtime_subject).collect()
    );
}

#[test]
fn r06_unrelated_disabled_venv_does_not_hide_node_path() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    let mut n = runtime("/fixture/node", "uv", "v22.0.0");
    n["kind"] = json!("node");
    n["name"] = json!("node");
    put_runtime(&db, &n);
    put_observed_state(
        &db,
        "project_environment",
        "demo",
        A,
        &json!({"descriptors":[{"path":"package.json","requirements":{"node":"22.0.0"}}]}),
    )
    .unwrap();
    put_collector_coverage(
        &db,
        &CoverageRecord::new(
            "project-python-environments",
            DeliveryMode::Periodic,
            CoverageStatus::Unavailable,
            None,
            Some("disabled".into()),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(comparison(&db, t.path())["status"], "observed_compatible");
}
#[test]
fn r06_missing_current_project_interpreter_is_visible_during_partial_inventory() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    let mut s = runtime("/fixture/venv", "project-venv", "");
    s["project"] = json!("demo");
    s["version"] = Value::Null;
    s["probe_status"] = json!("probe-missing");
    s["environment_metadata_status"] = json!("observed");
    put_runtime(&db, &s);
    request(&db, "3.12.1");
    put_collector_coverage(
        &db,
        &CoverageRecord::new(
            "project-python-environments",
            DeliveryMode::Periodic,
            CoverageStatus::Degraded,
            Some(A.into()),
            Some("probe-missing".into()),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        comparison(&db, t.path())["status"],
        "missing_required_runtime"
    );
}
#[test]
fn r06_manager_raw_enumeration_cap_cannot_certify_absence() {
    let t = tempdir().unwrap();
    let root = t.path().join("uv");
    std::fs::create_dir_all(&root).unwrap();
    for i in 0..257 {
        std::fs::write(root.join(format!("entry{i}")), "fixture").unwrap();
    }
    let r = statememory::collectors::runtime::collect_uv_pythons(
        &statememory::config::ProvenanceConfig {
            uv_root: Some(root),
            ..Default::default()
        },
    );
    assert!(!r.complete);
}
#[test]
fn r06_rustup_cargo_escape_is_not_executed() {
    let t = tempdir().unwrap();
    let root = t.path().join("rustup");
    let bin = root.join("toolchains/stable/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let marker = t.path().join("escaped");
    let outside = t.path().join("outside-cargo");
    std::fs::write(
        &outside,
        format!(
            "#!/bin/sh\nprintf yes > '{}'\nprintf 'cargo 1.90.0\\n'\n",
            marker.display()
        ),
    )
    .unwrap();
    std::fs::write(bin.join("rustc"), "#!/bin/sh\nprintf 'rustc 1.90.0\\n'\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    for f in [&outside, &bin.join("rustc")] {
        std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::os::unix::fs::symlink(outside, bin.join("cargo")).unwrap();
    let r = statememory::collectors::runtime::collect_rustup_toolchains(
        &statememory::config::ProvenanceConfig {
            rustup_root: Some(root),
            ..Default::default()
        },
    );
    assert!(!marker.exists());
    assert!(!r.complete);
}
#[test]
fn r06_rooted_bin_link_is_rejected_without_enumeration() {
    let t = tempdir().unwrap();
    let (root, project, p, b) = env_fixture(t.path());
    std::fs::remove_dir_all(project.join(".venv/bin")).unwrap();
    let outside = t.path().join("outside-bin");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(b["real_path"].as_str().unwrap(), outside.join("python")).unwrap();
    std::os::unix::fs::symlink(outside, project.join(".venv/bin")).unwrap();
    let rows = rooted(&[p], &[".venv".into()], &root, &[b]);
    assert!(!rows.complete);
    assert!(rows.states.is_empty());
}

fn config(t: &Path, db: &Path) -> statememory::config::ObserverConfig {
    use statememory::{
        config::{ObserverConfig, ProfileSelection},
        profile::Profile,
    };
    ObserverConfig {
        database_path: db.into(),
        projects_root: t.join("projects"),
        generated_root: t.join("generated"),
        project_metadata_path: t.join("projects.json"),
        provenance: Default::default(),
        profiles: vec![Profile::Developer],
        profile_selection: ProfileSelection::Explicit(vec![Profile::Developer]),
        first_run_notice_acknowledged: true,
        consented_profiles: Some(vec![Profile::Developer]),
        historical_access_enabled: false,
        config_path: None,
        admitted_source_bytes: None,
        policy_revision: 0,
    }
}
#[test]
fn r06_manifest_relationship_views_and_scoped_interfaces() {
    use statememory::profile::Profile;
    let t = tempdir().unwrap();
    let db = t.path().join("state/db");
    seed(&db);
    put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.12.1"));
    request(&db, "3.12.1");
    scan(&db, t.path(), A);
    let mut cfg = config(t.path(), &db);
    statememory::reconcile::refresh_visibility_projections(&cfg, B).unwrap();
    for file in [
        "Systems/Runtime Relationships.md",
        "Systems/runtime-relationships.json",
    ] {
        let text = std::fs::read_to_string(cfg.generated_root.join(file))
            .expect("runtime relationship view missing");
        assert!(text.contains("observed_compatible"));
        assert!(text.contains("runtime-ref:"));
        assert!(!text.contains("/fixture"));
    }
    let records =
        statememory::v2_storage::read_scoped_v2_evidence(&db, &[Profile::Developer]).unwrap();
    assert!(statememory::evidence_protocol::build_evidence_preview(
        records,
        &[Profile::Developer],
        B
    )
    .unwrap()
    .to_string()
    .contains("observed_compatible"));
    let map = statememory::computer_map::build_computer_map_with_options(
        &db,
        &statememory::computer_map::ComputerMapOptions {
            profiles: Some(vec![Profile::Developer]),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(map.to_string().contains("runtime_relationship"));
    cfg.profiles.clear();
    statememory::reconcile::refresh_visibility_projections(&cfg, C).unwrap();
    assert!(!cfg
        .generated_root
        .join("Systems/runtime-relationships.json")
        .exists());
    assert!(
        !statememory::v2_storage::list_v2_states(&db, "developer-toolchain-project-request")
            .unwrap()
            .is_empty()
    );
}
#[test]
fn r06_existing_checkpoint_identity_and_descriptor_history_are_unchanged() {
    use statememory::checkpoints::*;
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    put_observed_state(
        &db,
        "project",
        "demo",
        A,
        &json!({"name":"demo","path":"/fixture/demo","types":["python"]}),
    )
    .unwrap();
    put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.12.1"));
    request(&db, "3.12.1");
    let cp = record_project_checkpoint(
        &db,
        ProjectCheckpointRequest {
            project_id: "demo",
            observed_at: A,
            success_source: CheckpointSuccessSource::ExplicitUser,
        },
    )
    .unwrap();
    let original = cp.clone();
    scan(&db, t.path(), B);
    assert_eq!(
        get_project_checkpoint(&db, &cp.checkpoint_id).unwrap(),
        Some(original.clone())
    );
    assert!(!compare_project_to_checkpoint(&db, &cp).unwrap().changed);
    request(&db, "3.13.1");
    assert!(
        compare_project_to_checkpoint(&db, &cp)
            .unwrap()
            .project_environment_changed
    );
    assert_eq!(
        get_project_checkpoint(&db, &cp.checkpoint_id).unwrap(),
        Some(original)
    );
}

#[test]
fn r06_requirement_private_canary_is_opaque_in_ordinary_relationship() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    request(&db, "PRIVATE_REQUIREMENT_CANARY");
    let r = result(&db, t.path());
    assert!(!format!("{:?}", r.evidence).contains("PRIVATE_REQUIREMENT_CANARY"));
    assert_eq!(
        comparison(&db, t.path())["status"],
        "unsupported_requirement"
    );
}
#[test]
fn r06_unknown_runtime_version_recovery_is_enrichment_not_configuration_change() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempdir().unwrap();
    let db = t.path().join("state/db");
    let mut cfg = config(t.path(), &db);
    std::fs::create_dir_all(&cfg.projects_root).unwrap();
    cfg.provenance = statememory::config::ProvenanceConfig {
        nvm_enabled: false,
        uv_enabled: false,
        rustup_enabled: false,
        project_environments_enabled: false,
        project_descriptors: false,
        ..Default::default()
    };
    let bin = t.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let node = bin.join("node");
    std::fs::write(&node, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
    let specs = &statememory::collectors::runtime::DEFAULT_RUNTIME_SPECS[2..3];
    statememory::scan::run_scan_with_specs(&db, &cfg, A, bin.to_str(), specs).unwrap();
    std::fs::write(&node, "#!/bin/sh\nprintf 'v22.0.0\\n'\n").unwrap();
    let r = statememory::scan::run_scan_with_specs(&db, &cfg, B, bin.to_str(), specs).unwrap();
    assert_eq!(r.changes, 0);
    assert_eq!(
        statememory::storage::list_observed_states(&db, "runtime").unwrap()[0].1["version"],
        "v22.0.0"
    );
}

#[test]
fn r06_exact_bound_legacy_subject_survives_identical_sibling_addition() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    statememory::v2_storage::initialize_v2_extension(&db).unwrap();
    let a = runtime("/fixture/a", "uv", "Python 3.12.1");
    put_runtime(&db, &a);
    statememory::v2_observation::record_v2_observation(&db,"developer-toolchain-manager-installed","legacy-subject",&json!({"installed":true,"scope":"user","source":"v1-runtime-manager","name":"python3","manager":"uv","version":"Python 3.12.1"}),A,"toolchain","toolchain_state_discovered","toolchain_state_changed","statememory-v2-toolchain",&[]).unwrap();
    scan(&db, t.path(), B);
    let bound = statememory::v2_storage::get_v2_state(
        &db,
        "developer-toolchain-manager-installed",
        "legacy-subject",
    )
    .unwrap()
    .unwrap();
    assert!(bound["runtime_ref"].is_string());
    put_runtime(&db, &runtime("/fixture/b", "uv", "Python 3.12.1"));
    scan(&db, t.path(), C);
    assert!(statememory::v2_storage::get_v2_state(
        &db,
        "developer-toolchain-manager-installed",
        "legacy-subject"
    )
    .unwrap()
    .is_some());
    assert_eq!(
        statememory::v2_storage::list_v2_states(&db, "developer-toolchain-manager-installed")
            .unwrap()
            .len(),
        2
    );
}
#[test]
fn r06_invalid_python_selector_syntax_is_not_reported_compatible() {
    let t = tempdir().unwrap();
    let db = t.path().join("db");
    seed(&db);
    put_runtime(&db, &runtime("/fixture/a", "uv", "Python 3.12.1"));
    request(&db, "=3.12.1");
    assert_eq!(
        comparison(&db, t.path())["status"],
        "unsupported_requirement"
    );
}

#[test]
fn r06_approved_path_alias_to_managed_runtime_does_not_duplicate_relationship() {
    let managed = runtime("/fixture/custom-manager/a", "uv", "Python 3.12.1");
    let mut path = managed.clone();
    path["manager"] = json!("path");
    path["source"] = json!("path");
    path["install_root"] = json!("/fixture/aliases");
    let rows = reconcile_runtime_evidence(
        &[path],
        &[CollectorResult {
            collector_id: "uv".into(),
            complete: true,
            status: None,
            states: vec![managed],
        }],
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["source"], "uv");
    assert_eq!(rows[0]["active_on_path"], true);
}
