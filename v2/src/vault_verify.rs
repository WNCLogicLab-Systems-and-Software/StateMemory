use crate::v2_protocol::validate_v2_timestamp_text;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

pub const EXPECTED_SCHEMA: &str = "statememory.obsidian.v1";
pub const EXPECTED_SOURCE: &str = "statememory";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BrokenWikilink {
    pub source_file: String,
    pub target: String,
    pub raw_link: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FrontmatterIssue {
    pub file: String,
    pub issue: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PermissionIssue {
    pub path: String,
    pub mode: u32,
    pub issue: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultVerificationReport {
    pub generated_root: String,
    pub status: String,
    pub total_files: usize,
    pub markdown_files: usize,
    pub canvas_files: usize,
    pub base_files: usize,
    pub other_files: usize,
    pub valid_frontmatter_files: usize,
    pub total_wikilinks: usize,
    pub broken_wikilinks: Vec<BrokenWikilink>,
    pub frontmatter_issues: Vec<FrontmatterIssue>,
    pub permission_issues: Vec<PermissionIssue>,
}

impl VaultVerificationReport {
    pub fn to_json(&self) -> Value {
        json!({
            "generated_root": self.generated_root,
            "status": self.status,
            "total_files": self.total_files,
            "markdown_files": self.markdown_files,
            "canvas_files": self.canvas_files,
            "base_files": self.base_files,
            "other_files": self.other_files,
            "valid_frontmatter_files": self.valid_frontmatter_files,
            "total_wikilinks": self.total_wikilinks,
            "broken_wikilinks": self.broken_wikilinks,
            "frontmatter_issues": self.frontmatter_issues,
            "permission_issues": self.permission_issues,
        })
    }

    pub fn summary(&self) -> String {
        format!(
            "Vault verification [{}]: {} files checked ({} md, {} canvas, {} base). {} wikilinks ({} broken), {} frontmatter issues, {} permission issues.",
            self.status,
            self.total_files,
            self.markdown_files,
            self.canvas_files,
            self.base_files,
            self.total_wikilinks,
            self.broken_wikilinks.len(),
            self.frontmatter_issues.len(),
            self.permission_issues.len(),
        )
    }
}

#[derive(Debug)]
pub enum VaultVerifyError {
    NotFound(PathBuf),
    Io(std::io::Error),
}

impl fmt::Display for VaultVerifyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(path) => write!(
                formatter,
                "generated root does not exist: {}",
                path.display()
            ),
            Self::Io(error) => write!(formatter, "io error verifying vault: {error}"),
        }
    }
}

impl std::error::Error for VaultVerifyError {}

impl From<std::io::Error> for VaultVerifyError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

pub fn verify_vault(generated_root: &Path) -> Result<VaultVerificationReport, VaultVerifyError> {
    if !generated_root.is_dir() {
        return Err(VaultVerifyError::NotFound(generated_root.to_path_buf()));
    }

    let mut report = VaultVerificationReport {
        generated_root: generated_root.to_string_lossy().to_string(),
        status: "clean".to_string(),
        total_files: 0,
        markdown_files: 0,
        canvas_files: 0,
        base_files: 0,
        other_files: 0,
        valid_frontmatter_files: 0,
        total_wikilinks: 0,
        broken_wikilinks: Vec::new(),
        frontmatter_issues: Vec::new(),
        permission_issues: Vec::new(),
    };

    let mut all_files = Vec::new();
    let mut file_index = HashSet::new();

    collect_vault_files(
        generated_root,
        generated_root,
        &mut all_files,
        &mut file_index,
        &mut report,
    );

    for path in &all_files {
        let rel_str = path
            .strip_prefix(generated_root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();

        if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
            report.markdown_files += 1;
            verify_markdown_file(path, &rel_str, generated_root, &file_index, &mut report);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("canvas") {
            report.canvas_files += 1;
            verify_canvas_file(path, &rel_str, generated_root, &file_index, &mut report);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("base") {
            report.base_files += 1;
        } else {
            report.other_files += 1;
        }
    }

    report.total_files = all_files.len();

    if !report.broken_wikilinks.is_empty() || !report.frontmatter_issues.is_empty() {
        report.status = "errors".to_string();
    } else if !report.permission_issues.is_empty() {
        report.status = "warnings".to_string();
    } else {
        report.status = "clean".to_string();
    }

    Ok(report)
}

fn collect_vault_files(
    root: &Path,
    current_dir: &Path,
    all_files: &mut Vec<PathBuf>,
    file_index: &mut HashSet<String>,
    report: &mut VaultVerificationReport,
) {
    #[cfg(unix)]
    check_path_permissions(current_dir, true, report);

    let entries = match fs::read_dir(current_dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };

    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            collect_vault_files(root, &path, all_files, file_index, report);
        } else if path.is_file() {
            #[cfg(unix)]
            check_path_permissions(&path, false, report);

            if let Ok(rel) = path.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().to_string();
                file_index.insert(rel_str.clone());
                file_index.insert(format!("Generated/{rel_str}"));
                if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
                    file_index.insert(file_name.to_string());
                }
            }
            all_files.push(path);
        }
    }
}

