//! Native visual generation, disposable canonical evidence; no owner vault/collection.
use serde_json::{json, Value};
use statememory::{
    checkpoints::*, daily_views, obsidian_semantics as sem, profile::Profile, project_views,
    storage, v2_storage, vault_provision, vault_verify,
};
use std::{collections::BTreeMap, fs, path::PathBuf};
use tempfile::{tempdir, TempDir};
const T: &str = "2026-12-05T00:00:00Z";
struct F {
    dir: TempDir,
    db: PathBuf,
    g: PathBuf,
}
impl F {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let db = dir.path().join("fixture.db");
        let g = dir.path().join("Vault/Generated");
        storage::initialize_database(&db).unwrap();
        v2_storage::initialize_v2_extension(&db).unwrap();
        Self { dir, db, g }
    }
    fn project(&self, name: &str, git: Value) -> Value {
        let v = json!({"name":name,"path":self.dir.path().join("Projects").join(name),"types":["rust"],"git":git});
        storage::put_observed_state(&self.db, "project", name, T, &v).unwrap();
        v
    }
    fn v2(&self, k: &str, s: &str, v: Value) {
        v2_storage::put_v2_state(&self.db, k, s, T, &v).unwrap();
    }
    fn pages(&self, profiles: &[Profile], projects: &[Value]) {
        if profiles.contains(&Profile::Developer) {
            project_views::render_project_metadata_views(
                &self.g,
                T,
                projects,
                &BTreeMap::new(),
                &[],
                &[],
                &[],
            )
            .unwrap();
        }
        if profiles.contains(&Profile::Core) {
            let h = statememory::history::summarize_history_with_profiles(&self.db, Some(profiles))
                .unwrap();
            daily_views::render_daily_views(&self.g, T, projects, &[], &[], &h).unwrap();
        }
        sem::render_obsidian_semantic_views_with_profiles(
            &self.g,
            T,
            projects,
            &[],
            None,
            profiles,
        )
        .unwrap();
        assert_ne!(
            sem::render_hardware_inventory_views_safely_with_profiles(
                &self.g,
                &self.db,
                T,
                Some(profiles)
            )
            .status,
            "failed"
        );
        assert_ne!(
            sem::render_runtime_relationship_views_safely_with_profiles(
                &self.g,
                &self.db,
                T,
                Some(profiles)
            )
            .status,
            "failed"
        );
        assert_ne!(
            sem::render_reconciliation_semantic_views_safely_with_profiles(
                &self.g,
                &self.db,
                T,
                Some(profiles)
            )
            .status,
            "failed"
        );
    }
    fn read(&self, p: &str) -> String {
        fs::read_to_string(self.g.join(p)).unwrap()
    }
    fn cp(&self) {
        record_project_checkpoint(
            &self.db,
            ProjectCheckpointRequest {
                project_id: "alpha",
                observed_at: T,
                success_source: CheckpointSuccessSource::TestsPassed,
            },
        )
        .unwrap();
    }
}
#[test]
fn c05_core_orientation_has_only_available_authorized_destinations() {
    let f = F::new();
    f.pages(&[Profile::Core], &[]);
    let s = f.read("Start Here.md");
    assert!(!s.contains("[[Generated/Projects"));
    assert!(!s.contains("[[Generated/Systems/AI OS Evidence"));
    assert!(s.contains("disabled"));
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert!(r.broken_wikilinks.is_empty(), "{:?}", r.broken_wikilinks);
    assert!(
        r.frontmatter_issues.is_empty(),
        "{:?}",
        r.frontmatter_issues
    );
}
#[test]
fn c05_provisioning_navigation_never_invents_observations() {
    let f = F::new();
    vault_provision::provision_vault(f.g.parent().unwrap(), Some(&[Profile::Core]), true).unwrap();
    let s = f.read("Start Here.md");
    assert!(!s.contains("[[Generated/Projects"));
    assert!(!s.contains("[[Generated/Systems/Kubuntu Workstation"));
    assert!(vault_verify::verify_vault(&f.g)
        .unwrap()
        .broken_wikilinks
        .is_empty());
}
#[test]
fn c05_explicit_empty_profiles_have_no_observation_links() {
    let f = F::new();
    f.pages(&[], &[]);
    let s = f.read("Start Here.md");
    assert!(s.contains("disabled"));
    assert!(!s.contains("[[Generated/Systems/"));
    assert!(!s.contains("[[Generated/Projects/"));
}
#[test]
fn c05_developer_navigation_uses_real_runtime_heading_and_bases() {
    let f = F::new();
    let p = f.project("alpha", json!({"is_repo":true,"dirty":false}));
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    let s = f.read("Computer Map.canvas");
    assert!(!s.contains("Kubuntu Workstation#Runtimes"));
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert!(r.broken_wikilinks.is_empty(), "{:?}", r.broken_wikilinks);
    assert!(f.g.join("Views/Projects.base").is_file());
    assert!(f.g.join("Views/Runtimes.base").is_file());
}
#[test]
fn c05_hardware_readable_bounded_frontmatter_and_private_projection() {
    let f = F::new();
    f.v2("core-hardware","system:hardware",json!({"memory_total_kib":1024,"cpu_logical_threads":4,"hardware_observation":{"complete":false,"retained_fields":["memory_total_kib"],"sources":{"memory":"unavailable"}},"opaque":"SYNTHETIC_PRIVATE_VISUAL"}));
    f.pages(&[Profile::Core], &[]);
    let s = f.read("Systems/Hardware.md");
    assert!(s.contains("| Field |"));
    assert!(!s.contains("```json"));
    assert!(!s.contains("SYNTHETIC_PRIVATE_VISUAL"));
    assert!(s.contains("retained"));
    assert!(s.contains("unavailable"));
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert!(
        r.frontmatter_issues.is_empty(),
        "{:?}",
        r.frontmatter_issues
    );
    let j: Value = serde_json::from_str(&f.read("Systems/hardware.json")).unwrap();
    assert!(j["states"][0]["state"]["opaque"].is_string());
}
#[test]
fn c05_runtime_relationships_are_readable_and_not_activation() {
    let f = F::new();
    f.v2("developer-toolchain-project-request","project-request:alpha",json!({"project_id":"alpha","tool":"python","requested_version":"3.12.1","runtime_relationship":{"status":"runtime_unavailable","retained":true,"runtime_refs":["runtime:synthetic"]},"opaque":"SYNTHETIC_PRIVATE_VISUAL"}));
    f.pages(&[Profile::Core, Profile::Developer], &[]);
    let s = f.read("Systems/Runtime Relationships.md");
    assert!(s.contains("| Field |"));
    assert!(!s.contains("```json"));
    assert!(!s.contains("SYNTHETIC_PRIVATE_VISUAL"));
    assert!(s.contains("activation"));
    assert!(s.contains("runtime_unavailable"));
    assert!(vault_verify::verify_vault(&f.g)
        .unwrap()
        .frontmatter_issues
        .is_empty());
}
#[test]
fn c05_unknown_and_retained_daily_git_are_not_clean() {
    for git in [
        json!({"is_repo":true,"dirty":null,"probe_status":"failed"}),
        json!({"is_repo":true,"dirty":false,"last_known_good_preserved":true,"probe_status":"failed"}),
    ] {
        let f = F::new();
        let p = f.project("alpha", git);
        let h = statememory::history::summarize_history(&f.db).unwrap();
        let event = statememory::history::HistoryEvent {
            id: 1,
            occurred_at: T.into(),
            recorded_at: T.into(),
            event_type: "project_state_changed".into(),
            category: "project".into(),
            subject: "alpha".into(),
            source: "statememory-v1".into(),
            confidence: "direct".into(),
            observation_type: "direct".into(),
            attribution: statememory::attribution::Attribution::resolved(Profile::Developer),
            before_state: None,
            after_state: Some(p.clone()),
            details: None,
        };
        daily_views::render_daily_views(&f.g, T, &[p], &[], &[event], &h).unwrap();
        let s = f.read("Daily/Today.md");
        assert!(!s.contains("; clean"));
        assert!(!s.contains(", clean"));
        assert!(s.contains("unknown") || s.contains("retained"));
    }
}
#[test]
fn c05_daily_overflow_uses_generated_categories() {
    let f = F::new();
    let projects: Vec<_> = (0..20)
        .map(|n| f.project(&format!("alpha-{n}"), json!({"is_repo":true,"dirty":true})))
        .collect();
    f.pages(&[Profile::Core, Profile::Developer], &projects);
    let s = f.read("Daily/Today.md");
    assert!(!s.contains("Categories/Node"));
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert!(
        !r.broken_wikilinks
            .iter()
            .any(|l| l.source_file.starts_with("Daily/")),
        "{:?}",
        r.broken_wikilinks
    );
    assert!(s.matches("[[").count() < 40);
}
#[test]
fn c05_project_diagnostics_show_known_good_and_no_checkpoint_truthfully() {
    for has in [false, true] {
        let f = F::new();
        let p = f.project("alpha", json!({"is_repo":true,"dirty":null}));
        if has {
            f.v2("core-hardware","system:hardware",json!({"memory_total_kib":1024,"hardware_observation":{"complete":false,"retained_fields":["memory_total_kib"],"sources":{"memory":"unavailable"}}}));
            f.v2("developer-toolchain-project-request","project-request:alpha",json!({"project_id":"alpha","tool":"python","requested_version":"3.12","runtime_relationship":{"status":"runtime_unavailable","retained":true}}));
            f.cp();
        }
        f.pages(&[Profile::Core, Profile::Developer], &[p]);
        let s = f.read("Projects/Details/alpha.md");
        assert!(s.contains("## Diagnostic evidence"));
        assert!(s.contains("causation: not-inferred"));
        assert!(s.contains(if has { "known_good" } else { "absent" }));
        assert!(s.contains("coverage"));
        assert!(s.contains("Suggested investigations"));
        if has {
            let examples: BTreeMap<_, _> = [
                "Start Here.md",
                "Computer Map.canvas",
                "Systems/Hardware.md",
                "Systems/Runtime Relationships.md",
                "Projects/Details/alpha.md",
                "Daily/Today.md",
                "Views/Projects.base",
                "Views/Runtimes.base",
                "Views/StateMemory.base",
            ]
            .iter()
            .map(|p| ((*p).to_owned(), f.read(p)))
            .collect();
            let r = vault_verify::verify_vault(&f.g).unwrap();
            assert!(r.broken_wikilinks.is_empty());
            assert!(r.frontmatter_issues.is_empty());
            println!(
                "C05_EXAMPLES {}",
                json!({"files":examples,"vault_verification":r.to_json()})
            );
        }
    }
}
#[test]
fn c05_verifier_rejects_wrong_qualified_path_and_heading() {
    let f = F::new();
    fs::create_dir_all(f.g.join("Systems")).unwrap();
    let note="---\nsm_schema: statememory.obsidian.v1\nsm_source: statememory\nsm_generated: true\nsm_type: workstation\nsm_observed_at: 2026-12-05T00:00:00Z\n---\n# Actual\n";
    fs::write(f.g.join("Systems/Right.md"), note).unwrap();
    fs::write(
        f.g.join("Source.md"),
        format!("{note}[[Generated/Wrong/Right]]\n[[Generated/Systems/Right#Missing]]"),
    )
    .unwrap();
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert_eq!(r.broken_wikilinks.len(), 2);
}
#[test]
fn c05_verifier_never_follows_symlinks_or_outside_targets() {
    use std::os::unix::fs::symlink;
    let f = F::new();
    fs::create_dir_all(&f.g).unwrap();
    let outside = f.dir.path().join("Outside.md");
    fs::write(&outside, "PRIVATE_OUTSIDE_SENTINEL").unwrap();
    symlink(&outside, f.g.join("Alias.md")).unwrap();
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert_eq!(r.markdown_files, 0);
    assert_ne!(r.status, "clean");
}

