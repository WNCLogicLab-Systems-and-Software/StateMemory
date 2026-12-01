use crate::profile::Profile;

pub const UNKNOWN_PROFILE: &str = "unknown";
pub const STATUS_RESOLVED: &str = "resolved";
pub const STATUS_UNRESOLVED: &str = "unresolved";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributionStatus {
    Resolved,
    Unresolved,
}

impl AttributionStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Resolved => STATUS_RESOLVED,
            Self::Unresolved => STATUS_UNRESOLVED,
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            STATUS_RESOLVED => Self::Resolved,
            _ => Self::Unresolved,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attribution {
    pub profile: Option<Profile>,
    pub status: AttributionStatus,
}

impl Attribution {
    pub const fn resolved(profile: Profile) -> Self {
        Self {
            profile: Some(profile),
            status: AttributionStatus::Resolved,
        }
    }

    pub const fn unresolved() -> Self {
        Self {
            profile: None,
            status: AttributionStatus::Unresolved,
        }
    }

    pub const fn profile_str(&self) -> &'static str {
        match (self.status, self.profile) {
            (AttributionStatus::Resolved, Some(p)) => p.as_str(),
            _ => UNKNOWN_PROFILE,
        }
    }

    pub const fn status_str(&self) -> &'static str {
        self.status.as_str()
    }

    pub fn from_db_fields(profile: Option<&str>, status: Option<&str>) -> Self {
        let parsed_status = status
            .map(AttributionStatus::parse)
            .unwrap_or(AttributionStatus::Unresolved);
        if parsed_status != AttributionStatus::Resolved {
            return Self::unresolved();
        }
        match profile.and_then(Profile::parse) {
            Some(p) => Self::resolved(p),
            None => Self::unresolved(),
        }
    }

    /// Returns true strictly when attribution is resolved to an enabled profile.
    /// Ambiguous/unresolved records (`unknown`) are NEVER visible in ordinary views.
    pub fn is_visible_in_ordinary_view(&self, enabled_profiles: &[Profile]) -> bool {
        self.status == AttributionStatus::Resolved
            && self.profile.is_some_and(|p| enabled_profiles.contains(&p))
    }
}

impl Default for Attribution {
    fn default() -> Self {
        Self::unresolved()
    }
}

pub fn classify_v1_state(state_type: &str) -> Attribution {
    match state_type {
        "project" | "runtime" | "project_environment" => Attribution::resolved(Profile::Developer),
        _ => Attribution::unresolved(),
    }
}

pub fn classify_v1_coverage(collector_id: &str) -> Attribution {
    if matches!(
        collector_id,
        "projects"
            | "path"
            | "nvm"
            | "uv"
            | "rustup"
            | "project-python-environments"
            | "project-descriptors"
    ) {
        return Attribution::resolved(Profile::Developer);
    }
    let lower = collector_id.to_ascii_lowercase();
    if lower == "apt" || lower.starts_with("core-") || lower.starts_with("core_") {
        return Attribution::resolved(Profile::Core);
    }
    Attribution::unresolved()
}

pub fn classify_v1_event(event_type: &str, category: &str, source: &str) -> Attribution {
    let source_l = source.to_ascii_lowercase();
    if source_l == "bear" {
        return Attribution::resolved(Profile::Ai);
    }
    if source_l == "apt"
        || source_l == "dpkg"
        || matches!(
            event_type,
            "software_installed" | "software_upgraded" | "software_removed" | "software_purged"
        )
    {
        return Attribution::resolved(Profile::Core);
    }
    if category == "project"
        || matches!(
            event_type,
            "project_discovered"
                | "project_state_changed"
                | "project_removed"
                | "project_environment_discovered"
                | "project_environment_changed"
                | "project_environment_removed"
                | "runtime_discovered"
                | "runtime_state_changed"
                | "runtime_removed"
                | "project_commit"
        )
    {
        return Attribution::resolved(Profile::Developer);
    }
    if category == "os"
        || event_type == "os_snapshot"
        || category.starts_with("core-")
        || category.starts_with("core_")
    {
        return Attribution::resolved(Profile::Core);
    }
    Attribution::unresolved()
}

pub fn classify_v2_state(state_type: &str) -> Attribution {
    let st = state_type.to_ascii_lowercase();
    if st == "core"
        || st.starts_with("core-")
        || st.starts_with("core_")
        || matches!(
            st.as_str(),
            "system_hardware"
                | "display_device"
                | "storage_device"
                | "graphics_device"
                | "operating_system"
        )
    {
        return Attribution::resolved(Profile::Core);
    }
    if st.starts_with("developer-")
        || st.starts_with("developer_")
        || st.starts_with("toolchain-")
        || matches!(
            st.as_str(),
            "git_repository"
                | "developer_runtime"
                | "toolchain_installation"
                | "project_metadata"
                | "project_descriptors"
        )
    {
        return Attribution::resolved(Profile::Developer);
    }
    if st.starts_with("gaming-")
        || st.starts_with("gaming_")
        || matches!(st.as_str(), "steam_library" | "proton_prefix")
    {
        return Attribution::resolved(Profile::Gaming);
    }
    if st.starts_with("ai-")
        || st.starts_with("ai_")
        || st.starts_with("local_ai_")
        || st.starts_with("local-ai-")
    {
        return Attribution::resolved(Profile::Ai);
    }
    if st.starts_with("context-")
        || st.starts_with("desktop-")
        || st.starts_with("personal-desktop-")
        || matches!(st.as_str(), "desktop_activity" | "window_context")
    {
        return Attribution::resolved(Profile::PersonalDesktop);
    }
    if st.starts_with("work-")
        || st.starts_with("work_")
        || matches!(st.as_str(), "work_workspace" | "incident")
    {
        return Attribution::resolved(Profile::Work);
    }
    Attribution::unresolved()
}