#[cfg(unix)]
fn check_path_permissions(path: &Path, _is_dir: bool, report: &mut VaultVerificationReport) {
    if let Ok(metadata) = path.metadata() {
        let mode = metadata.permissions().mode() & 0o777;
        if (mode & 0o002) != 0 {
            report.permission_issues.push(PermissionIssue {
                path: path.to_string_lossy().to_string(),
                mode,
                issue: "world-writable permissions".to_string(),
            });
        }
    }
}

fn verify_markdown_file(
    path: &Path,
    rel_path: &str,
    generated_root: &Path,
    file_index: &HashSet<String>,
    report: &mut VaultVerificationReport,
) {
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) => {
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: format!("failed to read file: {e}"),
            });
            return;
        }
    };

    verify_frontmatter(&content, rel_path, report);
    extract_and_verify_wikilinks(&content, rel_path, generated_root, file_index, report);
}

fn verify_frontmatter(content: &str, rel_path: &str, report: &mut VaultVerificationReport) {
    if !content.starts_with("---\n") {
        report.frontmatter_issues.push(FrontmatterIssue {
            file: rel_path.to_string(),
            issue: "missing YAML frontmatter opening marker (---)".to_string(),
        });
        return;
    }

    let Some(closing) = content[4..].find("\n---\n") else {
        report.frontmatter_issues.push(FrontmatterIssue {
            file: rel_path.to_string(),
            issue: "missing YAML frontmatter closing marker (---)".to_string(),
        });
        return;
    };

    let frontmatter_text = &content[4..4 + closing];
    let mut fields = BTreeMap::new();

    for line in frontmatter_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim_matches('\'');
            fields.insert(key.to_string(), val.to_string());
        }
    }

    let mut has_issue = false;

    // 1. sm_schema
    match fields.get("sm_schema") {
        Some(s) if s == EXPECTED_SCHEMA => {}
        Some(s) => {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: format!("invalid sm_schema: '{s}', expected '{EXPECTED_SCHEMA}'"),
            });
        }
        None => {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: "missing sm_schema".to_string(),
            });
        }
    }

    // 2. sm_source
    match fields.get("sm_source") {
        Some(s) if s == EXPECTED_SOURCE => {}
        Some(s) => {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: format!("invalid sm_source: '{s}', expected '{EXPECTED_SOURCE}'"),
            });
        }
        None => {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: "missing sm_source".to_string(),
            });
        }
    }

    // 3. sm_generated
    match fields.get("sm_generated") {
        Some(s) if s == "true" => {}
        Some(s) => {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: format!("invalid sm_generated: '{s}', expected 'true'"),
            });
        }
        None => {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: "missing sm_generated".to_string(),
            });
        }
    }

    // 4. sm_type
    if let Some(stype) = fields.get("sm_type") {
        if stype.is_empty() {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: "empty sm_type".to_string(),
            });
        }
    } else {
        has_issue = true;
        report.frontmatter_issues.push(FrontmatterIssue {
            file: rel_path.to_string(),
            issue: "missing sm_type".to_string(),
        });
    }

    // 5. sm_observed_at
    if let Some(obs) = fields.get("sm_observed_at") {
        if validate_v2_timestamp_text(obs).is_err() {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: format!("invalid sm_observed_at timestamp: '{obs}'"),
            });
        }
    } else {
        has_issue = true;
        report.frontmatter_issues.push(FrontmatterIssue {
            file: rel_path.to_string(),
            issue: "missing sm_observed_at".to_string(),
        });
    }

    // 6. If sm_id is present, check version and last_verified
    if fields.contains_key("sm_id") {
        if !fields.contains_key("sm_version") {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: "entity note has sm_id but missing sm_version".to_string(),
            });
        }
        if let Some(verified) = fields.get("sm_last_verified") {
            if validate_v2_timestamp_text(verified).is_err() {
                has_issue = true;
                report.frontmatter_issues.push(FrontmatterIssue {
                    file: rel_path.to_string(),
                    issue: format!("invalid sm_last_verified timestamp: '{verified}'"),
                });
            }
        } else {
            has_issue = true;
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: "entity note has sm_id but missing sm_last_verified".to_string(),
            });
        }
    }

    if !has_issue {
        report.valid_frontmatter_files += 1;
    }
}

