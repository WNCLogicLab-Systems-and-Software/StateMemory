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
