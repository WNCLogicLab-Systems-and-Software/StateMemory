//! CF01: real production refresh paths, isolated synthetic destinations; no collectors.
use rusqlite::Connection;
use serde_json::{json, Value};
use statememory::{
    config::load_observer_config, coverage::*, reconcile::refresh_visibility_projections, storage,
    v2_storage,
};
use std::{fs, os::unix::fs::symlink, path::PathBuf};
use tempfile::{tempdir, TempDir};
const A: &str = "2026-12-05T00:00:00Z";
const B: &str = "2026-12-05T01:00:00Z";
struct F(TempDir);
impl F {
    fn path(&self, p: &str) -> PathBuf {
        self.0.path().join(p)
    }
    fn db(&self) -> PathBuf {
        self.path("state.db")
    }
    fn policy(&self, developer: bool) {
        let p = if developer {
            json!(["core", "developer"])
        } else {
            json!(["core"])
        };
        fs::write(self.path("config.json"),json!({"database_path":self.db(),"generated_root":self.path("Generated"),"projects_root":self.path("Projects"),"profiles":p,"consented_profiles":p,"first_run_notice_acknowledged":true}).to_string()).unwrap();
    }
    fn refresh(
        &self,
        t: &str,
    ) -> Result<
        statememory::generated_cleanup::ProfileCleanupReport,
        statememory::reconcile::ReconcileError,
    > {
        let cfg =
            load_observer_config(Some(&self.path("config.json")), None, None, None, None).unwrap();
        refresh_visibility_projections(&cfg, t)
    }
    fn new() -> Self {
        let f = Self(tempdir().unwrap());
        storage::initialize_database(&f.db()).unwrap();
        v2_storage::initialize_v2_extension(&f.db()).unwrap();
        f.policy(true);
        storage::put_observed_state(&f.db(),"project","alpha",A,&json!({"name":"alpha","fixture_label":"C1_PRIVATE_PROJECT","path":f.path("Projects/alpha"),"types":["rust"],"git":{"is_repo":false}})).unwrap();
        v2_storage::put_v2_state(
            &f.db(),
            "developer-toolchain",
            "toolchain:synthetic",
            A,
            &json!({"name":"C1_PRIVATE_V2"}),
        )
        .unwrap();
        storage::put_collector_coverage(
            &f.db(),
            &CoverageRecord::new(
                "core-fixture",
                DeliveryMode::Periodic,
                CoverageStatus::Healthy,
                Some(A.to_owned()),
                None,
            )
            .unwrap(),
        )
        .unwrap();
        use statememory::{checkpoints::*, project_outcome::*};
        record_project_checkpoint(
            &f.db(),
            ProjectCheckpointRequest {
                project_id: "alpha",
                observed_at: A,
                success_source: CheckpointSuccessSource::ExplicitUser,
            },
        )
        .unwrap();
        record_project_outcome(
            &f.db(),
            ProjectOutcomeRequest {
                project_id: "alpha",
                observed_at: A,
                kind: ProjectOutcomeKind::Tests,
                status: ProjectOutcomeStatus::Failed,
                source_label: "synthetic",
            },
        )
        .unwrap();
        storage::record_event(
            &f.db(),
            storage::NewEvent {
                occurred_at: A,
                recorded_at: A,
                event_type: "project_state_discovered",
                category: "project",
                subject: "alpha",
                source: "projects",
                observation_type: "snapshot",
                confidence: "observed",
                before_state: None,
                after_state: Some(&json!({"name":"alpha"})),
                details: None,
                event_key: None,
            },
        )
        .unwrap();
        f.refresh(A).unwrap();
        assert!(fs::read_to_string(f.path("export/current-v1.json"))
            .unwrap()
            .contains("\"alpha\""));
        assert!(fs::read_to_string(f.path("export/current-v2.json"))
            .unwrap()
            .contains("C1_PRIVATE_V2"));
        assert!(f.path("Generated/Projects/Details/alpha.md").is_file());
        f
    }
    fn canonical(&self) -> Vec<String> {
        let c = Connection::open(self.db()).unwrap();
        [
            "observed_states",
            "events",
            "collector_coverage",
            "v2_states",
            "v2_events",
            "v2_collector_coverage",
            "v2_checkpoints",
        ]
        .iter()
        .map(|table| {
            let mut q = c
                .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
                .unwrap();
            let n = q.column_count();
            let rows = q
                .query_map([], |row| {
                    Ok((0..n)
                        .map(|i| format!("{:?}", row.get_ref(i).unwrap()))
                        .collect::<Vec<_>>())
                })
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            format!("{table}:{rows:?}")
        })
        .collect()
    }
    fn empty_snapshot(&self, n: u8) {
        let t = fs::read_to_string(self.path(&format!("export/current-v{n}.json"))).unwrap();
        assert!(!t.contains("C1_PRIVATE_"), "revoked evidence in V{n}");
        let v: Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["generated_at"], B);
        assert!(v["states"]
            .as_object()
            .unwrap()
            .values()
            .all(|a| a.as_array().unwrap().is_empty()));
    }
}
fn scenario(mask: u8, untrusted: bool) {
    let f = F::new();
    let human = f.path("Generated/Projects/Details/human.md");
    fs::write(&human, "HUMAN_AUTHORED").unwrap();
    let edited = f.path("Generated/Projects/Details/alpha.md");
    fs::write(&edited, "HUMAN_EDITED").unwrap();
    let foreign = f.path("Generated/.statememory-tmp-foreign.md");
    fs::write(&foreign, "FOREIGN_TEMP").unwrap();
    let export_foreign = f.path("export/.foreign-temp");
    fs::write(&export_foreign, "FOREIGN_EXPORT_TEMP").unwrap();
    let manifest = f.path("Generated/.statememory-manifest.json");
    let original_manifest = fs::read(&manifest).unwrap();
    let dashboard = f.path("Generated/Projects/Dashboard.md");
    let dashboard_before = fs::read(&dashboard).unwrap();
    if mask & 1 != 0 {
        if untrusted {
            fs::remove_file(&manifest).unwrap();
            fs::write(f.path("foreign-manifest"), &original_manifest).unwrap();
            symlink(f.path("foreign-manifest"), &manifest).unwrap();
        } else {
            fs::write(&manifest, "{").unwrap();
        }
    }
    let mut blocked_publications = Vec::new();
    for n in [1, 2] {
        if mask & (1 << n) != 0 {
            let p = f.path(&format!("export/current-v{n}.json"));
            let b = fs::read(&p).unwrap();
            fs::remove_file(&p).unwrap();
            fs::create_dir(&p).unwrap();
            fs::write(p.join("previous-publication.json"), &b).unwrap();
            blocked_publications.push((n, b));
        }
    }
    // Core remains admitted but its malformed coverage fails the ordinary V1 build
    // before any ordinary publication. Empty emergency scope excludes that row.
    Connection::open(f.db()).unwrap().execute("UPDATE collector_coverage SET coverage_status='invalid' WHERE collector_id='core-fixture'",[]).unwrap();
    f.policy(false);
    let before = f.canonical();
    let result = f.refresh(B);
    assert!(
        result.is_err(),
        "original refresh failure must remain failure"
    );
    let code = result.unwrap_err().code;
    for n in [1, 2] {
        if mask & (1 << n) == 0 {
            f.empty_snapshot(n);
        } else {
            assert!(f
                .path(&format!(
                    "export/current-v{n}.json/previous-publication.json"
                ))
                .is_file());
        }
    }
    for (n, original) in &blocked_publications {
        assert_eq!(
            fs::read(f.path(&format!(
                "export/current-v{n}.json/previous-publication.json"
            )))
            .unwrap(),
            *original
        );
    }
    if mask & 1 == 0 {
        assert!(!dashboard.exists());
    } else {
        assert_eq!(fs::read(&dashboard).unwrap(), dashboard_before);
    }
    for (p, t) in [
        (&human, "HUMAN_AUTHORED"),
        (&edited, "HUMAN_EDITED"),
        (&foreign, "FOREIGN_TEMP"),
        (&export_foreign, "FOREIGN_EXPORT_TEMP"),
    ] {
        assert_eq!(fs::read_to_string(p).unwrap(), t);
    }
    assert_eq!(
        before,
        f.canonical(),
        "refresh must not mutate canonical rows"
    );
    let expected = match mask {
        0 => "visibility_projection_refresh_failed",
        1 => "visibility_projection_refresh_failed_emergency_generated",
        2 => "visibility_projection_refresh_failed_emergency_v1",
        3 => "visibility_projection_refresh_failed_emergency_generated_v1",
        4 => "visibility_projection_refresh_failed_emergency_v2",
        5 => "visibility_projection_refresh_failed_emergency_generated_v2",
        6 => "visibility_projection_refresh_failed_emergency_v1_v2",
        7 => "visibility_projection_refresh_failed_emergency_generated_v1_v2",
        _ => unreachable!(),
    };
    assert_eq!(
        code, expected,
        "bounded error must identify unresolved destinations"
    );
    // Restore only the explicit fixture obstructions; no product-side adoption/deletion.
    if mask & 1 != 0 {
        if untrusted {
            fs::remove_file(&manifest).unwrap();
            assert_eq!(
                fs::read(f.path("foreign-manifest")).unwrap(),
                original_manifest
            );
        }
        fs::write(&manifest, original_manifest).unwrap();
    }
    for n in [1, 2] {
        if mask & (1 << n) != 0 {
            let p = f.path(&format!("export/current-v{n}.json"));
            fs::remove_file(p.join("previous-publication.json")).unwrap();
            fs::remove_dir(&p).unwrap();
        }
    }
    Connection::open(f.db()).unwrap().execute("UPDATE collector_coverage SET coverage_status='healthy' WHERE collector_id='core-fixture'",[]).unwrap();
    f.policy(true);
    let restored_before = f.canonical();
    f.refresh(B).unwrap();
    assert_eq!(restored_before, f.canonical());
    assert!(fs::read_to_string(f.path("export/current-v1.json"))
        .unwrap()
        .contains("\"alpha\""));
    assert!(fs::read_to_string(f.path("export/current-v2.json"))
        .unwrap()
        .contains("C1_PRIVATE_V2"));
    assert!(dashboard.is_file());
    assert_eq!(fs::read_to_string(edited).unwrap(), "HUMAN_EDITED");
    println!("CF01 mask={mask} untrusted_manifest={untrusted} error={code} canonical_unchanged=true restored_authorized=true");
}
#[test]
fn c1_emergency_success_preserves_original_refresh_failure() {
    scenario(0, false)
}
#[test]
fn c1_generated_failure_does_not_block_v1_or_v2() {
    scenario(1, false)
}
#[test]
fn c1_v1_failure_does_not_block_v2() {
    scenario(2, false)
}
#[test]
fn c1_generated_and_v1_failures_do_not_block_v2() {
    scenario(3, false)
}
#[test]
fn c1_v2_failure_is_reported_after_other_attempts() {
    scenario(4, false)
}
#[test]
fn c1_generated_and_v2_failures_do_not_block_v1() {
    scenario(5, false)
}
#[test]
fn c1_v1_and_v2_failures_preserve_generated_cleanup() {
    scenario(6, false)
}
#[test]
fn c1_all_failures_are_aggregated_and_not_claimed_safe() {
    scenario(7, false)
}
#[test]
fn c1_symlink_manifest_preserves_ownership_and_other_invalidations() {
    scenario(1, true)
}