fn extract_and_verify_wikilinks(
    content: &str,
    rel_path: &str,
    generated_root: &Path,
    file_index: &HashSet<String>,
    report: &mut VaultVerificationReport,
) {
    let mut cursor = 0;
    while let Some(start) = content[cursor..].find("[[") {
        let abs_start = cursor + start;
        let Some(end) = content[abs_start + 2..].find("]]") else {
            break;
        };
        let abs_end = abs_start + 2 + end;
        let link_text = &content[abs_start + 2..abs_end];
        report.total_wikilinks += 1;

        verify_single_wikilink(link_text, rel_path, generated_root, file_index, report);
        cursor = abs_end + 2;
    }
}

fn verify_single_wikilink(
    link_text: &str,
    rel_path: &str,
    generated_root: &Path,
    file_index: &HashSet<String>,
    report: &mut VaultVerificationReport,
) {
    let normalized = link_text.replace(r"\|", "|");
    let target_part = normalized.split('|').next().unwrap_or("").trim();
    let file_part = target_part
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches('\\')
        .trim();

    // Intra-file links like [[#Section]] are always valid
    if file_part.is_empty() {
        return;
    }

    if !is_target_resolvable(file_part, generated_root, file_index) {
        report.broken_wikilinks.push(BrokenWikilink {
            source_file: rel_path.to_string(),
            target: file_part.to_string(),
            raw_link: format!("[[{link_text}]]"),
            reason: format!("target '{file_part}' not found in vault"),
        });
    }
}

fn verify_canvas_file(
    path: &Path,
    rel_path: &str,
    generated_root: &Path,
    file_index: &HashSet<String>,
    report: &mut VaultVerificationReport,
) {
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) => {
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: format!("failed to read canvas file: {e}"),
            });
            return;
        }
    };

    let canvas: Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(e) => {
            report.frontmatter_issues.push(FrontmatterIssue {
                file: rel_path.to_string(),
                issue: format!("invalid JSON in canvas file: {e}"),
            });
            return;
        }
    };

    if let Some(nodes) = canvas.get("nodes").and_then(Value::as_array) {
        for node in nodes {
            if node.get("type").and_then(Value::as_str) == Some("file") {
                if let Some(file_str) = node.get("file").and_then(Value::as_str) {
                    report.total_wikilinks += 1;
                    if !is_target_resolvable(file_str, generated_root, file_index) {
                        report.broken_wikilinks.push(BrokenWikilink {
                            source_file: rel_path.to_string(),
                            target: file_str.to_string(),
                            raw_link: format!(
                                "canvas node '{}'",
                                node.get("id").and_then(Value::as_str).unwrap_or("")
                            ),
                            reason: format!(
                                "canvas node file target '{file_str}' not found in vault"
                            ),
                        });
                    }
                }
            } else if node.get("type").and_then(Value::as_str) == Some("text") {
                if let Some(text) = node.get("text").and_then(Value::as_str) {
                    extract_and_verify_wikilinks(
                        text,
                        rel_path,
                        generated_root,
                        file_index,
                        report,
                    );
                }
            }
        }
    }
}