fn config(f: &F, profiles: Value, consent: Value) -> statememory::config::ObserverConfig {
    let path = f.dir.path().join("config.json");
    fs::write(&path,json!({"database_path":f.db,"generated_root":f.g,"projects_root":f.dir.path().join("Projects"),"project_metadata_path":f.dir.path().join("projects.json"),"profiles":profiles,"consented_profiles":consent,"first_run_notice_acknowledged":true}).to_string()).unwrap();
    statememory::config::load_observer_config(Some(&path), None, None, None, None).unwrap()
}
#[test]
fn c05_retained_reconstruction_preserves_frontmatter_and_database() {
    let f = F::new();
    let p = f.project("alpha", json!({"is_repo":true,"dirty":false}));
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    let c = config(
        &f,
        json!(["core", "developer"]),
        json!(["core", "developer"]),
    );
    let before = fs::read(&f.db).unwrap();
    fs::remove_file(f.g.join("Start Here.md")).unwrap();
    statememory::reconcile::refresh_visibility_projections(&c, T).unwrap();
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert!(
        r.frontmatter_issues.is_empty(),
        "{:?}",
        r.frontmatter_issues
    );
    assert!(r.broken_wikilinks.is_empty(), "{:?}", r.broken_wikilinks);
    assert_eq!(before, fs::read(&f.db).unwrap());
    assert!(f.read("Start Here.md").contains("Knowledge Orientation"));
}
#[test]
fn c05_profile_revocation_removes_only_eligible_views_and_navigation() {
    let f = F::new();
    let p = f.project("alpha", json!({"is_repo":true,"dirty":false}));
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    let c = config(&f, json!(["core"]), json!(["core"]));
    statememory::reconcile::refresh_visibility_projections(&c, T).unwrap();
    assert!(!f.g.join("Projects/Details/alpha.md").exists());
    let s = f.read("Start Here.md");
    assert!(!s.contains("[[Generated/Projects/"));
    assert!(!s.contains("[[Generated/Systems/Runtime Relationships"));
    assert!(s.contains("disabled"));
}
#[test]
fn c05_revoked_consent_rejects_stale_publication_and_hides_navigation() {
    let f = F::new();
    let p = f.project("alpha", json!({"is_repo":true,"dirty":false}));
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    let c = config(
        &f,
        json!(["core", "developer"]),
        json!(["core", "developer"]),
    );
    let auth = statememory::authorization::CollectionAuthorizer::from_config(&c, false).unwrap();
    let _ = config(&f, json!(["core", "developer"]), json!([]));
    assert!(statememory::reconcile::verify_operation_policy(&c, &auth, T, true).is_err());
    assert!(!f.g.join("Start Here.md").exists());
    assert!(!f.g.join("Views/StateMemory.base").exists());
    assert!(!f.g.join("Computer Map.canvas").exists());
    assert!(!f.g.join("Projects/Details/alpha.md").exists());
}
#[test]
fn c05_owned_modified_unmanifested_and_human_notes_survive() {
    let f = F::new();
    let p = f.project("alpha", json!({"is_repo":true,"dirty":false}));
    f.pages(
        &[Profile::Core, Profile::Developer],
        std::slice::from_ref(&p),
    );
    let orientation = f.g.join("Start Here.md");
    let modified = f.g.join("Projects/Details/alpha.md");
    fs::write(&orientation, "HUMAN_ORIENTATION").unwrap();
    fs::write(&modified, "HUMAN_EDITED_PROJECT").unwrap();
    let unowned = f.g.join("Systems/Human.md");
    fs::write(&unowned, "UNMANIFESTED_NOTE").unwrap();
    let human = f.dir.path().join("Vault/Notes");
    fs::create_dir_all(&human).unwrap();
    fs::write(human.join("Human.md"), "HUMAN_NOTE").unwrap();
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    assert_eq!(
        fs::read_to_string(orientation).unwrap(),
        "HUMAN_ORIENTATION"
    );
    assert_eq!(
        fs::read_to_string(modified).unwrap(),
        "HUMAN_EDITED_PROJECT"
    );
    assert_eq!(fs::read_to_string(unowned).unwrap(), "UNMANIFESTED_NOTE");
    assert_eq!(
        fs::read_to_string(human.join("Human.md")).unwrap(),
        "HUMAN_NOTE"
    );
}
#[test]
fn c05_hidden_malformed_evidence_does_not_change_visual_output() {
    use rusqlite::{params, Connection};
    let f = F::new();
    let p = f.project("alpha", json!({"is_repo":true,"dirty":false}));
    f.pages(
        &[Profile::Core, Profile::Developer],
        std::slice::from_ref(&p),
    );
    let files = [
        "Start Here.md",
        "Systems/Hardware.md",
        "Systems/Runtime Relationships.md",
        "Projects/Details/alpha.md",
        "Computer Map.canvas",
    ];
    let before: Vec<_> = files.iter().map(|p| f.read(p)).collect();
    Connection::open(&f.db).unwrap().execute("INSERT INTO v2_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('ai-ollama-model','hidden',?1,'{','synthetic','ai','resolved')",params![T]).unwrap();
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    assert_eq!(before, files.iter().map(|p| f.read(p)).collect::<Vec<_>>());
}
#[test]
fn c05_untrusted_markdown_is_text_not_navigation_or_headings() {
    let f = F::new();
    let hostile = "python| ]] [[Outside/Secret]]\n# Forged\u{202e}<script>`";
    f.v2(
        "developer-toolchain-project-request",
        "project-request:alpha",
        json!({"project_id":"alpha","tool":"python","requested_version":"3.12"}),
    );
    rusqlite::Connection::open(&f.db)
        .unwrap()
        .execute(
            "UPDATE v2_states SET state_json=?1 WHERE subject='project-request:alpha'",
            rusqlite::params![
                json!({"project_id":"alpha","tool":hostile,"requested_version":"3.12"}).to_string()
            ],
        )
        .unwrap();
    f.pages(&[Profile::Core, Profile::Developer], &[]);
    let s = f.read("Systems/Runtime Relationships.md");
    assert!(!s.contains("[[Outside/Secret]]"));
    assert!(!s.contains("\n# Forged"));
    assert!(!s.contains('\u{202e}'));
    assert!(!s.contains("<script>"));
    assert!(s.contains("&#91;"));
}
#[test]
fn c05_readable_inventory_caps_records_strings_and_relationships() {
    let f = F::new();
    for n in 0..20 {
        f.v2("developer-toolchain-project-request",&format!("project-request:alpha-{n}"),json!({"project_id":"alpha","tool":"x".repeat(1000),"runtime_relationship":{"status":"retained","runtime_refs":(0..50).map(|i|format!("runtime:{i}")).collect::<Vec<_>>()}}));
    }
    f.pages(&[Profile::Core, Profile::Developer], &[]);
    let s = f.read("Systems/Runtime Relationships.md");
    assert!(s.len() < 32768);
    assert!(!s.contains(&"x".repeat(257)));
    assert!(!s.contains("runtime:49"));
    assert!(s.contains("Omitted records:12"));
    assert!(s.contains("truncated"));
}
#[test]
fn c05_project_outcome_and_incident_are_derived_noncausal() {
    use statememory::project_outcome::*;
    let f = F::new();
    let p = f.project("alpha", json!({"is_repo":true,"dirty":false}));
    f.cp();
    record_project_outcome(
        &f.db,
        ProjectOutcomeRequest {
            project_id: "alpha",
            observed_at: "2026-12-05T01:00:00Z",
            kind: ProjectOutcomeKind::Tests,
            status: ProjectOutcomeStatus::Failed,
            source_label: "synthetic-owner-result",
        },
    )
    .unwrap();
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    let s = f.read("Projects/Details/alpha.md");
    assert!(s.contains("causation: not-inferred"));
    assert!(s.contains("tests outcome failed"));
    assert!(s.contains("project&#95;outcome&#95;observed"));
    assert!(s.contains("Historical comparison not performed"));
}
#[test]
fn c05_verifier_rejects_outside_links_and_invalid_base() {
    let f = F::new();
    fs::create_dir_all(&f.g).unwrap();
    fs::write(f.dir.path().join("Outside.md"), "OUTSIDE").unwrap();
    fs::write(
        f.g.join("Source.md"),
        "[[../Outside]] [[/absolute/Outside]]",
    )
    .unwrap();
    fs::write(f.g.join("Bad.base"), "filters: []\n").unwrap();
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert_eq!(r.broken_wikilinks.len(), 2);
    assert!(r.frontmatter_issues.iter().any(|i| i.file == "Bad.base"));
}
#[test]
fn c05_git_markdown_and_unicode_head_cannot_create_links_or_panic() {
    let f = F::new();
    let p=f.project("alpha",json!({"is_repo":true,"dirty":true,"branch":"x`\n[[Outside/Secret]]\u{202e}","head":"💥💥💥💥"}));
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    for path in ["Daily/Today.md", "Projects/Details/alpha.md"] {
        let s = f.read(path);
        assert!(!s.contains("[[Outside/Secret]]"));
        assert!(!s.contains('\u{202e}'));
    }
}
#[test]
fn c05_aggregate_verification_is_unknown_not_render_clock() {
    let f = F::new();
    f.pages(&[Profile::Core, Profile::Developer], &[]);
    for path in ["Systems/Hardware.md", "Systems/Runtime Relationships.md"] {
        let s = f.read(path);
        assert!(s.contains("sm_last_verified: null"));
        assert!(!s.contains(&format!("sm_last_verified: \"{T}\"")));
    }
}
#[test]
fn c05_empty_base_and_provisioning_receipts_remain_valid() {
    let f = F::new();
    let first = vault_provision::provision_vault(f.g.parent().unwrap(), Some(&[]), true).unwrap();
    assert!(!first.created_files.is_empty());
    let second = vault_provision::provision_vault(f.g.parent().unwrap(), Some(&[]), true).unwrap();
    assert!(
        second.created_files.is_empty(),
        "{:?}",
        second.created_files
    );
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert!(
        r.frontmatter_issues.is_empty(),
        "{:?}",
        r.frontmatter_issues
    );
}
#[test]
fn c05_verifier_entry_cap_cannot_silently_skip_directories() {
    let f = F::new();
    fs::create_dir_all(&f.g).unwrap();
    for n in 0..4100 {
        fs::create_dir(f.g.join(format!("d{n}"))).unwrap();
    }
    let r = vault_verify::verify_vault(&f.g).unwrap();
    assert_ne!(r.status, "clean");
    assert!(r
        .frontmatter_issues
        .iter()
        .any(|i| i.issue.contains("limit")));
}
#[test]
fn c05_project_names_are_safe_link_labels_and_unknown_repo_is_unknown() {
    let f = F::new();
    let name = "alpha]] [[Outside]]";
    let p = f.project(name, json!({"is_repo":null,"dirty":true}));
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    for path in [
        "Daily/Today.md",
        "Projects/Dashboard.md",
        "Projects/Details/alpha]] [[Outside]].md",
    ] {
        let s = f.read(path);
        assert!(!s.contains("[[Outside]]"));
        assert!(!s.contains("not a Git repository"));
    }
}
#[test]
fn c05_missing_eligible_project_page_rebuilds_from_evidence() {
    let f = F::new();
    let p = f.project("alpha", json!({"is_repo":true,"dirty":false}));
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    fs::remove_file(f.g.join("Projects/Details/alpha.md")).unwrap();
    let c = config(
        &f,
        json!(["core", "developer"]),
        json!(["core", "developer"]),
    );
    statememory::reconcile::refresh_visibility_projections(&c, T).unwrap();
    assert!(f.g.join("Projects/Details/alpha.md").is_file());
    assert!(f
        .read("Projects/Details/alpha.md")
        .contains("Diagnostic evidence"));
}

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

