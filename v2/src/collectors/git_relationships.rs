//! Root-scoped metadata incarnations and strictly local Git comparisons.
//! No raw metadata locations or upstream configuration values are published.
use super::project::{
    authorized_directory, indirect_metadata_safe, resolve_worktree_pointers_authorized,
    GitProbeOutcome,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub(super) fn approved_path(path: &Path, roots: &[&Path]) -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    let path = super::project::normalized(&if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    })?;
    let absolute_roots: Vec<_> = roots
        .iter()
        .filter_map(|r| {
            super::project::normalized(&if r.is_absolute() {
                r.to_path_buf()
            } else {
                cwd.join(r)
            })
        })
        .collect();
    let root = absolute_roots
        .iter()
        .filter(|r| path.starts_with(r))
        .max_by_key(|r| r.components().count())?;
    let resolved = if path.symlink_metadata().ok()?.file_type().is_symlink() {
        if path.parent() != Some(root.as_path()) {
            return None;
        }
        let target = path.canonicalize().ok()?;
        if target.parent() != Some(root.as_path()) {
            return None;
        }
        target
    } else {
        path
    };
    authorized_directory(&resolved, &[root.as_path()])?;
    Some(resolved)
}
fn opaque(domain: &str, parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    h.update(domain.as_bytes());
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p);
    }
    format!("{domain}:{:x}", h.finalize())
}
fn incarnation(file: &File) -> Option<Vec<u8>> {
    let m = file.metadata().ok()?;
    let birth = m.created().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(
        format!(
            "{}:{}:{}:{}",
            m.dev(),
            m.ino(),
            birth.as_secs(),
            birth.subsec_nanos()
        )
        .into_bytes(),
    )
}
fn identity(path: &Path, roots: &[&Path]) -> Option<(String, String)> {
    let root = roots
        .iter()
        .copied()
        .filter(|r| path.starts_with(r))
        .max_by_key(|r| r.components().count())?;
    let (git, common) = if path.join(".git").symlink_metadata().ok()?.is_dir() {
        (path.join(".git"), None)
    } else {
        resolve_worktree_pointers_authorized(path, roots)?
    };
    let common = match common {
        Some(common) => Some(common),
        None => match git.join("commondir").symlink_metadata() {
            Ok(_) => {
                let bytes = super::project::pointer_bytes(&git.join("commondir"), roots)?;
                let text = std::str::from_utf8(&bytes).ok()?.trim();
                if text.is_empty() {
                    return None;
                }
                let target = Path::new(text);
                Some(super::project::normalized(&if target.is_absolute() {
                    target.to_path_buf()
                } else {
                    git.join(target)
                })?)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return None,
        },
    };
    let common = common.as_ref().unwrap_or(&git);
    let gd = authorized_directory(&git, roots)?;
    let cd = authorized_directory(common, roots)?;
    let wd = authorized_directory(path, roots)?;
    if !indirect_metadata_safe(&gd) || !indirect_metadata_safe(&cd) {
        return None;
    }
    let gi = incarnation(&gd)?;
    let ci = incarnation(&cd)?;
    let wi = incarnation(&wd)?;
    let repo = opaque(
        "repo",
        &[
            root.as_os_str().as_bytes(),
            common.as_os_str().as_bytes(),
            &ci,
        ],
    );
    let work = opaque(
        "worktree",
        &[
            repo.as_bytes(),
            path.as_os_str().as_bytes(),
            git.as_os_str().as_bytes(),
            &gi,
            &wi,
        ],
    );
    Some((repo, work))
}
fn valid_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_ref(s: &str) -> bool {
    s.starts_with("refs/")
        && s.len() <= 1024
        && !s.contains([' ', '\t', '\n', '\r', ':', '?', '*', '[', '\\', '~', '^'])
        && !s.contains("..")
        && !s.contains("@{")
        && !s.chars().any(char::is_control)
        && !s.ends_with('/')
}
fn outcome(p: GitProbeOutcome) -> Result<String, &'static str> {
    match p {
        GitProbeOutcome::Success(s) => Ok(s),
        GitProbeOutcome::Timeout => Err("timeout"),
        GitProbeOutcome::OutputLimit => Err("output_limit"),
        GitProbeOutcome::PermissionDenied => Err("permission_denied"),
        GitProbeOutcome::ExecutableNotFound => Err("missing_executable"),
        _ => Err("failed"),
    }
}
fn config(p: GitProbeOutcome) -> Result<Option<String>, &'static str> {
    match p {
        GitProbeOutcome::Failed { code: Some(1), .. } => Ok(None),
        x => outcome(x).map(Some),
    }
}
fn upstream(
    path: &Path,
    g: &Value,
    repo: &str,
    probe: &mut impl FnMut(&Path, &[&str]) -> GitProbeOutcome,
) -> Value {
    let mut u = json!({"status":"unavailable","probe_status":"unavailable","branch_ref":null,"target_ref":null,"local_target":null,"ahead":null,"behind":null,"diverged":null,"shallow":null,"comparison_status":"unavailable","comparison_basis":"local_refs","retained":false});
    let shallow_error = match outcome(probe(path, &["rev-parse", "--is-shallow-repository"])) {
        Ok(s) if s == "true" => {
            u["shallow"] = json!(true);
            None
        }
        Ok(s) if s == "false" => {
            u["shallow"] = json!(false);
            None
        }
        Ok(_) => Some("malformed_output"),
        Err(e) => Some(e),
    };
    let result = (|| -> Result<(), &'static str> {
        if g["probe_results"]["head"] == "unborn" {
            u["status"] = json!("unborn");
            u["comparison_status"] = json!("not_applicable");
            return Ok(());
        }
        if g["detached"] == true {
            u["status"] = json!("detached");
            u["comparison_status"] = json!("not_applicable");
            return Ok(());
        }
        let branch = g["branch"]
            .as_str()
            .filter(|_| g["probe_results"]["branch"] == "verified")
            .ok_or("branch_unavailable")?;
        u["branch_ref"] = json!(opaque("branch", &[repo.as_bytes(), branch.as_bytes()]));
        let merge = config(probe(
            path,
            &["config", "--get", &format!("branch.{branch}.merge")],
        ))?;
        let remote = config(probe(
            path,
            &["config", "--get", &format!("branch.{branch}.remote")],
        ))?;
        if merge.is_none() && remote.is_none() {
            u["status"] = json!("not_configured");
            u["comparison_status"] = json!("not_applicable");
            return Ok(());
        }
        if merge.as_deref().map_or(true, |s| !valid_ref(s))
            || remote
                .as_deref()
                .map_or(true, |s| s.is_empty() || s.contains('\n'))
        {
            return Err("configuration_incomplete");
        }
        let target = outcome(probe(
            path,
            &[
                "for-each-ref",
                "--format=%(upstream)",
                &format!("refs/heads/{branch}"),
            ],
        ))?;
        if !valid_ref(&target) {
            return Err("tracking_ref_unavailable");
        }
        u["target_ref"] = json!(opaque("upstream", &[repo.as_bytes(), target.as_bytes()]));
        match probe(path, &["rev-parse", "--verify", "--quiet", &target]) {
            GitProbeOutcome::Success(oid) if valid_oid(&oid) => u["local_target"] = json!(oid),
            GitProbeOutcome::Failed { code: Some(1), .. } => {
                u["status"] = json!("missing_local_ref");
                u["comparison_status"] = json!("missing_local_ref");
                return Ok(());
            }
            p => {
                outcome(p)?;
                return Err("malformed_output");
            }
        }
        u["status"] = json!("configured");
        let head = g["head"]
            .as_str()
            .filter(|s| valid_oid(s) && g["probe_results"]["head"] == "verified")
            .ok_or("head_unavailable")?;
        if let Some(error) = shallow_error {
            return Err(error);
        }
        if u["shallow"] == true {
            u["comparison_status"] = json!("shallow");
            return Ok(());
        }
        let expression = format!(
            "{head}...{}",
            u["local_target"]
                .as_str()
                .ok_or("tracking_ref_unavailable")?
        );
        let counts = outcome(probe(
            path,
            &["rev-list", "--left-right", "--count", &expression, "--"],
        ))?;
        let counts: Vec<_> = counts.split_whitespace().collect();
        if counts.len() != 2 {
            return Err("malformed_output");
        }
        let ahead = counts[0].parse::<u64>().map_err(|_| "malformed_output")?;
        let behind = counts[1].parse::<u64>().map_err(|_| "malformed_output")?;
        u["ahead"] = json!(ahead);
        u["behind"] = json!(behind);
        u["diverged"] = json!(ahead > 0 && behind > 0);
        u["comparison_status"] = json!("verified");
        Ok(())
    })();
    match result {
        Ok(()) => u["probe_status"] = json!(shallow_error.unwrap_or("verified")),
        Err(s) => u["probe_status"] = json!(s),
    }
    u
}
pub(super) fn observe(
    path: &Path,
    roots: &[&Path],
    git: &Value,
    probe: &mut impl FnMut(&Path, &[&str]) -> GitProbeOutcome,
) -> Value {
    let mut r = json!({"identity_status":"unavailable","repository_ref":null,"worktree_ref":null,"upstream":{"status":"unavailable","probe_status":"identity_unavailable","ahead":null,"behind":null,"retained":false}});
    let Some(before) = identity(path, roots) else {
        return r;
    };
    r["identity_status"] = json!("verified");
    r["repository_ref"] = json!(before.0);
    r["worktree_ref"] = json!(before.1);
    if git["is_repo"] == true {
        r["upstream"] = upstream(
            path,
            git,
            r["repository_ref"].as_str().unwrap_or_default(),
            probe,
        );
    }
    if identity(path, roots).as_ref() != Some(&before) {
        r = json!({"identity_status":"unavailable","repository_ref":null,"worktree_ref":null,"upstream":{"status":"unavailable","probe_status":"identity_changed","ahead":null,"behind":null,"retained":false}});
    }
    r
}
/// Identity continuity must be established by this attempt, never by hidden or
/// unrelated predecessors. Upstream comparisons additionally bind both OIDs.
pub(crate) fn same_identity(a: &Value, b: &Value) -> bool {
    a["identity_status"] == "verified"
        && b["identity_status"] == "verified"
        && a["repository_ref"].is_string()
        && a["repository_ref"] == b["repository_ref"]
        && a["worktree_ref"] == b["worktree_ref"]
}
pub(crate) fn retain(current: &mut Value, previous: &Value) -> bool {
    if !same_identity(current, previous) {
        return false;
    }
    let c = &mut current["upstream"];
    let p = &previous["upstream"];
    if c["probe_status"] == "verified"
        || c["branch_ref"].is_null()
        || c["branch_ref"] != p["branch_ref"]
        || (!c["target_ref"].is_null() && c["target_ref"] != p["target_ref"])
        || (!c["local_target"].is_null() && c["local_target"] != p["local_target"])
    {
        return false;
    }
    // Authoritative absence survives an independent shallow-probe failure.
    // Only the unknown shallow observation can retain earlier evidence here.
    if matches!(
        c["status"].as_str(),
        Some("not_configured" | "missing_local_ref" | "detached" | "unborn")
    ) {
        let retained = c["shallow"].is_null() && !p["shallow"].is_null();
        if retained {
            c["shallow"] = p["shallow"].clone();
        }
        c["retained"] = json!(retained);
        return retained;
    }
    // Counts bind the local HEAD as well; the caller checks the current HEAD.
    let mut retained = false;
    if c["status"] == "unavailable" && p["status"].as_str().is_some_and(|s| s != "unavailable") {
        c["status"] = p["status"].clone();
        retained = true;
    }
    for field in [
        "target_ref",
        "local_target",
        "ahead",
        "behind",
        "diverged",
        "shallow",
    ] {
        if c[field].is_null() && !p[field].is_null() {
            c[field] = p[field].clone();
            retained = true;
        }
    }
    c["retained"] = json!(retained);
    retained
}
/// Public extensions admit only structural fields; arbitrary stored additions
/// and configuration/error text never become ordinary relationship evidence.
pub fn project(value: &Value) -> Option<Value> {
    let object = value.as_object()?;
    let mut r = serde_json::Map::new();
    for key in ["repository_ref", "worktree_ref"] {
        let v = object.get(key).and_then(Value::as_str).filter(|s| {
            s.len() <= 80
                && s.split_once(':').is_some_and(|(d, h)| {
                    matches!(d, "repo" | "worktree")
                        && h.len() == 64
                        && h.bytes().all(|b| b.is_ascii_hexdigit())
                })
        });
        r.insert(key.into(), json!(v));
    }
    r.insert(
        "identity_status".into(),
        json!(if value["identity_status"] == "verified"
            && r["repository_ref"].is_string()
            && r["worktree_ref"].is_string()
        {
            "verified"
        } else {
            "unavailable"
        }),
    );
    let u = &value["upstream"];
    let mut p = serde_json::Map::new();
    for key in ["status", "probe_status", "comparison_status"] {
        let s = u[key]
            .as_str()
            .filter(|s| {
                matches!(
                    *s,
                    "configured"
                        | "not_configured"
                        | "missing_local_ref"
                        | "detached"
                        | "unborn"
                        | "unavailable"
                        | "verified"
                        | "shallow"
                        | "failed"
                        | "timeout"
                        | "output_limit"
                        | "permission_denied"
                        | "missing_executable"
                        | "malformed_output"
                        | "branch_unavailable"
                        | "head_unavailable"
                        | "configuration_incomplete"
                        | "tracking_ref_unavailable"
                        | "identity_unavailable"
                        | "identity_changed"
                        | "not_applicable"
                )
            })
            .unwrap_or("unavailable");
        p.insert(key.into(), json!(s));
    }
    for key in ["branch_ref", "target_ref"] {
        p.insert(
            key.into(),
            json!(u[key].as_str().filter(|s| s.len() <= 80
                && s.split_once(':')
                    .is_some_and(|(d, h)| matches!(d, "branch" | "upstream")
                        && h.len() == 64
                        && h.bytes().all(|b| b.is_ascii_hexdigit())))),
        );
    }
    for key in ["ahead", "behind"] {
        p.insert(key.into(), json!(u[key].as_u64()));
    }
    for key in ["diverged", "shallow", "retained"] {
        p.insert(key.into(), json!(u[key].as_bool()));
    }
    p.insert("comparison_basis".into(), json!("local_refs"));
    r.insert("upstream".into(), Value::Object(p));
    Some(Value::Object(r))
}
pub fn scoped_records(
    database: &Path,
    profiles: &[crate::profile::Profile],
) -> Result<Vec<Value>, crate::storage::StorageError> {
    if !profiles.contains(&crate::profile::Profile::Developer) || !database.exists() {
        return Ok(Vec::new());
    }
    let conn = crate::storage::open_database_read_only(database)?;
    let attr = crate::storage::table_has_column(&conn, "observed_states", "attribution_status")?;
    let sql = if attr {
        "SELECT subject,observed_at,CASE WHEN length(CAST(state_json AS BLOB)) <= 1048576 THEN state_json ELSE NULL END FROM observed_states WHERE state_type='project' AND attribution_profile='developer' AND attribution_status='resolved' ORDER BY subject"
    } else {
        "SELECT subject,observed_at,CASE WHEN length(CAST(state_json AS BLOB)) <= 1048576 THEN state_json ELSE NULL END FROM observed_states WHERE state_type='project' ORDER BY subject"
    };
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut records = Vec::new();
    let mut source_bytes = 0usize;
    let mut source_rows = 0usize;
    for row in rows {
        let (subject, at, text) = row?;
        let text = text.ok_or(crate::storage::StorageError::Invalid(
            "relationship evidence limit exceeded",
        ))?;
        source_bytes = source_bytes.saturating_add(text.len());
        source_rows += 1;
        if source_bytes > crate::v2_protocol::MAX_V2_SNAPSHOT_BYTES
            || source_rows > crate::v2_protocol::MAX_V2_RECORDS_PER_COLLECTOR
        {
            return Err(crate::storage::StorageError::Invalid(
                "relationship evidence limit exceeded",
            ));
        }
        let state: Value = serde_json::from_str(&text)?;
        if let Some(rel) = project(&state["git"]["relationships"]) {
            records.push(json!({"subject":subject,"observed_at":at,"relationships":rel}));
        }
    }
    Ok(records)
}
pub fn markdown(project_state: &Value) -> Vec<String> {
    let Some(r) = project(&project_state["git"]["relationships"]) else {
        return Vec::new();
    };
    let u = &r["upstream"];
    let label = |v: &Value| v.as_str().unwrap_or("unknown").to_owned();
    let count = |v: &Value| {
        v.as_u64()
            .map(|n| n.to_string())
            .unwrap_or_else(|| "unknown".into())
    };
    vec![
        "## Repository relationships".into(),
        String::new(),
        format!(
            "- Repository reference: `{}` ({})",
            label(&r["repository_ref"]),
            label(&r["identity_status"])
        ),
        format!("- Worktree reference: `{}`", label(&r["worktree_ref"])),
        format!(
            "- Upstream: {} (probe: {})",
            label(&u["status"]),
            label(&u["probe_status"])
        ),
        format!(
            "- Local-reference comparison: ahead {}, behind {}; {}{}",
            count(&u["ahead"]),
            count(&u["behind"]),
            label(&u["comparison_status"]),
            if u["retained"] == true {
                " (retained evidence)"
            } else {
                ""
            }
        ),
        "- Counts compare locally available references; remote-server state is unknown.".into(),
        String::new(),
    ]
}
