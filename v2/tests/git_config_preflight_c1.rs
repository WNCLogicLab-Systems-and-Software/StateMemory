//! CS01: actual Rust collector, synthetic pinned-directory execution controls.
#![cfg(target_os = "linux")]
use serde_json::Value;
use statememory::bounded_process::{
    run_bounded, BoundedCommandStatus, DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_TIMEOUT,
};
use statememory::collectors::project::git_state_authorized;
use std::{
    fs::{self, File},
    os::{fd::AsRawFd, unix::fs::PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::{tempdir, TempDir};

struct Fixture {
    root: TempDir,
    repo: PathBuf,
    marker: PathBuf,
    helper: PathBuf,
}
impl Fixture {
    fn command_at(&self, directory: &Path, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.root.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .args([
                "--no-pager",
                "--no-optional-locks",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.untrackedCache=false",
                "-c",
                "core.attributesFile=/dev/null",
                "-C",
            ])
            .arg(directory)
            .args(args);
        command
    }
    fn run(&self, args: &[&str]) {
        let output = run_bounded(
            self.command_at(&self.repo, args),
            DEFAULT_TIMEOUT,
            DEFAULT_MAX_OUTPUT_BYTES,
        )
        .unwrap();
        assert_eq!(
            output.status(),
            BoundedCommandStatus::Success,
            "synthetic Git setup failed"
        );
    }
    fn new(destination: &str) -> Self {
        let root = tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let fixture = Self {
            repo,
            marker: root.path().join("executed"),
            helper: root.path().join("marker-helper"),
            root,
        };
        fixture.run(&["init", "--quiet", "--initial-branch=main"]);
        fs::write(fixture.repo.join("tracked"), "first").unwrap();
        fs::write(
            fixture.repo.join(".gitattributes"),
            "tracked filter=fixture\n",
        )
        .unwrap();
        fixture.run(&["add", "tracked", ".gitattributes"]);
        fixture.run(&["commit", "--quiet", "-m", "fixture"]);
        if destination == "config.worktree" {
            fixture.run(&["config", "extensions.worktreeConfig", "true"]);
        }
        fs::write(
            &fixture.helper,
            format!(
                "#!/bin/sh\nprintf x >> '{}'\nexit 1\n",
                fixture.marker.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&fixture.helper, fs::Permissions::from_mode(0o700)).unwrap();
        fixture.dirty();
        fixture
    }
    fn dirty(&self) {
        fs::write(self.repo.join("tracked"), "other").unwrap();
        File::open(self.repo.join("tracked"))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(2))
            .unwrap();
    }
    fn write_config(&self, destination: &str, contents: &[u8]) {
        let file = self.repo.join(".git").join(destination);
        let original = if destination == "config" {
            fs::read(&file).unwrap()
        } else {
            Vec::new()
        };
        let mut combined = contents.to_vec();
        combined.extend_from_slice(&original);
        fs::write(file, combined).unwrap();
    }
    fn positive_control(&self, label: &str) {
        let work = File::open(&self.repo).unwrap();
        let metadata = File::open(self.repo.join(".git")).unwrap();
        let base = format!("/proc/{}/fd", std::process::id());
        let work_path = PathBuf::from(format!("{base}/{}", work.as_raw_fd()));
        let git_path = format!("{base}/{}", metadata.as_raw_fd());
        let mut command = self.command_at(&work_path, &["status", "--porcelain"]);
        command
            .env("GIT_DIR", &git_path)
            .env("GIT_COMMON_DIR", &git_path)
            .env("GIT_WORK_TREE", &work_path);
        let _ = run_bounded(command, DEFAULT_TIMEOUT, DEFAULT_MAX_OUTPUT_BYTES).unwrap();
        assert!(
            self.marker.exists(),
            "positive control must execute helper: {label}"
        );
        fs::remove_file(&self.marker).unwrap();
        self.dirty();
    }
    fn state(&self) -> Value {
        git_state_authorized(&self.repo, &[self.root.path()])
    }
}
fn blocked(state: &Value) -> bool {
    state["probe_status"] == "failed"
        && state["probe_error"] == "git-indirect-metadata-unavailable"
        && state["is_repo"].is_null()
        && state["dirty"].is_null()
}

#[test]
fn cs01_bom_filter_sections_are_blocked_by_actual_collector() {
    let mut escaped = Vec::new();
    let mut cases = 0;
    let mut executed = 0;
    for destination in ["config", "config.worktree"] {
        for driver in ["clean", "process"] {
            for header in [
                "[filter \"fixture\"]",
                "[FiLtEr \"fixture\"]",
                "[filter.fixture]",
                " \t[filter \"fixture\"]",
            ] {
                let fixture = Fixture::new(destination);
                let text = format!(
                    "\u{feff}{header}\n{driver}='{}'\n",
                    fixture.helper.display()
                );
                fixture.write_config(destination, text.as_bytes());
                let label = format!("{destination}/{driver}/{header}");
                fixture.positive_control(&label);
                let state = fixture.state();
                cases += 1;
                if fixture.marker.exists() {
                    executed += 1;
                }
                if fixture.marker.exists() || !blocked(&state) {
                    escaped.push(label);
                }
            }
        }
    }
    println!("CS01 filter positive controls and actual collector cases: {cases}; actual collector helper executions: {executed}");
    assert!(
        escaped.is_empty(),
        "BOM filter escaped actual Rust preflight: {escaped:?}"
    );
}
#[test]
fn cs01_bom_include_sections_are_blocked_by_actual_collector() {
    let mut escaped = Vec::new();
    let mut cases = 0;
    let mut executed = 0;
    for destination in ["config", "config.worktree"] {
        for header in [
            "[include]",
            "[InClUdE]",
            " \t[include]",
            "[includeIf \"onbranch:main\"]",
        ] {
            let fixture = Fixture::new(destination);
            let included = fixture.root.path().join("included-config");
            fs::write(
                &included,
                format!(
                    "[filter \"fixture\"]\nclean='{}'\n",
                    fixture.helper.display()
                ),
            )
            .unwrap();
            let text = format!("\u{feff}{header}\npath={}\n", included.display());
            fixture.write_config(destination, text.as_bytes());
            let label = format!("{destination}/{header}");
            fixture.positive_control(&label);
            let state = fixture.state();
            cases += 1;
            if fixture.marker.exists() {
                executed += 1;
            }
            if fixture.marker.exists() || !blocked(&state) {
                escaped.push(label);
            }
        }
    }
    println!("CS01 include positive controls and actual collector cases: {cases}; actual collector helper executions: {executed}");
    assert!(
        escaped.is_empty(),
        "BOM include escaped actual Rust preflight: {escaped:?}"
    );
}
#[test]
fn cs01_ordinary_bom_and_comment_prefix_remain_supported() {
    for destination in ["config", "config.worktree"] {
        for prefix in ["\u{feff}", "\u{feff}# synthetic comment\r\n", ""] {
            let fixture = Fixture::new(destination);
            fixture.write_config(
                destination,
                format!("{prefix}[core]\nfilemode=true\n").as_bytes(),
            );
            let state = fixture.state();
            assert_eq!(state["probe_status"], "healthy");
            assert_eq!(state["dirty"], true);
            assert!(!fixture.marker.exists());
        }
    }
}
#[test]
fn cs01_unsafe_config_capture_is_structurally_unavailable() {
    for destination in ["config", "config.worktree"] {
        for contents in [
            vec![0xff, 0xfe, b'[', 0, b'f', 0],
            vec![0xfe, 0xff, 0, b'['],
            vec![0, 0, 0xfe, 0xff],
            vec![b'#'; 65537],
        ] {
            let fixture = Fixture::new(destination);
            fixture.write_config(destination, &contents);
            assert!(
                blocked(&fixture.state()),
                "unsafe encoding or capture must fail closed"
            );
            assert!(!fixture.marker.exists());
        }
    }
}
