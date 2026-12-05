//! Native bounded-acquisition regressions: disposable synthetic SQLite and offline CLI only.
use rusqlite::Connection;
use serde_json::{json, Value};
use statememory::{storage, v2_storage};
use std::{
    fs,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::PathBuf,
    process::{Command, Output},
};
use tempfile::{tempdir, TempDir};
const AT: &str = "2026-12-05T00:00:00Z";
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

struct F(TempDir);
impl F {
    fn new() -> Self {
        let f = Self(tempdir().unwrap());
        storage::initialize_database(&f.db()).unwrap();
        v2_storage::initialize_v2_extension(&f.db()).unwrap();
        fs::create_dir(f.0.path().join("run")).unwrap();
        fs::set_permissions(f.0.path().join("run"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(f.0.path().join("config.json"),json!({"database_path":f.db(),"generated_root":f.0.path().join("Generated"),"projects_root":f.0.path().join("Projects"),"profiles":["core","developer","ai"],"consented_profiles":["core","developer","ai"],"first_run_notice_acknowledged":true}).to_string()).unwrap();
        f
    }
    fn db(&self) -> PathBuf {
        self.0.path().join("state.db")
    }
    fn v1(&self, kind: &str, subject: &str, state: Value) {
        storage::put_observed_state(&self.db(), kind, subject, AT, &state).unwrap();
    }
    fn v2(&self, kind: &str, subject: &str, state: Value) {
        v2_storage::put_v2_state(&self.db(), kind, subject, AT, &state).unwrap();
    }
    fn corrupt(&self, table: &str, kind: &str, subject: &str, raw: &str) {
        assert!(["observed_states", "v2_states"].contains(&table));
        Connection::open(self.db())
            .unwrap()
            .execute(
                &format!("UPDATE {table} SET state_json=?1 WHERE state_type=?2 AND subject=?3"),
                [raw, kind, subject],
            )
            .unwrap();
    }
    fn run(&self, command: &str, args: &[&str]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_statememoryd"));
        c.env_clear()
            .env("HOME", self.0.path())
            .env("PATH", self.0.path())
            .env("XDG_RUNTIME_DIR", self.0.path().join("run"))
            .env("STATEMEMORY_DEV", "1")
            .env("STATEMEMORY_ISOLATED", "1")
            .current_dir(self.0.path())
            .args([command, "--config", "config.json"])
            .args(args);
        unsafe {
            c.pre_exec(|| deny_network());
        }
        c.output().unwrap()
    }
    fn map(&self, command: &str, args: &[&str]) -> Value {
        let o = self.run(command, args);
        assert!(
            o.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        if command == "inventory" {
            v["inventory"].clone()
        } else {
            v
        }
    }
}
fn malformed_boundary(command: &str, v2: bool) {
    let f = F::new();
    let (kind, domain, table) = if v2 {
        ("core-os", "core", "v2_states")
    } else {
        ("project", "development", "observed_states")
    };
    if v2 {
        f.v2(kind, "alpha", json!({"kernel_release":"synthetic"}));
        f.v2(kind, "z-malformed", json!({}));
    } else {
        f.v1(kind, "alpha", json!({"name":"alpha"}));
        f.v1(kind, "z-malformed", json!({}));
    }
    f.corrupt(table, kind, "z-malformed", "{");
    let bytes = fs::read(f.db()).unwrap();
    let m = f.map(command, &["--domain", domain, "--limit", "1"]);
    let collection = if v2 { "core-os" } else { "v1-project" };
    let rows = m["domains"][domain]["collections"][collection]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["subject"], "alpha");
    assert_eq!(
        m["bounds"]["truncated_collections"],
        json!([format!("{domain}.{collection}")])
    );
    assert_eq!(fs::read(f.db()).unwrap(), bytes);
}
#[test]
fn c1_computer_map_v1_skips_malformed_lookahead() {
    malformed_boundary("computer-map", false);
}
#[test]
fn c1_inventory_v1_skips_malformed_lookahead() {
    malformed_boundary("inventory", false);
}
#[test]
fn c1_computer_map_v2_skips_malformed_lookahead() {
    malformed_boundary("computer-map", true);
}
#[test]
fn c1_inventory_v2_skips_malformed_lookahead() {
    malformed_boundary("inventory", true);
}
#[test]
fn c1_oversized_unnecessary_v2_payload_is_not_acquired() {
    let f = F::new();
    f.v2("core-os", "alpha", json!({"kernel_release":"synthetic"}));
    f.v2("core-os", "z-large", json!({}));
    let large = json!({"ignored":"x".repeat(8*1024*1024+1)}).to_string();
    f.corrupt("v2_states", "core-os", "z-large", &large);
    for command in ["computer-map", "inventory"] {
        let m = f.map(command, &["--domain", "core", "--limit", "1"]);
        assert_eq!(
            m["domains"]["core"]["collections"]["core-os"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(m["bounds"]["truncated"], true);
    }
}
#[test]
fn c1_unselected_projects_are_filtered_before_payload_and_limit() {
    let f = F::new();
    f.v1("project", "alpha", json!({"name":"alpha"}));
    f.v1("project", "beta", json!({"name":"beta"}));
    f.v2(
        "developer-descriptors",
        "developer-project:beta",
        json!({"project_id":"beta"}),
    );
    f.corrupt(
        "v2_states",
        "developer-descriptors",
        "developer-project:beta",
        "{",
    );
    f.v2(
        "developer-descriptors",
        "z-selected",
        json!({"project_id":"alpha","descriptors":[]}),
    );
    f.v2(
        "developer-toolchain-project-request",
        "00-other",
        json!({"project_id":"beta","scope":"project"}),
    );
    f.v2(
        "developer-toolchain-project-request",
        "zz-selected",
        json!({"project_id":"alpha","scope":"project","runtime_refs":["runtime:global"]}),
    );
    f.v2(
        "developer-toolchain-manager-installed",
        "runtime:global",
        json!({"scope":"user","tool":"python"}),
    );
    f.v1("runtime", "00-other", json!({"project":"beta"}));
    f.v1("runtime", "zz-selected", json!({"project":"alpha"}));
    for command in ["computer-map", "inventory"] {
        let m = f.map(command, &["--domain", "development", "--limit", "1"]);
        let c = &m["domains"]["development"]["collections"];
        assert_eq!(c["developer-descriptors"][0]["subject"], "z-selected");
        assert_eq!(
            c["developer-toolchain-project-request"][0]["subject"],
            "zz-selected"
        );
        assert_eq!(
            c["developer-toolchain-manager-installed"][0]["subject"],
            "runtime:global"
        );
        assert_eq!(c["v1-runtime"][0]["subject"], "zz-selected");
        assert!(m["bounds"]["truncated_collections"]
            .as_array()
            .unwrap()
            .contains(&json!("development.developer-descriptors")));
    }
}
#[test]
fn c1_selected_malformed_and_selected_oversized_remain_errors() {
    for table in ["observed_states", "v2_states"] {
        let f = F::new();
        let (kind, domain) = if table == "observed_states" {
            f.v1("project", "alpha", json!({}));
            ("project", "development")
        } else {
            f.v2("core-os", "alpha", json!({}));
            ("core-os", "core")
        };
        f.corrupt(table, kind, "alpha", "{");
        for command in ["computer-map", "inventory"] {
            let o = f.run(command, &["--domain", domain, "--limit", "1"]);
            assert!(!o.status.success());
            assert!(o.stdout.is_empty());
        }
    }
    let f = F::new();
    f.v2("core-os", "alpha", json!({}));
    f.corrupt(
        "v2_states",
        "core-os",
        "alpha",
        &json!({"payload":"x".repeat(8*1024*1024+1)}).to_string(),
    );
    for command in ["computer-map", "inventory"] {
        assert!(!f
            .run(command, &["--domain", "core", "--limit", "1"])
            .status
            .success());
    }
}
#[test]
fn c1_hidden_domains_profiles_and_noncanonical_rows_do_not_consume_slots() {
    let f = F::new();
    f.v2("core-os", "selected", json!({"ok":true}));
    f.v2("ai-ollama-model", "hidden", json!({}));
    f.corrupt("v2_states", "ai-ollama-model", "hidden", "{");
    f.v2("core-os", "00-forged", json!({}));
    Connection::open(f.db()).unwrap().execute("UPDATE v2_states SET attribution_profile='developer',state_json='{' WHERE subject='00-forged'",[]).unwrap();
    for command in ["computer-map", "inventory"] {
        let m = f.map(
            command,
            &["--domain", "core", "--profile", "core", "--limit", "1"],
        );
        assert_eq!(
            m["domains"]["core"]["collections"]["core-os"][0]["subject"],
            "selected"
        );
        assert_eq!(m["bounds"]["truncated"], false);
    }
}
#[test]
fn c1_large_authorized_collection_uses_requested_bound_before_global_ceiling() {
    let f = F::new();
    let mut c = Connection::open(f.db()).unwrap();
    let tx = c.transaction().unwrap();
    for n in 0..25002 {
        tx.execute("INSERT INTO v2_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES('core-os',?1,?2,'{}','synthetic','core','resolved')",rusqlite::params![format!("item:{n:05}"),AT]).unwrap();
    }
    tx.commit().unwrap();
    for command in ["computer-map", "inventory"] {
        let m = f.map(command, &["--domain", "core", "--limit", "1"]);
        assert_eq!(
            m["domains"]["core"]["collections"]["core-os"][0]["subject"],
            "item:00000"
        );
        assert_eq!(m["bounds"]["truncated"], true);
    }
}

#[test]
fn c1_valid_bounded_selection_preserves_default_current_and_legacy_results() {
    for legacy in [false, true] {
        let f = F::new();
        f.v1("project", "alpha", json!({"name":"alpha"}));
        f.v1("project_environment", "alpha", json!({"project":"alpha"}));
        // Core evidence must not acquire Developer project-alignment semantics.
        f.v2(
            "core-os",
            "system:os",
            json!({"project_id":"beta","kernel_release":"synthetic"}),
        );
        f.v2(
            "developer-descriptors",
            "developer-project:alpha",
            json!({"project_id":"alpha"}),
        );
        f.v2(
            "developer-toolchain-manager-installed",
            "global",
            json!({"scope":"user","tool":"python"}),
        );
        if legacy {
            Connection::open(f.db())
                .unwrap()
                .execute("UPDATE v2_schema_version SET version=3", [])
                .unwrap();
        }
        for command in ["computer-map", "inventory"] {
            let default = f.map(command, &[]);
            let mut bounded = f.map(command, &["--limit", "20"]);
            assert_eq!(bounded["bounds"]["truncated"], false);
            bounded.as_object_mut().unwrap().remove("bounds");
            // AI summary deliberately marks explicit limits partial, even when no items omitted.
            if let Some(summary) =
                bounded.pointer_mut("/domains/ai/collections/toolchain-summary/0")
            {
                summary.as_object_mut().unwrap().remove("partial");
            }
            assert_eq!(bounded, default);
        }
    }
}

#[test]
fn c1_unselected_malformed_siblings_keep_empty_keys_and_truthful_truncation() {
    let f = F::new();
    f.v1("project", "alpha", json!({"name":"alpha"}));
    f.v1("project_environment", "beta", json!({}));
    f.corrupt("observed_states", "project_environment", "beta", "{");
    f.v2("developer-descriptors", "developer-project:beta", json!({}));
    f.corrupt(
        "v2_states",
        "developer-descriptors",
        "developer-project:beta",
        "{",
    );
    for command in ["computer-map", "inventory"] {
        let m = f.map(command, &["--domain", "development", "--limit", "1"]);
        assert_eq!(
            m["domains"]["development"]["collections"]["v1-project_environment"],
            json!([])
        );
        assert_eq!(
            m["domains"]["development"]["collections"]["developer-descriptors"],
            json!([])
        );
        assert_eq!(
            m["bounds"]["truncated_collections"],
            json!([
                "development.developer-descriptors",
                "development.v1-project_environment"
            ])
        );
    }
}

#[test]
fn c1_selected_collections_share_existing_global_v2_byte_budget() {
    let f = F::new();
    for (kind, subject) in [
        ("core-os", "system:os"),
        ("core-hardware", "system:hardware"),
    ] {
        f.v2(kind, subject, json!({}));
        f.corrupt(
            "v2_states",
            kind,
            subject,
            &json!({"payload":"x".repeat(4*1024*1024)}).to_string(),
        );
    }
    for command in ["computer-map", "inventory"] {
        let o = f.run(command, &["--domain", "core", "--limit", "1"]);
        assert!(!o.status.success());
        assert!(o.stdout.is_empty());
    }
}

#[test]
fn c1_selected_state_and_coverage_share_existing_global_v2_byte_budget() {
    let f = F::new();
    f.v2(
        "core-os",
        "system:os",
        json!({"kernel_release":"synthetic"}),
    );
    v2_storage::put_v2_coverage(&f.db(), "core-os", "degraded", AT, Some("synthetic")).unwrap();
    Connection::open(f.db())
        .unwrap()
        .execute(
            "UPDATE v2_collector_coverage SET reason_code=?1 WHERE collector_id='core-os'",
            ["x".repeat(8 * 1024 * 1024)],
        )
        .unwrap();
    for command in ["computer-map", "inventory"] {
        let o = f.run(command, &["--domain", "core", "--limit", "1"]);
        assert!(!o.status.success());
        assert!(o.stdout.is_empty());
    }
}

#[test]
fn c1_selected_collections_share_existing_global_v2_record_ceiling() {
    let f = F::new();
    let mut c = Connection::open(f.db()).unwrap();
    let tx = c.transaction().unwrap();
    for kind in 0..51 {
        for item in 0..500 {
            tx.execute("INSERT INTO v2_states(state_type,subject,observed_at,state_json,state_hash,attribution_profile,attribution_status) VALUES(?1,?2,?3,'{}','synthetic','core','resolved')",rusqlite::params![format!("core-synthetic-{kind:02}"),format!("item:{item:03}"),AT]).unwrap();
        }
    }
    tx.commit().unwrap();
    for command in ["computer-map", "inventory"] {
        let o = f.run(command, &["--domain", "core", "--limit", "500"]);
        assert!(!o.status.success());
        assert!(o.stdout.is_empty());
        let m = f.map(command, &["--domain", "core", "--limit", "1"]);
        assert_eq!(
            m["domains"]["core"]["collections"]
                .as_object()
                .unwrap()
                .len(),
            51
        );
        assert!(m["domains"]["core"]["collections"]
            .as_object()
            .unwrap()
            .values()
            .all(|r| r.as_array().unwrap().len() == 1));
    }
}
