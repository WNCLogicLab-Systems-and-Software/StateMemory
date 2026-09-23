//! LogicLab StateMemory Rust implementation.
//!
//! Rust is the accepted production implementation. The preserved Python V1
//! line remains a regression/reference oracle, not live service authority.

pub mod apt_history;
pub mod apt_logs;
pub mod bear_ingest;
pub mod bear_views;
pub mod checkpoints;
pub mod cli;
pub mod collectors;
pub mod computer_map;
pub mod config;
pub mod context_scan;
pub mod core_scan;
pub mod correlation;
pub mod coverage;
pub mod daily_views;
pub mod developer_scan;
pub mod generated_cleanup;
pub mod history;
pub mod importer;
pub mod incidents;
pub mod ipc;
pub mod lifecycle;
pub mod linux_inotify;
pub mod live_server;
pub mod local_ai_scan;
pub mod observation;
pub mod obsidian_semantics;
pub mod project_metadata;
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
pub mod toolchain_scan;
pub mod v2_history;
pub mod v2_observation;
pub mod v2_protocol;
pub mod v2_snapshot;
pub mod v2_storage;

/// StateMemory ingestion profiles.
///
/// Profiles are additive. `Core` is expected to be enabled for every installation.
/// Profiles choose collectors; they never relax privacy or authority boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Profile {
    Core,
    PersonalDesktop,
    Developer,
    Gaming,
    Ai,
}

impl Profile {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::PersonalDesktop => "personal-desktop",
            Self::Developer => "developer",
            Self::Gaming => "gaming",
            Self::Ai => "ai",
        }
    }
}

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

/// Default profile set for the V2 foundation.
pub const DEFAULT_PROFILES: &[Profile] = &[Profile::Core];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_identity_remains_observation_only() {
        assert_eq!(BUILD_INFO.daemon, "statememoryd");
        assert_eq!(BUILD_INFO.authority, "observation-only");
    }

    #[test]
    fn core_is_the_only_default_profile() {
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
