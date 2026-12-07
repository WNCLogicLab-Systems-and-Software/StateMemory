//! LogicLab StateMemory Rust implementation.
//!
//! Rust is the accepted production implementation. The preserved Python V1
//! line remains a regression/reference oracle, not live service authority.

mod ai_context;
pub mod apt_history;
pub mod apt_logs;
pub mod attribution;
pub mod authorization;
pub mod bear_ingest;
pub mod bear_views;
pub mod bounded_process;
pub mod checkpoints;
pub mod chronology;
pub mod cli;
pub mod cli_format;
pub mod collectors;
pub mod command_failure_projection;
pub mod computer_map;
pub mod config;
pub mod context_scan;
pub mod control_server;
pub mod core_scan;
pub mod correlation;
pub mod coverage;
pub mod daily_views;
pub mod database_lock;
pub mod developer_scan;
mod diagnostic_current;
pub mod doctor;
pub mod environment_projection;
pub mod evidence_protocol;
pub mod gaming_scan;
pub mod generated_cleanup;
pub mod generated_manifest;
pub mod historical_access;
pub mod history;
pub mod importer;
pub mod incidents;
pub mod install;
pub mod ipc;
pub mod lifecycle;
pub mod linux_inotify;
pub mod live_server;
pub mod local_ai_scan;
pub mod observation;
pub mod obsidian_semantics;
pub mod profile;
pub mod project_metadata;
mod project_observation;
pub mod project_outcome;
pub mod project_views;
pub mod protocol;
pub mod reconcile;
pub mod resident_observer;
pub mod resident_service;
pub mod runtime_identity;
pub mod runtime_views;
pub mod scan;
pub mod setup_history_views;
pub mod snapshot;
pub mod storage;
pub mod system_provenance_views;
pub mod systemd;
pub mod targeted_observation;
pub mod timeline;
pub mod toolchain_scan;
pub mod v2_history;
pub mod v2_observation;
pub mod v2_protocol;
pub mod v2_snapshot;
pub mod v2_storage;
pub mod vault_provision;
pub mod vault_verify;

pub use profile::{Profile, ALL_PROFILES, DEFAULT_PROFILES};

/// Static identity for the migration-era daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildInfo {
    pub product: &'static str,
    pub version: &'static str,
    pub daemon: &'static str,
    pub authority: &'static str,
}

pub const BUILD_INFO: BuildInfo = BuildInfo {
    product: "LogicLab StateMemory",
    version: env!("CARGO_PKG_VERSION"),
    daemon: "statememoryd",
    authority: "observation-only",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_identity_remains_observation_only() {
        assert_eq!(BUILD_INFO.daemon, "statememoryd");
        assert_eq!(BUILD_INFO.authority, "observation-only");
    }

    #[test]
    fn default_profiles_are_core_only() {
        assert_eq!(DEFAULT_PROFILES, &[Profile::Core]);
    }

    #[test]
    fn profile_names_are_stable() {
        assert_eq!(Profile::Core.as_str(), "core");
        assert_eq!(Profile::PersonalDesktop.as_str(), "personal-desktop");
        assert_eq!(Profile::Developer.as_str(), "developer");
        assert_eq!(Profile::Gaming.as_str(), "gaming");
        assert_eq!(Profile::Ai.as_str(), "ai");
    }
}

pub mod source_capture;

mod hardware_observation;

pub mod runtime_relationships;
