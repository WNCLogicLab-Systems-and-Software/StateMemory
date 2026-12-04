//! CS01: actual rooted collector against disposable metadata, never owner environments.
use serde_json::{json, Value};
use statememory::collectors::runtime::{
    collect_project_python_environments_rooted_guarded, CollectorResult,
};
use std::path::{Path, PathBuf};
use tempfile::{tempdir, TempDir};
struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    project: PathBuf,
    base: Value,
}
impl Fixture {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempdir().unwrap();
        let root = temp.path().join("projects");
        let project = root.join("demo");
        std::fs::create_dir_all(project.join(".venv/bin")).unwrap();
        let base = temp.path().join("base-python");
        std::fs::write(&base, "synthetic-not-executed").unwrap();
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink(&base, project.join(".venv/bin/python")).unwrap();
        let base =
            json!({"kind":"python","real_path":base,"version":"Python 3.12.1","probe_status":null});
        Self {
            _temp: temp,
            root,
            project,
            base,
        }
    }
    fn cfg(&self, bytes: &[u8]) {
        std::fs::write(self.project.join(".venv/pyvenv.cfg"), bytes).unwrap();
    }
    fn collect(&self) -> CollectorResult {
        collect_project_python_environments_rooted_guarded(
            &[json!({"name":"demo","path":self.project})],
            &[".venv".into()],
            &self.root,
            std::slice::from_ref(&self.base),
            || true,
        )
    }
    fn missing_alias(&self) {
        std::fs::remove_file(self.project.join(".venv/bin/python")).unwrap();
    }
}
fn rejected(f: &Fixture, reason: &str) {
    let rows = f.collect();
    assert!(
        !rows.complete,
        "invalid metadata must not establish completeness: {rows:?}"
    );
    assert!(
        rows.states.is_empty(),
        "invalid metadata must not establish runtime/missing authority: {rows:?}"
    );
    assert_eq!(rows.status.as_deref(), Some(reason));
}
#[test]
fn c1_supported_cpython_uv_and_minimal_home_need_no_optional_fields() {
    for cfg in ["home = PRIVATE_CFG_CANARY\n", "home = PRIVATE_CFG_CANARY\ninclude-system-site-packages = false\nversion = 3.12.1\nexecutable = PRIVATE_CFG_CANARY\ncommand = PRIVATE_CFG_CANARY = arbitrary\n", "# generated\n home = PRIVATE_CFG_CANARY\nimplementation = CPython\nversion_info = 3.12.1\nuv = 0.9.0\ninclude-system-site-packages = false\nprompt = \n"] {
        let f = Fixture::new(); f.cfg(cfg.as_bytes()); let rows = f.collect();
        assert!(rows.complete); assert_eq!(rows.states.len(), 1);
        assert_eq!(rows.states[0]["environment_metadata_status"], "observed");
        assert_eq!(rows.states[0]["version"], "Python 3.12.1");
        assert!(!format!("{rows:?}").contains("PRIVATE_CFG_CANARY"));
    }
}
#[test]
fn c1_empty_and_whitespace_metadata_cannot_verify_matching_base() {
    for cfg in ["", " \t\r\n ", "# comment only\n; comment\n"] {
        let f = Fixture::new();
        f.cfg(cfg.as_bytes());
        rejected(&f, "environment-metadata-empty");
    }
}
#[test]
fn c1_nonempty_malformed_metadata_cannot_verify_matching_base() {
    for cfg in [
        "PRIVATE_CFG_CANARY",
        "home = PRIVATE_CFG_CANARY\nnot an assignment",
        "home = \n",
        "home = first\nHOME = second\n",
        "home = PRIVATE_CFG_CANARY\0\n",
        "bad key = value\nhome = private\n",
    ] {
        let f = Fixture::new();
        f.cfg(cfg.as_bytes());
        rejected(&f, "environment-metadata-malformed");
    }
}
#[test]
fn c1_invalid_utf8_metadata_is_malformed() {
    let f = Fixture::new();
    f.cfg(&[0xff, 0xfe]);
    rejected(&f, "environment-metadata-malformed");
}
#[test]
fn c1_unrecognized_and_insufficient_fields_are_unsupported() {
    for cfg in [
        "mystery = PRIVATE_CFG_CANARY\n",
        "version = 3.12.1\ninclude-system-site-packages = false\n",
    ] {
        let f = Fixture::new();
        f.cfg(cfg.as_bytes());
        rejected(&f, "environment-metadata-unsupported");
    }
}
#[test]
fn c1_malformed_metadata_missing_alias_cannot_establish_missing_runtime() {
    let f = Fixture::new();
    f.cfg(b"not metadata");
    f.missing_alias();
    rejected(&f, "environment-metadata-malformed");
}
#[test]
fn c1_valid_metadata_authoritatively_missing_alias_is_distinct() {
    let f = Fixture::new();
    f.cfg(b"home = private\n");
    f.missing_alias();
    let rows = f.collect();
    assert!(!rows.complete);
    assert_eq!(rows.states.len(), 1);
    assert_eq!(rows.states[0]["environment_metadata_status"], "observed");
    assert_eq!(rows.states[0]["probe_status"], "probe-missing");
    let coverage = ["projects", "project-descriptors"].map(|id| {
        statememory::coverage::CoverageRecord::new(
            id,
            statememory::coverage::DeliveryMode::Periodic,
            statememory::coverage::CoverageStatus::Healthy,
            Some("2026-12-04T00:00:00Z".into()),
            None,
        )
        .unwrap()
    });
    let relationship = statememory::runtime_relationships::compare(
        "demo",
        "python",
        "3.12.1",
        ".python-version",
        &[("fixture".into(), rows.states[0].clone())],
        &coverage,
    );
    assert_eq!(relationship["status"], "missing_required_runtime");
}
#[test]
fn c1_private_cfg_and_project_interpreter_are_never_executed_or_published() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    f.missing_alias();
    let marker = f.root.join("executed");
    let exe = f.project.join(".venv/bin/python");
    std::fs::write(
        &exe,
        format!("#!/bin/sh\nprintf executed > '{}'\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    for cfg in [
        "home = PRIVATE_CFG_CANARY\ncommand = PRIVATE_CFG_CANARY\n",
        "PRIVATE_CFG_CANARY",
    ] {
        f.cfg(cfg.as_bytes());
        let rows = f.collect();
        assert!(!marker.exists());
        assert!(!format!("{rows:?}").contains("PRIVATE_CFG_CANARY"));
        assert!(!rows.complete);
    }
}
#[test]
fn c1_unavailable_missing_linked_and_oversized_capture_is_incomplete() {
    let f = Fixture::new();
    rejected(&f, "environment-metadata-unavailable");
    let cfg = f.project.join(".venv/pyvenv.cfg");
    std::os::unix::fs::symlink(Path::new("../outside"), &cfg).unwrap();
    rejected(&f, "environment-metadata-unavailable");
    std::fs::remove_file(&cfg).unwrap();
    f.cfg(&vec![b'x'; 65537]);
    rejected(&f, "environment-metadata-unavailable");
}