fn is_target_resolvable(target: &str, generated_root: &Path, file_index: &HashSet<String>) -> bool {
    // 1. Direct index match
    if file_index.contains(target) {
        return true;
    }
    if file_index.contains(&format!("{target}.md")) {
        return true;
    }
    if file_index.contains(&format!("{target}.canvas")) {
        return true;
    }

    // 2. Stripped Generated/ prefix
    if let Some(stripped) = target.strip_prefix("Generated/") {
        if file_index.contains(stripped)
            || file_index.contains(&format!("{stripped}.md"))
            || file_index.contains(&format!("{stripped}.canvas"))
        {
            return true;
        }
    }

    // 3. Basename match
    let basename = Path::new(target)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(target);
    if file_index.contains(basename)
        || file_index.contains(&format!("{basename}.md"))
        || file_index.contains(&format!("{basename}.canvas"))
    {
        return true;
    }

    // 4. Filesystem check relative to vault root (parent of generated_root) or generated_root
    let vault_root = generated_root.parent().unwrap_or(generated_root);
    let candidates = [
        generated_root.join(target),
        generated_root.join(format!("{target}.md")),
        generated_root.join(format!("{target}.canvas")),
        vault_root.join(target),
        vault_root.join(format!("{target}.md")),
        vault_root.join(format!("{target}.canvas")),
    ];

    candidates.iter().any(|p| p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn verify_vault_reports_clean_on_valid_files() {
        let root = tempdir().unwrap();
        let gen = root.path().join("Generated");
        fs::create_dir_all(gen.join("Systems")).unwrap();

        let note = "---\n\
sm_schema: \"statememory.obsidian.v1\"\n\
sm_source: \"statememory\"\n\
sm_generated: true\n\
sm_type: \"workstation\"\n\
sm_observed_at: \"2026-09-21T01:00:00Z\"\n\
sm_id: \"system:workstation\"\n\
sm_version: \"2.0.0-alpha.0\"\n\
sm_last_verified: \"2026-09-21T01:00:00Z\"\n\
sm_status: \"healthy\"\n\
---\n\n\
# Workstation\n\
See [[Generated/Systems/Workstation|Self]]\n";

        fs::write(gen.join("Systems/Workstation.md"), note).unwrap();

        let report = verify_vault(&gen).unwrap();
        assert_eq!(report.status, "clean");
        assert_eq!(report.markdown_files, 1);
        assert_eq!(report.valid_frontmatter_files, 1);
        assert_eq!(report.total_wikilinks, 1);
        assert!(report.broken_wikilinks.is_empty());
        assert!(report.frontmatter_issues.is_empty());
    }

    #[test]
    fn verify_vault_detects_broken_wikilink() {
        let root = tempdir().unwrap();
        let gen = root.path().join("Generated");
        fs::create_dir_all(&gen).unwrap();

        let note = "---\n\
sm_schema: \"statememory.obsidian.v1\"\n\
sm_source: \"statememory\"\n\
sm_generated: true\n\
sm_type: \"test\"\n\
sm_observed_at: \"2026-09-21T01:00:00Z\"\n\
---\n\n\
Link to [[NonExistent/Target|Ghost]]\n";

        fs::write(gen.join("Test.md"), note).unwrap();

        let report = verify_vault(&gen).unwrap();
        assert_eq!(report.status, "errors");
        assert_eq!(report.total_wikilinks, 1);
        assert_eq!(report.broken_wikilinks.len(), 1);
        assert_eq!(report.broken_wikilinks[0].target, "NonExistent/Target");
    }

    #[test]
    fn verify_vault_detects_missing_frontmatter() {
        let root = tempdir().unwrap();
        let gen = root.path().join("Generated");
        fs::create_dir_all(&gen).unwrap();

        fs::write(gen.join("Bad.md"), "# No Frontmatter Here\n").unwrap();

        let report = verify_vault(&gen).unwrap();
        assert_eq!(report.status, "errors");
        assert_eq!(report.frontmatter_issues.len(), 1);
        assert!(report.frontmatter_issues[0]
            .issue
            .contains("missing YAML frontmatter"));
    }
}
