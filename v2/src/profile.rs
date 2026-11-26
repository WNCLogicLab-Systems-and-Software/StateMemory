use std::fmt;

/// StateMemory ingestion and diagnostic profiles.
///
/// Profiles are additive and bound collection scopes.
/// Core is enabled by default for every installation.
/// A disabled profile never runs its collection code or system probes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Profile {
    Core,
    Developer,
    Gaming,
    Ai,
    PersonalDesktop,
    Work,
}

impl Profile {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "core" => Some(Self::Core),
            "developer" | "dev" => Some(Self::Developer),
            "gaming" | "game" => Some(Self::Gaming),
            "ai" | "local-ai" | "local_ai" => Some(Self::Ai),
            "personal" | "personal-desktop" | "personal_desktop" => Some(Self::PersonalDesktop),
            "work" => Some(Self::Work),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Developer => "developer",
            Self::Gaming => "gaming",
            Self::Ai => "ai",
            Self::PersonalDesktop => "personal-desktop",
            Self::Work => "work",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Core => "Core (Hardware & OS)",
            Self::Developer => "Developer Environment",
            Self::Gaming => "Gaming & Graphics",
            Self::Ai => "Local AI Systems",
            Self::PersonalDesktop => "Personal Desktop Context",
            Self::Work => "Work Context",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Core => "Hardware, OS, storage, graphics devices, and connected displays",
            Self::Developer => {
                "Projects, code repositories, runtimes (Python, Node, Rust), and toolchains"
            }
            Self::Gaming => {
                "Steam libraries, Proton, Wine prefixes, and graphics acceleration capability"
            }
            Self::Ai => "Local AI engines (Ollama, vLLM), models, and diagnostic service health",
            Self::PersonalDesktop => {
                "Desktop activity, window focus provenance, and personal workspace state"
            }
            Self::Work => "Work workspace boundaries, enterprise projects, and project outcomes",
        }
    }

    pub fn matches_collector(self, collector_id: &str) -> bool {
        let id = collector_id.to_lowercase();
        match self {
            Self::Core => {
                id.starts_with("core_")
                    || id.starts_with("core-")
                    || id == "apt"
                    || id == "systemd"
                    || id == "core"
            }
            Self::Developer => {
                id.starts_with("developer")
                    || id.starts_with("toolchain")
                    || id.starts_with("project")
                    || id.starts_with("runtime")
                    || id == "nvm"
                    || id == "uv"
                    || id == "rustup"
                    || id == "mise"
            }
            Self::Gaming => {
                id.starts_with("gaming")
                    || id.contains("steam")
                    || id.contains("proton")
                    || id.contains("wine")
            }
            Self::Ai => {
                id.starts_with("local_ai")
                    || id.starts_with("local-ai")
                    || id.contains("ollama")
                    || id.contains("vllm")
            }
            Self::PersonalDesktop => {
                id.starts_with("context") || id.contains("desktop") || id.contains("window")
            }
            Self::Work => id.starts_with("work") || id.contains("incident"),
        }
    }

    pub fn matches_state_type(self, state_type: &str) -> bool {
        let st = state_type.to_lowercase();
        match self {
            Self::Core => {
                st.starts_with("core-")
                    || st.starts_with("core_")
                    || st == "system_hardware"
                    || st == "display_device"
                    || st == "storage_device"
                    || st == "graphics_device"
                    || st == "operating_system"
                    || st == "core_os"
                    || st == "hardware"
                    || st == "system"
                    || st == "apt"
                    || st == "systemd"
            }
            Self::Developer => {
                st.starts_with("developer-")
                    || st.starts_with("developer_")
                    || st == "git_repository"
                    || st == "developer_runtime"
                    || st == "toolchain_installation"
                    || st == "project_metadata"
                    || st == "project"
                    || st == "runtime"
                    || st == "project_environment"
                    || st == "project_descriptor"
                    || st == "project_descriptors"
            }
            Self::Gaming => {
                st.starts_with("gaming-")
                    || st.starts_with("gaming_")
                    || st == "gaming_resource"
                    || st == "steam_library"
                    || st == "proton_prefix"
                    || st.contains("steam")
                    || st.contains("game")
            }
            Self::Ai => {
                st.starts_with("ai-")
                    || st.starts_with("ai_")
                    || st == "local_ai_service"
                    || st == "local_ai_model"
                    || st.contains("ai_")
                    || st.contains("ollama")
            }
            Self::PersonalDesktop => {
                st.starts_with("desktop-")
                    || st == "desktop_activity"
                    || st == "window_context"
                    || st.contains("context")
            }
            Self::Work => st.starts_with("work-") || st == "work_workspace" || st == "incident",
        }
    }
}

pub fn is_collector_authorized(profiles: &[Profile], collector_id: &str) -> bool {
    profiles.iter().any(|p| p.matches_collector(collector_id))
}

pub fn is_state_authorized(profiles: &[Profile], state_type: &str) -> bool {
    profiles.iter().any(|p| p.matches_state_type(state_type))
}

impl fmt::Display for Profile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

pub const ALL_PROFILES: &[Profile] = &[
    Profile::Core,
    Profile::Developer,
    Profile::Gaming,
    Profile::Ai,
    Profile::PersonalDesktop,
    Profile::Work,
];

pub const DEFAULT_PROFILES: &[Profile] = &[Profile::Core];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profiles_are_core_only() {
        assert_eq!(DEFAULT_PROFILES, &[Profile::Core]);
    }

    #[test]
    fn parses_canonical_and_friendly_profile_names() {
        assert_eq!(Profile::parse("core"), Some(Profile::Core));
        assert_eq!(Profile::parse("developer"), Some(Profile::Developer));
        assert_eq!(Profile::parse("dev"), Some(Profile::Developer));
        assert_eq!(Profile::parse("gaming"), Some(Profile::Gaming));
        assert_eq!(Profile::parse("ai"), Some(Profile::Ai));
        assert_eq!(Profile::parse("local-ai"), Some(Profile::Ai));
        assert_eq!(Profile::parse("personal"), Some(Profile::PersonalDesktop));
        assert_eq!(
            Profile::parse("personal-desktop"),
            Some(Profile::PersonalDesktop)
        );
        assert_eq!(Profile::parse("work"), Some(Profile::Work));
        assert_eq!(Profile::parse("unknown"), None);
    }

    #[test]
    fn stable_serialization_strings() {
        assert_eq!(Profile::Core.as_str(), "core");
        assert_eq!(Profile::Developer.as_str(), "developer");
        assert_eq!(Profile::Gaming.as_str(), "gaming");
        assert_eq!(Profile::Ai.as_str(), "ai");
        assert_eq!(Profile::PersonalDesktop.as_str(), "personal-desktop");
        assert_eq!(Profile::Work.as_str(), "work");
    }
}