#[test]
fn c05_native_cli_is_offline_and_standalone_without_optional_apps() {
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    let f = F::new();
    let _ = config(&f, json!(["core"]), json!(["core"]));
    let vault = f.g.parent().unwrap().to_string_lossy().into_owned();
    for args in [
        vec![
            "vault-init",
            "--config",
            "config.json",
            "--vault",
            vault.as_str(),
            "--no-obsidian",
        ],
        vec![
            "vault-verify",
            "--config",
            "config.json",
            "--generated-root",
            "Vault/Generated",
        ],
    ] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
        c.current_dir(f.dir.path())
            .env_clear()
            .env("HOME", f.dir.path())
            .env("PATH", f.dir.path())
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .args(args);
        unsafe {
            c.pre_exec(|| deny_network());
        }
        let out = c.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(v["status"] == "success" || v["status"] == "clean");
    }
}
#[test]
fn c05_descriptor_metadata_cannot_inject_links_or_opaque_requirements() {
    let f = F::new();
    let p = f.project("alpha", json!({"is_repo":true,"dirty":false}));
    let e = json!({"project":"alpha","descriptors":[{"path":"x` [[Outside]]","sha256":"a💥💥💥","requirements":{"python":"3.12","opaque":"SYNTHETIC_OPAQUE_REQUIREMENT"}}]});
    project_views::render_project_metadata_views(&f.g, T, &[p], &BTreeMap::new(), &[], &[], &[e])
        .unwrap();
    let s = f.read("Projects/Details/alpha.md");
    assert!(!s.contains("[[Outside]]"));
    assert!(!s.contains("SYNTHETIC_OPAQUE_REQUIREMENT"));
    assert!(s.contains("3.12"));
    let p = f.project("beta", json!({"is_repo":true,"dirty":false}));
    let e = json!({"project":"beta","descriptors":[{"path":"pyproject.toml","requirements":{"python":{"opaque":"SyntheticNestedRequirementCanary"}}}]});
    project_views::render_project_metadata_views(&f.g, T, &[p], &BTreeMap::new(), &[], &[], &[e])
        .unwrap();
    assert!(!f
        .read("Projects/Details/beta.md")
        .contains("SyntheticNestedRequirementCanary"));
}
#[test]
fn c05_frontmatter_preserves_ordinary_project_identity_characters() {
    let f = F::new();
    let p = f.project("alpha_beta&gamma", json!({"is_repo":true,"dirty":false}));
    f.pages(&[Profile::Core, Profile::Developer], &[p]);
    let s = f.read("Projects/Details/alpha_beta&gamma.md");
    assert!(s.contains("sm_id: \"alpha_beta&gamma\""));
    assert!(s.contains("sm_project: \"alpha_beta&gamma\""));
}