pub fn classify_v2_coverage(collector_id: &str) -> Attribution {
    let id = collector_id.to_ascii_lowercase();
    if id == "core" || id.starts_with("core-") || id.starts_with("core_") {
        return Attribution::resolved(Profile::Core);
    }
    if id.starts_with("developer-")
        || id.starts_with("developer_")
        || id.starts_with("toolchain-")
        || id.starts_with("toolchain_")
    {
        return Attribution::resolved(Profile::Developer);
    }
    if id.starts_with("gaming-") || id.starts_with("gaming_") {
        return Attribution::resolved(Profile::Gaming);
    }
    if id.starts_with("ai-")
        || id.starts_with("ai_")
        || id.starts_with("local_ai_")
        || id.starts_with("local-ai-")
    {
        return Attribution::resolved(Profile::Ai);
    }
    if id.starts_with("context-")
        || id.starts_with("desktop-")
        || id.starts_with("personal-desktop-")
    {
        return Attribution::resolved(Profile::PersonalDesktop);
    }
    if id.starts_with("work-") || id.starts_with("work_") {
        return Attribution::resolved(Profile::Work);
    }
    Attribution::unresolved()
}

pub fn classify_v2_event(event_type: &str, category: &str, source: &str) -> Attribution {
    // The actual outcome writer uses this exact event/source/category tuple.
    if event_type == "project_outcome_observed"
        && category == "project"
        && source == "statememory-v2-project-outcome"
    {
        return Attribution::resolved(Profile::Developer);
    }
    match source {
        "statememory-v2-core" => return Attribution::resolved(Profile::Core),
        "statememory-v2-developer"
        | "statememory-v2-toolchain"
        | "statememory-v2-checkpoint"
        | "statememory-v2-outcome" => return Attribution::resolved(Profile::Developer),
        "statememory-v2-gaming" => return Attribution::resolved(Profile::Gaming),
        "statememory-v2-local-ai" | "statememory-v2-ai" => {
            return Attribution::resolved(Profile::Ai);
        }
        "statememory-v2-context" => return Attribution::resolved(Profile::PersonalDesktop),
        "statememory-v2-work" => return Attribution::resolved(Profile::Work),
        _ => {}
    }

    let by_cat = classify_v2_state(category);
    if by_cat.status == AttributionStatus::Resolved {
        return by_cat;
    }
    let by_type = classify_v2_state(event_type);
    if by_type.status == AttributionStatus::Resolved {
        return by_type;
    }
    if category == "system" {
        return Attribution::resolved(Profile::Core);
    }
    if matches!(
        event_type,
        "project_checkpoint_recorded"
            | "project_outcome_recorded"
            | "project_checkpoint"
            | "project_outcome"
    ) || matches!(category, "project_checkpoint" | "project_outcome")
    {
        return Attribution::resolved(Profile::Developer);
    }
    Attribution::unresolved()
}

pub fn classify_v2_checkpoint(checkpoint_type: &str) -> Attribution {
    match checkpoint_type {
        "project" => Attribution::resolved(Profile::Developer),
        _ => Attribution::unresolved(),
    }
}

/// Classify legacy history before payload decoding and before limited selection.
/// Reuse the canonical attribution rules; malformed structural fields fail closed.
pub(crate) fn register_history_functions(
    connection: &rusqlite::Connection,
) -> rusqlite::Result<()> {
    use rusqlite::{functions::FunctionFlags, types::ValueRef};
    for (name, classify) in [
        (
            "sm_v1_profile",
            classify_v1_event as fn(&str, &str, &str) -> Attribution,
        ),
        (
            "sm_v2_profile",
            classify_v2_event as fn(&str, &str, &str) -> Attribution,
        ),
    ] {
        connection.create_scalar_function(
            name,
            3,
            FunctionFlags::SQLITE_UTF8
                | FunctionFlags::SQLITE_DETERMINISTIC
                | FunctionFlags::SQLITE_INNOCUOUS,
            move |context| {
                let text = |index| match context.get_raw(index) {
                    ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok(),
                    _ => None,
                };
                Ok(match (text(0), text(1), text(2)) {
                    (Some(event), Some(category), Some(source)) => {
                        classify(event, category, source)
                            .profile
                            .map(|p| p.as_str().to_owned())
                    }
                    _ => None,
                })
            },
        )?;
    }
    Ok(())
}
