use crate::bear_views::build_bear_presentation;
use crate::collectors::context::{CONTEXT_COLLECTOR_ID, CONTEXT_STATE_SUBJECT, CONTEXT_STATE_TYPE};
use crate::collectors::toolchain::{TOOLCHAIN_COLLECTOR_ID, TOOLCHAIN_STATE_TYPES};
use crate::generated_manifest::{GeneratedSession, WriteOutcome};
use crate::profile::{Profile, ALL_PROFILES};
use crate::project_metadata::{metadata_for_project, ProjectMetadata};
use crate::runtime_identity::runtime_detail_filename;
use crate::storage::StorageError;
use crate::v2_storage::{get_v2_state, list_ordinary_v2_coverage, list_v2_states};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};

const OBSIDIAN_SCHEMA: &str = "statememory.obsidian.v1";
const SCHEMA_MARKER: &str = "sm_schema: \"statememory.obsidian.v1\"";
const GENERATED_MARKER: &str = "sm_generated: true";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SemanticType {
    Project,
    ProjectDashboard,
    ProjectCategory,
    Runtime,
    Workstation,
    Provenance,
    SetupHistory,
    Daily,
    AiOsEvidence,
    GamingContext,
    BearDashboard,
    BearRuntime,
    BearAuthority,
    BearPerformance,
    BearProvenance,
    BearConfiguration,
}

impl SemanticType {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::ProjectDashboard => "project-dashboard",
            Self::ProjectCategory => "project-category",
            Self::Runtime => "runtime",
            Self::Workstation => "workstation",
            Self::Provenance => "provenance",
            Self::SetupHistory => "setup-history",
            Self::Daily => "daily",
            Self::AiOsEvidence => "ai-os-evidence",
            Self::GamingContext => "gaming-context",
            Self::BearDashboard => "bear-dashboard",
            Self::BearRuntime => "bear-runtime",
            Self::BearAuthority => "bear-authority",
            Self::BearPerformance => "bear-performance",
            Self::BearProvenance => "bear-provenance",
            Self::BearConfiguration => "bear-configuration",
        }
    }
}

#[derive(Debug, Default)]
struct Frontmatter<'a> {
    semantic_type: Option<SemanticType>,
    observed_at: &'a str,
    id: Option<&'a str>,
    version: Option<&'a str>,
    last_verified: Option<&'a str>,
    date: Option<&'a str>,
    project: Option<&'a str>,
    category: Option<&'a str>,
    status: Option<&'a str>,
    project_types: Option<Vec<&'a str>>,
    runtime: Option<&'a str>,
    runtime_kind: Option<&'a str>,
    manager: Option<&'a str>,
    scope: Option<&'a str>,
    active_on_path: Option<bool>,
    domain: Option<&'a str>,
    context_coverage: Option<&'a str>,
    toolchain_coverage: Option<&'a str>,
}

pub fn render_obsidian_semantic_views(
    generated_root: &Path,
    observed_at: &str,
    projects: &[Value],
    runtimes: &[Value],
    project_metadata: Option<&BTreeMap<String, ProjectMetadata>>,
) -> std::io::Result<Vec<PathBuf>> {
    render_obsidian_semantic_views_with_profiles(
        generated_root,
        observed_at,
        projects,
        runtimes,
        project_metadata,
        ALL_PROFILES,
    )
}

pub fn render_obsidian_semantic_views_with_profiles(
    generated_root: &Path,
    observed_at: &str,
    projects: &[Value],
    runtimes: &[Value],
    project_metadata: Option<&BTreeMap<String, ProjectMetadata>>,
    profiles: &[Profile],
) -> std::io::Result<Vec<PathBuf>> {
    let empty_metadata = BTreeMap::new();
    let metadata = project_metadata.unwrap_or(&empty_metadata);
    let mut generated = Vec::new();
    let mut session = GeneratedSession::open(generated_root).map_err(std::io::Error::from)?;

    annotate(
        &mut session,
        generated_root,
        &generated_root.join("Projects").join("Dashboard.md"),
        Frontmatter {
            semantic_type: Some(SemanticType::ProjectDashboard),
            observed_at,
            id: Some("project-dashboard"),
            version: Some("2.0.0-preview"),
            last_verified: Some(observed_at),
            status: Some("healthy"),
            ..Frontmatter::default()
        },
        &mut generated,
    )?;

    for project in projects {
        let Some(name) = project.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let display = metadata_for_project(name, metadata);
        let project_types = project
            .get("types")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(Value::as_str).collect::<Vec<_>>());

        annotate(
            &mut session,
            generated_root,
            &generated_root
                .join("Projects")
                .join("Details")
                .join(format!("{name}.md")),
            Frontmatter {
                semantic_type: Some(SemanticType::Project),
                observed_at,
                id: Some(name),
                version: Some("2.0.0-preview"),
                last_verified: Some(observed_at),
                project: Some(name),
                category: Some(&display.category),
                status: Some(&display.status),
                project_types,
                domain: Some("developer"),
                ..Frontmatter::default()
            },
            &mut generated,
        )?;
    }

    let mut categories = BTreeMap::<String, String>::new();
    for project in projects {
        let Some(name) = project.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let display = metadata_for_project(name, metadata);
        categories
            .entry(category_filename(&display.category))
            .or_insert(display.category);
    }
    for (filename, category) in &categories {
        annotate(
            &mut session,
            generated_root,
            &generated_root
                .join("Projects")
                .join("Categories")
                .join(format!("{filename}.md")),
            Frontmatter {
                semantic_type: Some(SemanticType::ProjectCategory),
                observed_at,
                id: Some(category.as_str()),
                version: Some("2.0.0-preview"),
                last_verified: Some(observed_at),
                category: Some(category.as_str()),
                status: Some("healthy"),
                domain: Some("developer"),
                ..Frontmatter::default()
            },
            &mut generated,
        )?;
    }

    annotate(
        &mut session,
        generated_root,
        &generated_root
            .join("Systems")
            .join("Kubuntu Workstation.md"),
        Frontmatter {
            semantic_type: Some(SemanticType::Workstation),
            observed_at,
            id: Some("workstation"),
            version: Some("2.0.0-preview"),
            last_verified: Some(observed_at),
            status: Some("healthy"),
            ..Frontmatter::default()
        },
        &mut generated,
    )?;
    annotate(
        &mut session,
        generated_root,
        &generated_root.join("Systems").join("System Provenance.md"),
        Frontmatter {
            semantic_type: Some(SemanticType::Provenance),
            observed_at,
            id: Some("provenance"),
            version: Some("2.0.0-preview"),
            last_verified: Some(observed_at),
            status: Some("healthy"),
            ..Frontmatter::default()
        },
        &mut generated,
    )?;
    annotate(
        &mut session,
        generated_root,
        &generated_root.join("Systems").join("Setup History.md"),
        Frontmatter {
            semantic_type: Some(SemanticType::SetupHistory),
            observed_at,
            id: Some("setup-history"),
            version: Some("2.0.0-preview"),
            last_verified: Some(observed_at),
            status: Some("healthy"),
            ..Frontmatter::default()
        },
        &mut generated,
    )?;

    let mut duplicate_names = HashMap::<String, usize>::new();
    for runtime in runtimes {
        *duplicate_names.entry(runtime_name(runtime)).or_default() += 1;
    }
    for runtime in runtimes {
        let name = runtime_name(runtime);
        let filename =
            runtime_detail_filename(runtime, duplicate_names.get(&name).copied().unwrap_or(1));
        annotate(
            &mut session,
            generated_root,
            &generated_root
                .join("Systems")
                .join("Runtimes")
                .join(format!("{filename}.md")),
            Frontmatter {
                semantic_type: Some(SemanticType::Runtime),
                observed_at,
                id: Some(name.as_str()),
                version: Some("2.0.0-preview"),
                last_verified: Some(observed_at),
                status: Some("healthy"),
                project: string_field(runtime, "project"),
                runtime: Some(name.as_str()),
                runtime_kind: string_field(runtime, "kind"),
                manager: string_field(runtime, "manager"),
                scope: string_field(runtime, "scope"),
                active_on_path: runtime.get("active_on_path").and_then(Value::as_bool),
                domain: Some("developer"),
                ..Frontmatter::default()
            },
            &mut generated,
        )?;
    }

    let day_key = observed_at.get(..10).unwrap_or(observed_at);
    for path in [
        generated_root.join("Daily").join("Today.md"),
        generated_root.join("Daily").join(format!("{day_key}.md")),
    ] {
        annotate(
            &mut session,
            generated_root,
            &path,
            Frontmatter {
                semantic_type: Some(SemanticType::Daily),
                observed_at,
                id: Some(day_key),
                version: Some("2.0.0-preview"),
                last_verified: Some(observed_at),
                status: Some("healthy"),
                date: Some(day_key),
                ..Frontmatter::default()
            },
            &mut generated,
        )?;
    }

    let base_path = generated_root.join("Views").join("StateMemory.base");
    let base_content =
        crate::vault_provision::statememory_base_content_with_profiles(Some(profiles));
    let base_outcome = session
        .stage_file(
            Path::new("Views/StateMemory.base"),
            base_content.as_bytes(),
            "views:statememory-base",
            "core",
            observed_at,
            false,
        )
        .map_err(std::io::Error::from)?;
    if base_outcome.is_managed() {
        generated.push(base_path);
    }

    let conflicts = session.commit().map_err(std::io::Error::from)?;
    crate::generated_manifest::exclude_conflicted_paths(generated_root, &mut generated, &conflicts);

    generated.extend(render_navigation_views(
        generated_root,
        observed_at,
        profiles,
    )?);

    Ok(generated)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconciliationSemanticResult {
    pub status: &'static str,
    pub generated_files: usize,
    pub touched_files: usize,
}

impl ReconciliationSemanticResult {
    fn failed() -> Self {
        Self {
            status: "failed",
            generated_files: 0,
            touched_files: 0,
        }
    }
}

#[derive(Debug)]
enum SemanticViewError {
    Storage(StorageError),
    Io(std::io::Error),
}

impl From<StorageError> for SemanticViewError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<std::io::Error> for SemanticViewError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl std::fmt::Display for SemanticViewError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for SemanticViewError {}

pub fn render_reconciliation_semantic_views_safely(
    generated_root: &Path,
    database_path: &Path,
    observed_at: &str,
) -> ReconciliationSemanticResult {
    render_reconciliation_semantic_views_safely_with_profiles(
        generated_root,
        database_path,
        observed_at,
        None,
    )
}

pub fn render_reconciliation_semantic_views_safely_with_profiles(
    generated_root: &Path,
    database_path: &Path,
    observed_at: &str,
    profiles: Option<&[crate::profile::Profile]>,
) -> ReconciliationSemanticResult {
    render_reconciliation_semantic_views(generated_root, database_path, observed_at, profiles)
        .unwrap_or_else(|_| ReconciliationSemanticResult::failed())
}

fn render_reconciliation_semantic_views(
    generated_root: &Path,
    database_path: &Path,
    observed_at: &str,
    profiles: Option<&[crate::profile::Profile]>,
) -> Result<ReconciliationSemanticResult, SemanticViewError> {
    let ai_enabled = profiles
        .map(|p| p.contains(&crate::profile::Profile::Ai))
        .unwrap_or(true);
    let dev_enabled = profiles
        .map(|p| p.contains(&crate::profile::Profile::Developer))
        .unwrap_or(true);
    let desktop_enabled = profiles
        .map(|p| p.contains(&crate::profile::Profile::PersonalDesktop))
        .unwrap_or(true);
    let gaming_enabled = profiles
        .map(|p| p.contains(&crate::profile::Profile::Gaming))
        .unwrap_or(true);

    let mut session = GeneratedSession::open(generated_root).map_err(std::io::Error::from)?;
    let scoped_v2 = profiles
        .map(|p| crate::v2_storage::scoped_projection_records(database_path, p))
        .transpose()?;
    let coverage: Vec<_> = if let Some(scoped) = scoped_v2.as_ref() {
        scoped.coverage.clone()
    } else {
        list_ordinary_v2_coverage(database_path)?
    };
    let context_coverage = if desktop_enabled {
        coverage_status(&coverage, CONTEXT_COLLECTOR_ID)
    } else {
        "profile_disabled".to_owned()
    };
    let toolchain_coverage = if dev_enabled {
        coverage_status(&coverage, TOOLCHAIN_COLLECTOR_ID)
    } else {
        "profile_disabled".to_owned()
    };
    let context = if desktop_enabled {
        if let Some(scoped) = scoped_v2.as_ref() {
            scoped
                .states
                .iter()
                .find(|r| r.state_type == CONTEXT_STATE_TYPE && r.subject == CONTEXT_STATE_SUBJECT)
                .map(|r| r.state.clone())
        } else {
            get_v2_state(database_path, CONTEXT_STATE_TYPE, CONTEXT_STATE_SUBJECT)?
        }
    } else {
        None
    };

    let mut toolchain_counts = BTreeMap::<String, usize>::new();
    if dev_enabled {
        for state_type in TOOLCHAIN_STATE_TYPES {
            let count = if let Some(scoped) = scoped_v2.as_ref() {
                scoped
                    .states
                    .iter()
                    .filter(|r| r.state_type == *state_type)
                    .count()
            } else {
                list_v2_states(database_path, state_type)?.len()
            };
            toolchain_counts.insert((*state_type).to_owned(), count);
        }
    }

    let mut touched = Vec::<PathBuf>::new();
    let mut generated_files = 0_usize;

    if ai_enabled {
        let bear = build_bear_presentation(database_path, 50)?;
        let evidence_path = generated_root.join("Systems").join("AI OS Evidence.md");
        let evidence_body = ai_os_evidence_markdown(&AiOsEvidenceInput {
            observed_at,
            context_coverage: &context_coverage,
            toolchain_coverage: &toolchain_coverage,
            context: context.as_ref(),
            toolchain_counts: &toolchain_counts,
            bear_profile: bear.active_profile.as_deref(),
            bear_service_health: bear.service_health.len(),
            bear_events: bear.recent_events.len(),
        });
        if write_owned_semantic_page(
            &mut session,
            generated_root,
            &evidence_path,
            Frontmatter {
                semantic_type: Some(SemanticType::AiOsEvidence),
                observed_at,
                domain: Some("ai-os"),
                context_coverage: Some(&context_coverage),
                toolchain_coverage: Some(&toolchain_coverage),
                ..Frontmatter::default()
            },
            &evidence_body,
            &mut touched,
        )? {
            generated_files += 1;
        }
    }

    let gaming_states = if gaming_enabled {
        if let Some(scoped) = scoped_v2.as_ref() {
            scoped
                .states
                .iter()
                .filter(|r| r.state_type == "gaming_platform")
                .cloned()
                .collect()
        } else {
            list_v2_states(database_path, "gaming_platform").unwrap_or_default()
        }
    } else {
        Vec::new()
    };
    let has_gaming = gaming_enabled
        && (!gaming_states.is_empty()
            || if let Some(scoped) = scoped_v2.as_ref() {
                scoped.states.iter().any(|r| {
                    matches!(
                        r.state_type.as_str(),
                        "gaming_compatibility" | "gaming_proton" | "gaming_wine"
                    )
                })
            } else {
                !list_v2_states(database_path, "gaming_compatibility")
                    .unwrap_or_default()
                    .is_empty()
                    || !list_v2_states(database_path, "gaming_proton")
                        .unwrap_or_default()
                        .is_empty()
                    || !list_v2_states(database_path, "gaming_wine")
                        .unwrap_or_default()
                        .is_empty()
            });
    if gaming_enabled && has_gaming {
        let gaming_path = generated_root.join("Systems").join("Gaming Context.md");
        let gaming_body = format!(
            "# 🎮 Gaming Context & Performance Baselines\n\n\
            Observed gaming platforms, compatibility layers, and hardware acceleration on this workstation.\n\n\
            ## Observed Evidence\n\
            - Total observed gaming records: {}\n\
            - Last verified: {}\n\n\
            ## Navigation\n\
            - [[Generated/Computer Map.canvas|Computer Map Canvas]]\n\
            - [[Generated/Systems/Kubuntu Workstation|Kubuntu Workstation]]\n",
            gaming_states.len(),
            observed_at
        );
        if write_owned_semantic_page(
            &mut session,
            generated_root,
            &gaming_path,
            Frontmatter {
                semantic_type: Some(SemanticType::GamingContext),
                observed_at,
                id: Some("systems:gaming-context"),
                version: Some("2.0.0-preview"),
                last_verified: Some(observed_at),
                status: Some("healthy"),
                ..Frontmatter::default()
            },
            &gaming_body,
            &mut touched,
        )? {
            generated_files += 1;
        }
    }

    if ai_enabled {
        for (relative, semantic_type) in [
            ("Dashboard.md", SemanticType::BearDashboard),
            ("Systems/BEAR Runtime.md", SemanticType::BearRuntime),
            ("Systems/Resource Authority.md", SemanticType::BearAuthority),
            (
                "Systems/Performance Baselines.md",
                SemanticType::BearPerformance,
            ),
            ("Provenance/Timeline.md", SemanticType::BearProvenance),
            ("Provenance/Recent Changes.md", SemanticType::BearProvenance),
            ("Provenance/BEAR Events.md", SemanticType::BearProvenance),
            (
                "Provenance/Configuration Changes.md",
                SemanticType::BearConfiguration,
            ),
        ] {
            annotate(
                &mut session,
                generated_root,
                &generated_root.join(relative),
                Frontmatter {
                    semantic_type: Some(semantic_type),
                    observed_at,
                    domain: Some("bear"),
                    ..Frontmatter::default()
                },
                &mut touched,
            )?;
        }
    }

    let base_path = generated_root.join("Views").join("StateMemory.base");
    let base_content = crate::vault_provision::statememory_base_content_with_profiles(profiles);
    let base_existed = session
        .target_exists(Path::new("Views/StateMemory.base"))
        .map_err(std::io::Error::from)?;
    let base_outcome = session
        .stage_file(
            Path::new("Views/StateMemory.base"),
            base_content.as_bytes(),
            "views:statememory-base",
            "core",
            observed_at,
            false,
        )
        .map_err(std::io::Error::from)?;
    let base_created = base_outcome == WriteOutcome::Written && !base_existed;
    if base_outcome.is_managed() {
        touched.push(base_path);
    }

    if dev_enabled {
        render_project_diagnostic_sections(
            &mut session,
            generated_root,
            database_path,
            profiles.unwrap_or(ALL_PROFILES),
            observed_at,
        )?;
    }
    let conflicts = session.commit().map_err(std::io::Error::from)?;
    if base_created
        && !conflicts
            .iter()
            .any(|c| c.relative_path == "Views/StateMemory.base")
    {
        generated_files += 1;
    }
    crate::generated_manifest::exclude_conflicted_paths(generated_root, &mut touched, &conflicts);

    render_navigation_views(
        generated_root,
        observed_at,
        profiles.unwrap_or(ALL_PROFILES),
    )?;

    Ok(ReconciliationSemanticResult {
        status: "healthy",
        generated_files,
        touched_files: touched.len(),
    })
}

pub fn render_hardware_inventory_views_safely_with_profiles(
    generated_root: &Path,
    database_path: &Path,
    observed_at: &str,
    profiles: Option<&[Profile]>,
) -> ReconciliationSemanticResult {
    if profiles.is_some_and(|p| !p.contains(&Profile::Core)) {
        return ReconciliationSemanticResult {
            status: "disabled",
            generated_files: 0,
            touched_files: 0,
        };
    }
    let result = (|| -> Result<ReconciliationSemanticResult, SemanticViewError> {
        let mut session = GeneratedSession::open(generated_root).map_err(std::io::Error::from)?;
        let mut touched = Vec::new();
        let mut generated_files = 0;
        if profiles.map(|p| p.contains(&Profile::Core)).unwrap_or(true) {
            let records = crate::v2_storage::scoped_projection_records_filtered(
                database_path,
                &[Profile::Core],
                Some(&crate::hardware_observation::is_hardware),
            )?;
            let hardware:Vec<_>=records.states.into_iter().filter(|r|crate::hardware_observation::is_hardware(&r.state_type)).map(|r|serde_json::json!({"state_type":r.state_type,"subject":r.subject,"observed_at":r.observed_at,"first_observed_at":r.first_observed_at,"last_changed_at":r.last_changed_at,"last_verified_at":r.last_verified_at,"state":r.state})).collect();
            let hardware_coverage:Vec<_>=records.coverage.into_iter().filter(|r|crate::hardware_observation::is_hardware(&r.collector_id)).map(|r|serde_json::json!({"collector_id":r.collector_id,"status":r.coverage_status,"last_success_at":r.last_success_at,"last_attempt_at":r.last_attempt_at,"reason_code":r.reason_code})).collect();
            {
                let payload = serde_json::json!({"generated_at":observed_at,"states":hardware,"coverage":hardware_coverage});
                let serialized = serde_json::to_string_pretty(&payload)
                    .map_err(|_| std::io::Error::other("hardware-view-serialization"))?;
                let body = inventory_markdown("Hardware inventory", &payload);
                if write_owned_semantic_page(
                    &mut session,
                    generated_root,
                    &generated_root.join("Systems/Hardware.md"),
                    Frontmatter {
                        semantic_type: Some(SemanticType::Workstation),
                        observed_at,
                        id: Some("core-hardware-inventory"),
                        version: Some("2.0.0-preview"),
                        last_verified: None,
                        status: Some("incomplete"),
                        domain: Some("core"),
                        ..Frontmatter::default()
                    },
                    &body,
                    &mut touched,
                )? {
                    generated_files += 1;
                }
                let path = Path::new("Systems/hardware.json");
                let outcome = session
                    .stage_file(
                        path,
                        serialized.as_bytes(),
                        "core-hardware-inventory",
                        "core",
                        observed_at,
                        false,
                    )
                    .map_err(std::io::Error::from)?;
                if outcome.is_managed() {
                    touched.push(generated_root.join(path));
                    if outcome == WriteOutcome::Written {
                        generated_files += 1;
                    }
                }
            }
        }

        let conflicts = session.commit().map_err(std::io::Error::from)?;
        if !conflicts.is_empty() {
            return Ok(ReconciliationSemanticResult::failed());
        }
        Ok(ReconciliationSemanticResult {
            status: "healthy",
            generated_files,
            touched_files: touched.len(),
        })
    })();
    result.unwrap_or_else(|_| ReconciliationSemanticResult::failed())
}

pub fn render_runtime_relationship_views_safely_with_profiles(
    generated_root: &Path,
    database_path: &Path,
    observed_at: &str,
    profiles: Option<&[Profile]>,
) -> ReconciliationSemanticResult {
    if profiles.is_some_and(|p| !p.contains(&Profile::Developer)) {
        return ReconciliationSemanticResult {
            status: "disabled",
            generated_files: 0,
            touched_files: 0,
        };
    }
    let result = (|| -> Result<ReconciliationSemanticResult, SemanticViewError> {
        let mut session = GeneratedSession::open(generated_root).map_err(std::io::Error::from)?;
        let mut touched = Vec::new();
        let mut generated_files = 0;
        if profiles
            .map(|p| p.contains(&Profile::Developer))
            .unwrap_or(true)
        {
            let records = crate::v2_storage::scoped_projection_records_filtered(
                database_path,
                &[Profile::Developer],
                Some(&|k| k.starts_with("developer-toolchain-")),
            )?;
            let hardware:Vec<_>=records.states.into_iter().filter(|r|r.state_type.starts_with("developer-toolchain-")).map(|r|serde_json::json!({"state_type":r.state_type,"subject":r.subject,"observed_at":r.observed_at,"first_observed_at":r.first_observed_at,"last_changed_at":r.last_changed_at,"last_verified_at":r.last_verified_at,"state":r.state})).collect();
            let hardware_coverage:Vec<_>=records.coverage.into_iter().filter(|r|r.collector_id==TOOLCHAIN_COLLECTOR_ID).map(|r|serde_json::json!({"collector_id":r.collector_id,"status":r.coverage_status,"last_success_at":r.last_success_at,"last_attempt_at":r.last_attempt_at,"reason_code":r.reason_code})).collect();
            {
                let payload = serde_json::json!({"generated_at":observed_at,"states":hardware,"coverage":hardware_coverage});
                let serialized = serde_json::to_string_pretty(&payload)
                    .map_err(|_| std::io::Error::other("hardware-view-serialization"))?;
                let body = inventory_markdown("Runtime and environment relationships", &payload);
                if write_owned_semantic_page(
                    &mut session,
                    generated_root,
                    &generated_root.join("Systems/Runtime Relationships.md"),
                    Frontmatter {
                        semantic_type: Some(SemanticType::Workstation),
                        observed_at,
                        id: Some("developer-runtime-relationships"),
                        version: Some("2.0.0-preview"),
                        last_verified: None,
                        status: Some("incomplete"),
                        domain: Some("developer"),
                        ..Frontmatter::default()
                    },
                    &body,
                    &mut touched,
                )? {
                    generated_files += 1;
                }
                let path = Path::new("Systems/runtime-relationships.json");
                let outcome = session
                    .stage_file(
                        path,
                        serialized.as_bytes(),
                        "developer-runtime-relationships",
                        "developer",
                        observed_at,
                        false,
                    )
                    .map_err(std::io::Error::from)?;
                if outcome.is_managed() {
                    touched.push(generated_root.join(path));
                    if outcome == WriteOutcome::Written {
                        generated_files += 1;
                    }
                }
            }
        }

        let conflicts = session.commit().map_err(std::io::Error::from)?;
        if !conflicts.is_empty() {
            return Ok(ReconciliationSemanticResult::failed());
        }
        Ok(ReconciliationSemanticResult {
            status: "healthy",
            generated_files,
            touched_files: touched.len(),
        })
    })();
    result.unwrap_or_else(|_| ReconciliationSemanticResult::failed())
}

fn write_owned_semantic_page(
    session: &mut GeneratedSession,
    generated_root: &Path,
    path: &Path,
    frontmatter: Frontmatter<'_>,
    body: &str,
    touched: &mut Vec<PathBuf>,
) -> std::io::Result<bool> {
    let rel = path.strip_prefix(generated_root).unwrap_or(path);
    let existed = session.target_exists(rel).map_err(std::io::Error::from)?;
    let rendered = render_frontmatter(&frontmatter) + body;
    let identity = frontmatter.id.map(ToOwned::to_owned).unwrap_or_else(|| {
        frontmatter
            .semantic_type
            .map(|t| t.as_str().to_string())
            .unwrap_or_else(|| "unknown".to_string())
    });
    let profile = frontmatter.domain.unwrap_or("core");

    let outcome = session
        .stage_file(
            rel,
            rendered.as_bytes(),
            &identity,
            profile,
            frontmatter.observed_at,
            false,
        )
        .map_err(std::io::Error::from)?;

    if outcome.is_managed() {
        touched.push(path.to_path_buf());
        Ok(!existed || outcome == WriteOutcome::Written)
    } else {
        Ok(false)
    }
}

fn coverage_status(coverage: &[crate::v2_storage::V2CoverageRecord], collector_id: &str) -> String {
    coverage
        .iter()
        .find(|record| record.collector_id == collector_id)
        .map(|record| record.coverage_status.clone())
        .unwrap_or_else(|| "not-recorded".to_owned())
}

struct AiOsEvidenceInput<'a> {
    observed_at: &'a str,
    context_coverage: &'a str,
    toolchain_coverage: &'a str,
    context: Option<&'a Value>,
    toolchain_counts: &'a BTreeMap<String, usize>,
    bear_profile: Option<&'a str>,
    bear_service_health: usize,
    bear_events: usize,
}

fn ai_os_evidence_markdown(input: &AiOsEvidenceInput<'_>) -> String {
    let profile = nested_string(input.context, &["profile", "profile_id"]).unwrap_or("—");
    let active_project =
        nested_string(input.context, &["active_project", "project_id"]).unwrap_or("—");
    let detected_project =
        nested_string(input.context, &["detected_project", "project_id"]).unwrap_or("—");
    let detected_confidence =
        nested_string(input.context, &["detected_project", "confidence"]).unwrap_or("unknown");
    let context_health = nested_string(input.context, &["health", "status"]).unwrap_or("unknown");

    let mut lines = vec![
        "# 🧭 AI OS Evidence".to_owned(),
        String::new(),
        "[[Generated/Dashboard|System Dashboard]] · [[Generated/Systems/System Provenance|System Provenance]] · [[Generated/Systems/Kubuntu Workstation|Workstation]]".to_owned(),
        String::new(),
        "> Generated by LogicLab StateMemory from durable, bounded evidence. Presentation only; this page is not execution authority.".to_owned(),
        String::new(),
        "## Current Context evidence".to_owned(),
        String::new(),
        format!(
            "- Coverage: **{}**",
            markdown_text(input.context_coverage)
        ),
        format!("- Retained profile evidence: {}", markdown_text(profile)),
        format!(
            "- Retained active-project evidence: {}",
            markdown_text(active_project)
        ),
        format!(
            "- Retained detected-project evidence: {} ({})",
            markdown_text(detected_project),
            markdown_text(detected_confidence)
        ),
        format!("- Context health: {}", markdown_text(context_health)),
        String::new(),
        "## Developer toolchain evidence".to_owned(),
        String::new(),
        format!(
            "- Coverage: **{}**",
            markdown_text(input.toolchain_coverage)
        ),
        String::new(),
        "| Durable evidence type | Current records |".to_owned(),
        "|---|---:|".to_owned(),
    ];

    for (state_type, count) in input.toolchain_counts {
        lines.push(format!("| {} | {} |", markdown_text(state_type), count));
    }

    lines.extend([
        String::new(),
        "## BEAR provenance".to_owned(),
        String::new(),
        format!(
            "- Latest curated operating profile: **{}**",
            markdown_text(input.bear_profile.unwrap_or("unknown"))
        ),
        format!(
            "- Tracked service-health states: **{}**",
            input.bear_service_health
        ),
        format!(
            "- Recent curated provenance events: **{}**",
            input.bear_events
        ),
        "- [[Generated/Systems/BEAR Runtime|BEAR Runtime]]".to_owned(),
        "- [[Generated/Systems/Resource Authority|Resource Authority]]".to_owned(),
        "- [[Generated/Provenance/BEAR Events|BEAR Events]]".to_owned(),
        String::new(),
        format!("Generated: {}", markdown_text(input.observed_at)),
        String::new(),
    ]);

    lines.join("\n")
}

fn nested_string<'a>(value: Option<&'a Value>, path: &[&str]) -> Option<&'a str> {
    let mut current = value?;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_str().filter(|value| !value.is_empty())
}

pub(crate) fn markdown_text(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars().take(256) {
        let n = c as u32;
        if c.is_control()
            || matches!(n,0x061c|0x200b..=0x200f|0x2028..=0x202e|0x2060..=0x206f|0xfeff)
        {
            out.push_str(&format!("\\u{{{n:04x}}}"));
        } else if matches!(
            c,
            '&' | '<' | '[' | ']' | '|' | '`' | '*' | '_' | '#' | '!' | '\\'
        ) {
            out.push_str(&format!("&#{n};"));
        } else {
            out.push(c);
        }
    }
    out
}

fn annotate(
    session: &mut GeneratedSession,
    generated_root: &Path,
    path: &Path,
    frontmatter: Frontmatter<'_>,
    generated: &mut Vec<PathBuf>,
) -> std::io::Result<()> {
    let rel = path.strip_prefix(generated_root).unwrap_or(path);
    let Some((full_path, _key, entry)) = session
        .check_owned_and_unmodified(rel)
        .map_err(std::io::Error::from)?
    else {
        return Ok(());
    };

    let content = session
        .read_owned_file_string(&full_path)
        .map_err(std::io::Error::from)?;
    let Some(body) = without_owned_frontmatter(&content) else {
        return Ok(());
    };
    let rendered = render_frontmatter(&frontmatter);
    let full = rendered + body;

    let identity = if entry.resource_identity.is_empty() {
        frontmatter
            .semantic_type
            .map(|t| t.as_str().to_owned())
            .unwrap_or_else(|| "annotated-view".to_owned())
    } else {
        entry.resource_identity
    };
    let profile = if entry.profile.is_empty() {
        frontmatter.domain.unwrap_or("core").to_owned()
    } else {
        entry.profile
    };

    let outcome = session
        .stage_file(
            rel,
            full.as_bytes(),
            &identity,
            &profile,
            frontmatter.observed_at,
            false,
        )
        .map_err(std::io::Error::from)?;

    if outcome.is_managed() {
        generated.push(path.to_path_buf());
    }
    Ok(())
}

fn render_frontmatter(input: &Frontmatter<'_>) -> String {
    let semantic_type = input
        .semantic_type
        .expect("semantic type is required for StateMemory frontmatter");

    let mut lines = vec![
        "---".to_owned(),
        format!("sm_schema: {}", yaml_string(OBSIDIAN_SCHEMA)),
        "sm_source: \"statememory\"".to_owned(),
        "sm_generated: true".to_owned(),
        format!("sm_type: {}", yaml_string(semantic_type.as_str())),
        format!("sm_observed_at: {}", yaml_string(input.observed_at)),
    ];

    push_optional(&mut lines, "sm_id", input.id);
    push_optional(&mut lines, "sm_version", input.version);
    push_optional(&mut lines, "sm_last_verified", input.last_verified);
    if input.id.is_some() && input.last_verified.is_none() {
        lines.push("sm_last_verified: null".into());
    }
    push_optional(&mut lines, "sm_date", input.date);
    push_optional(&mut lines, "sm_project", input.project);
    push_optional(&mut lines, "sm_category", input.category);
    push_optional(&mut lines, "sm_status", input.status);

    if let Some(project_types) = &input.project_types {
        lines.push(format!(
            "sm_project_types: {}",
            serde_json::to_string(
                &project_types
                    .iter()
                    .map(|s| markdown_text(s))
                    .collect::<Vec<_>>()
            )
            .expect("serializing string project types cannot fail")
        ));
    }

    push_optional(&mut lines, "sm_runtime", input.runtime);
    push_optional(&mut lines, "sm_runtime_kind", input.runtime_kind);
    push_optional(&mut lines, "sm_manager", input.manager);
    push_optional(&mut lines, "sm_scope", input.scope);
    if let Some(active_on_path) = input.active_on_path {
        lines.push(format!(
            "sm_active_on_path: {}",
            if active_on_path { "true" } else { "false" }
        ));
    }
    push_optional(&mut lines, "sm_domain", input.domain);
    push_optional(&mut lines, "sm_context_coverage", input.context_coverage);
    push_optional(
        &mut lines,
        "sm_toolchain_coverage",
        input.toolchain_coverage,
    );

    lines.push("---".to_owned());
    lines.join("\n") + "\n"
}

fn push_optional(lines: &mut Vec<String>, key: &str, value: Option<&str>) {
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        lines.push(format!("{key}: {}", yaml_string(value)));
    }
}

fn yaml_string(value: &str) -> String {
    let mut safe = String::new();
    for c in value.chars() {
        let n = c as u32;
        if c == '[' || c == ']' {
            safe.push_str(&format!("&#{n};"));
        } else if c.is_control()
            || matches!(n,0x061c|0x200b..=0x200f|0x2028..=0x202e|0x2060..=0x206f|0xfeff)
        {
            safe.push_str(&format!("\\u{{{n:04x}}}"));
        } else {
            safe.push(c);
        }
    }
    serde_json::to_string(&safe).expect("serializing a string cannot fail")
}

pub fn without_owned_frontmatter(content: &str) -> Option<&str> {
    if !content.starts_with("---\n") {
        return Some(content);
    }

    let closing = content[4..].find("\n---\n").map(|offset| offset + 4)?;
    let header = &content[4..closing];
    if !header.lines().any(|line| line == SCHEMA_MARKER)
        || !header.lines().any(|line| line == GENERATED_MARKER)
    {
        return None;
    }
    Some(&content[closing + 5..])
}

fn runtime_name(runtime: &Value) -> String {
    runtime
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| runtime.get("kind").and_then(Value::as_str))
        .unwrap_or("runtime")
        .to_owned()
}

fn string_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

fn category_filename(category: &str) -> String {
    let replaced = category.replace(['/', '\\'], " - ");
    let sanitized = replaced
        .chars()
        .map(|character| {
            if matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '-'
            } else {
                character
            }
        })
        .collect::<String>();
    let collapsed = sanitized.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim().trim_matches('.');
    if trimmed.is_empty() {
        "Uncategorized".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Rebuild shared navigation from known confined destinations after evidence pages publish.
pub fn render_navigation_views(
    root: &Path,
    stamp: &str,
    profiles: &[Profile],
) -> std::io::Result<Vec<PathBuf>> {
    let mut session = GeneratedSession::open(root).map_err(std::io::Error::from)?;
    let mut available = std::collections::BTreeSet::from([
        "Start Here.md".to_owned(),
        "Computer Map.canvas".to_owned(),
        "Views/StateMemory.base".to_owned(),
    ]);
    for (path, _, profile) in crate::vault_provision::NAVIGATION_DESTINATIONS {
        if !profile.is_some_and(|p| !profiles.contains(&p))
            && session
                .target_exists(Path::new(path))
                .map_err(std::io::Error::from)?
        {
            available.insert((*path).to_owned());
        }
    }
    let mut staged = Vec::new();
    let base = crate::vault_provision::statememory_base_content_with_profiles(Some(profiles));
    staged.push((
        "Views/StateMemory.base",
        base,
        "views:statememory-base",
        "core",
    ));
    if profiles.contains(&Profile::Developer) {
        staged.push((
            "Views/Projects.base",
            crate::vault_provision::projects_base_content().to_owned(),
            "base:projects",
            "developer",
        ));
        staged.push((
            "Views/Runtimes.base",
            crate::vault_provision::runtimes_base_content().to_owned(),
            "base:runtimes",
            "developer",
        ));
        available.insert("Views/Projects.base".into());
        available.insert("Views/Runtimes.base".into());
    }
    // Repair only fixed cross-view navigation in eligible managed Markdown. Never adopt
    // human/unmanifested files, infer observations, or traverse the filesystem.
    let owned: Vec<_> = session
        .manifest()
        .files
        .keys()
        .filter(|p| p.ends_with(".md"))
        .cloned()
        .collect();
    for rel in owned {
        let Some((path, _, entry)) = session
            .check_owned_and_unmodified(Path::new(&rel))
            .map_err(std::io::Error::from)?
        else {
            continue;
        };
        let original = session
            .read_owned_file_string(&path)
            .map_err(std::io::Error::from)?;
        let mut text = original.clone();
        if !text.starts_with("---\n") {
            let kind = if rel.starts_with("Daily/") {
                Some(SemanticType::Daily)
            } else if rel == "Systems/System Provenance.md" {
                Some(SemanticType::Provenance)
            } else if rel == "Systems/Setup History.md" {
                Some(SemanticType::SetupHistory)
            } else {
                None
            };
            if let Some(kind) = kind {
                text = render_frontmatter(&Frontmatter {
                    semantic_type: Some(kind),
                    observed_at: stamp,
                    ..Frontmatter::default()
                }) + &text;
            }
        }
        for (target, _, profile) in crate::vault_provision::NAVIGATION_DESTINATIONS {
            let usable =
                available.contains(*target) && !profile.is_some_and(|p| !profiles.contains(&p));
            let target = target.strip_suffix(".md").unwrap_or(target);
            if usable {
                let prefix = format!("<!-- sm-nav:{target}:");
                // Only restore our reversible marker in eligible unchanged managed files.
                while let Some(start) = text.find(&prefix) {
                    let Some(end) = text[start..].find(" -->") else {
                        break;
                    };
                    let end = start + end + 4;
                    let marker = &text[start..end];
                    let hex = &marker[prefix.len()..marker.len() - 4];
                    if hex.len() > 4096
                        || hex.len() % 2 != 0
                        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        break;
                    }
                    let bytes = (0..hex.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
                        .collect::<Result<Vec<_>, _>>();
                    let Ok(bytes) = bytes else {
                        break;
                    };
                    let Ok(raw) = String::from_utf8(bytes) else {
                        break;
                    };
                    if !raw.starts_with(&format!("[[Generated/{target}|"))
                        && raw != format!("[[Generated/{target}]]")
                    {
                        break;
                    }
                    if !raw.ends_with("]]") || raw.chars().any(char::is_control) {
                        break;
                    }
                    let label = raw[2..raw.len() - 2]
                        .split_once('|')
                        .map(|(_, l)| l)
                        .unwrap_or("View");
                    let unavailable =
                        format!("{} (view unavailable){marker}", markdown_text(label));
                    if !text.contains(&unavailable) {
                        break;
                    }
                    text = text.replacen(&unavailable, &raw, 1);
                }
                continue;
            }
            let prefix = format!("[[Generated/{target}");
            while let Some(start) = text.find(&prefix) {
                let Some(end) = text[start..].find("]]") else {
                    break;
                };
                let end = start + end + 2;
                let raw = &text[start + 2..end - 2];
                if !raw.starts_with(&format!("Generated/{target}|"))
                    && raw != format!("Generated/{target}")
                {
                    break;
                }
                let label = raw.split_once('|').map(|(_, l)| l).unwrap_or("View");
                let encoded = text.as_bytes()[start..end]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>();
                let replacement = format!(
                    "{} (view unavailable)<!-- sm-nav:{target}:{encoded} -->",
                    markdown_text(label)
                );
                text.replace_range(start..end, &replacement);
            }
        }
        if text != original {
            session
                .stage_file(
                    Path::new(&rel),
                    text.as_bytes(),
                    &entry.resource_identity,
                    &entry.profile,
                    &entry.generated_at,
                    false,
                )
                .map_err(std::io::Error::from)?;
        }
    }
    let orientation = crate::vault_provision::orientation_content(stamp, profiles, &available);
    let canvas = crate::computer_map::available_canvas_content(profiles, &available);
    staged.push((
        "Start Here.md",
        orientation,
        "orientation:start-here",
        "core",
    ));
    staged.push(("Computer Map.canvas", canvas, "canvas:computer-map", "core"));
    let mut managed = Vec::new();
    for (path, content, id, profile) in staged {
        let outcome = session
            .stage_file(
                Path::new(path),
                content.as_bytes(),
                id,
                profile,
                stamp,
                false,
            )
            .map_err(std::io::Error::from)?;
        if outcome.is_managed() && matches!(path, "Start Here.md" | "Computer Map.canvas") {
            managed.push(root.join(path));
        }
    }
    let conflicts = session.commit().map_err(std::io::Error::from)?;
    crate::generated_manifest::exclude_conflicted_paths(root, &mut managed, &conflicts);
    Ok(managed)
}

fn inventory_markdown(title: &str, payload: &Value) -> String {
    let mut out=format!("# {title}\n\nStored structural evidence; causation: not-inferred. Missing fields are unknown, not observed absence. Retained evidence is not current verification. PATH describes the observer, not project activation or compatibility. Capacities are per device, not additive.\n\n");
    let states = payload["states"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if states.is_empty() {
        out.push_str("No applicable observation recorded; evidence unavailable.\n\n");
    }
    let mut counts = BTreeMap::<&str, usize>::new();
    let mut omitted = 0;
    for row in states {
        let kind = row["state_type"].as_str().unwrap_or("unknown");
        let n = counts.entry(kind).or_default();
        *n += 1;
        if *n > 8 {
            omitted += 1;
            continue;
        }
        out.push_str(&format!(
            "## {} {}\n\n| Field | Observed value |\n| --- | --- |\n",
            markdown_text(kind),
            n
        ));
        for key in ["observed_at", "last_verified_at", "last_changed_at"] {
            out.push_str(&format!(
                "| {key} | {} |\n",
                markdown_text(row[key].as_str().unwrap_or("unknown"))
            ));
        }
        out.push_str(&format!(
            "| freshness | {} |\n",
            crate::diagnostic_current::freshness(
                &row["state"],
                row["last_verified_at"].is_string()
            )
        ));
        let state = &row["state"];
        for key in [
            "identity_status",
            "component_ref",
            "parent_component_ref",
            "location_ref",
            "parent_location_ref",
            "device_kind",
            "system_vendor",
            "product_name",
            "cpu_model",
            "cpu_logical_threads",
            "memory_total_kib",
            "memory_capacity_basis",
            "capacity_bytes",
            "driver",
            "drivers",
            "vendor",
            "model",
            "tool",
            "kind",
            "manager",
            "scope",
            "project_id",
            "version",
            "requested_version",
            "active_on_path",
            "retained",
            "probe_status",
            "requirements",
            "runtime_relationship",
            "hardware_observation",
        ] {
            let v = &state[key];
            if v.is_null() {
                continue;
            }
            if let Some(map) = v.as_object() {
                let fields: &[&str] = match key {
                    "runtime_relationship" => &[
                        "status",
                        "association",
                        "comparison_basis",
                        "retained",
                        "verified",
                        "runtime_refs",
                    ],
                    "hardware_observation" => &["complete", "retained_fields", "sources"],
                    "requirements" => &["python", "rust", "node", "go", "java"],
                    _ => &[],
                };
                for field in fields {
                    if let Some(v) = map.get(*field) {
                        let value = if key == "runtime_relationship"
                            && *field == "status"
                            && matches!(
                                v.as_str(),
                                Some(
                                    "declared_without_verified_runtime"
                                        | "unsupported_requirement"
                                        | "runtime_unavailable"
                                        | "ambiguous_association"
                                        | "missing_required_runtime"
                                        | "observed_compatible"
                                        | "observed_incompatible"
                                )
                            ) {
                            v.as_str().unwrap().to_owned()
                        } else {
                            visual_scalar(v)
                        };
                        out.push_str(&format!("| {key}.{field} | {value} |\n"));
                    }
                }
            } else {
                out.push_str(&format!("| {key} | {} |\n", visual_scalar(v)));
            }
        }
        out.push('\n');
    }
    out.push_str("## Source coverage\n\n| Source | Status | Last success | Last attempt |\n| --- | --- | --- | --- |\n");
    let coverage = payload["coverage"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if coverage.is_empty() {
        out.push_str("| applicable sources | not recorded / unknown | unknown | unknown |\n");
    }
    for r in coverage.iter().take(8) {
        out.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            visual_scalar(&r["collector_id"]),
            visual_scalar(&r["status"]),
            visual_scalar(&r["last_success_at"]),
            visual_scalar(&r["last_attempt_at"])
        ));
    }
    out.push_str(&format!("\nPresentation limits:8records per type,8coverage rows,8nested values,256characters per value. Omitted records:{omitted}; excess coverage:{}; nested/string detail may be abbreviated. JSON companion retains its existing contract.\n",coverage.len().saturating_sub(8)));
    out
}
fn visual_scalar(v: &Value) -> String {
    match v {
        Value::String(s) => {
            let lower = s.to_ascii_lowercase();
            if s.starts_with('/')
                || s.contains("://")
                || s.contains("\\")
                || s.contains("~/")
                || [
                    "password",
                    "token=",
                    "secret=",
                    "ghp_",
                    "github_pat_",
                    "sk-",
                    "authorization",
                ]
                .iter()
                .any(|x| lower.contains(x))
            {
                "[redacted-sensitive]".into()
            } else {
                markdown_text(s)
            }
        }
        Value::Bool(_) | Value::Number(_) => v.to_string(),
        Value::Array(a) => {
            let mut parts: Vec<_> = a
                .iter()
                .take(8)
                .filter(|v| !v.is_object() && !v.is_array())
                .map(visual_scalar)
                .collect();
            if a.len() > 8 {
                parts.push("[truncated]".into());
            }
            parts.join(", ")
        }
        Value::Object(m) => {
            // Only source-status enum maps; no arbitrary observed keys/values.
            [
                "inventory",
                "cpu",
                "memory",
                "platform",
                "graphics",
                "storage",
            ]
            .iter()
            .filter_map(|k| {
                m.get(*k)
                    .filter(|v| v.is_string())
                    .map(|v| format!("{k}:{}", visual_scalar(v)))
            })
            .collect::<Vec<_>>()
            .join(", ")
        }
        _ => "unknown".into(),
    }
}
fn render_project_diagnostic_sections(
    session: &mut GeneratedSession,
    root: &Path,
    db: &Path,
    profiles: &[Profile],
    _stamp: &str,
) -> std::io::Result<()> {
    let current = crate::storage::visual_project_subjects(db).map_err(std::io::Error::other)?;
    for project in &current {
        let rel = PathBuf::from("Projects/Details").join(format!("{project}.md"));
        let Some((full, _, entry)) = session
            .check_owned_and_unmodified(&rel)
            .map_err(std::io::Error::from)?
        else {
            continue;
        };
        let original = session
            .read_owned_file_string(&full)
            .map_err(std::io::Error::from)?;
        let body = original
            .split("\n## Diagnostic evidence\n")
            .next()
            .unwrap_or(&original);
        let mut text=String::from("\n## Diagnostic evidence\n\ncausation: not-inferred. Stored observations and derived relationships are evidence, not a diagnosis. Separate reader snapshots;32projects maximum, partial view.\n\n");
        let checkpoint = crate::checkpoints::project_context_checkpoint(db, project, &[]);
        let cp = checkpoint.as_ref().ok();
        let status = cp
            .and_then(|v| v["status"].as_str())
            .unwrap_or("unavailable");
        text.push_str(&format!("Known-good checkpoint: **{status}**. Historical comparison not performed by this view.\n\n"));
        text.push_str("### Recent relevant changes and project outcomes\n\n| Stream | Stored time | Observation |\n| --- | --- | --- |\n");
        for stream in ["v1", "v2"] {
            let query = crate::timeline::OrdinaryTimelineQuery {
                profiles,
                since: None,
                until: None,
                limit: 8,
                project: Some(project),
                include_global_context: false,
            };
            match crate::timeline::project_context_timeline(db, query, stream) {
                Ok(v) => {
                    for row in v["events"].as_array().into_iter().flatten() {
                        text.push_str(&format!(
                            "| {stream} | {} | {} |\n",
                            visual_scalar(&row["occurred_at"]),
                            visual_scalar(&row["event_type"])
                        ));
                    }
                    if v["truncated"] == true {
                        text.push_str("\nRecent changes truncated.\n");
                    }
                }
                Err(_) => text.push_str("\nRecent changes unavailable.\n"),
            }
        }
        match crate::incidents::visual_project_incidents(db, project) {
            Ok(index) => {
                text.push_str("\n### Diagnostic incidents (derived, non-causal)\n\n");
                if index.incidents.is_empty() {
                    text.push_str("No incident derived from the bounded qualified inputs; incomplete history is not absence.\n");
                }
                for i in index.incidents.iter().take(4) {
                    text.push_str(&format!(
                        "- {}: {} outcome {} at {}.\n",
                        markdown_text(&i.state),
                        markdown_text(&i.failure.kind),
                        markdown_text(&i.failure.status),
                        markdown_text(&i.failure.observed_at)
                    ));
                }
                text.push_str("Incident inputs limited to32checkpoints/32outcomes; relationship history may be incomplete.\n");
            }
            Err(_) => text.push_str("\nDiagnostic incidents unavailable.\n"),
        }
        text.push_str("\n### Source coverage and freshness\n\n");
        match crate::correlation::context_coverage(db, profiles) {
            Ok(rows) => {
                for r in rows.iter().take(12) {
                    text.push_str(&format!(
                        "- {}: {}; {}.\n",
                        visual_scalar(&r["collector_id"]),
                        visual_scalar(&r["coverage_status"]),
                        visual_scalar(&r["reason_code"])
                    ));
                }
            }
            Err(_) => text.push_str("Coverage unavailable.\n"),
        }
        text.push_str("\n### Suggested investigations\n\n- Verify missing or retained observations before drawing conclusions.\n- Compare recorded changes with a qualified checkpoint using the existing local project-diagnose command.\n- Review available Hardware and Runtime Relationships views; global hardware does not establish project compatibility.\n");
        session
            .stage_file(
                &rel,
                format!("{body}{text}").as_bytes(),
                &entry.resource_identity,
                &entry.profile,
                &entry.generated_at,
                false,
            )
            .map_err(std::io::Error::from)?;
    }
    let _ = root;
    Ok(())
}

pub(crate) fn safe_wikilink(target: &str, label: Option<&str>, table: bool) -> String {
    if target.chars().any(|c| {
        c.is_control()
            || matches!(c, '[' | ']' | '#' | '|' | '\\' | ':')
            || matches!(c as u32,0x061c|0x200b..=0x200f|0x2028..=0x202e|0x2060..=0x206f|0xfeff)
    }) || target.starts_with('/')
        || target.split('/').any(|p| p == "..")
    {
        return markdown_text(label.unwrap_or(target));
    }
    match label {
        None => format!("[[{target}]]"),
        Some(label) if table => format!("[[{target}\\|{}]]", markdown_text(label)),
        Some(label) => format!("[[{target}|{}]]", markdown_text(label)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{initialize_database, record_external_event, NewExternalEvent};
    use crate::v2_storage::{initialize_v2_extension, put_v2_coverage, put_v2_state};
    use serde_json::json;
    use tempfile::tempdir;

    fn write_owned(
        generated_root: &Path,
        rel: &Path,
        content: &str,
        identity: &str,
        profile: &str,
    ) {
        crate::generated_manifest::publish_manifest_file(
            generated_root,
            rel,
            content.as_bytes(),
            identity,
            profile,
            "2026-09-22T21:00:00-04:00",
        )
        .unwrap();
    }

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn deterministic_frontmatter_is_narrow() {
        let rendered = render_frontmatter(&Frontmatter {
            semantic_type: Some(SemanticType::Runtime),
            observed_at: "2026-09-22T21:26:28-04:00",
            project: Some("example-project"),
            runtime: Some("python3"),
            runtime_kind: Some("python"),
            manager: Some("system"),
            scope: Some("system"),
            active_on_path: Some(true),
            ..Frontmatter::default()
        });

        assert_eq!(
            rendered,
            "---\n\
sm_schema: \"statememory.obsidian.v1\"\n\
sm_source: \"statememory\"\n\
sm_generated: true\n\
sm_type: \"runtime\"\n\
sm_observed_at: \"2026-09-22T21:26:28-04:00\"\n\
sm_project: \"example-project\"\n\
sm_runtime: \"python3\"\n\
sm_runtime_kind: \"python\"\n\
sm_manager: \"system\"\n\
sm_scope: \"system\"\n\
sm_active_on_path: true\n\
---\n"
        );
    }

    #[test]
    fn semantic_pass_is_idempotent_and_preserves_bodies() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let project = generated.join("Projects/Details/example-project.md");
        let unmanifested_human = generated.join("Projects/Details/human-unmanifested.md");

        write_owned(
            &generated,
            Path::new("Projects/Details/example-project.md"),
            "# example-project\n\nExisting [[link]] stays.\n",
            "project:example-project",
            "developer",
        );
        write_owned(
            &generated,
            Path::new("Projects/Dashboard.md"),
            "# Projects\n",
            "project-dashboard",
            "developer",
        );
        write_owned(
            &generated,
            Path::new("Systems/Kubuntu Workstation.md"),
            "# Workstation\n",
            "workstation",
            "core",
        );
        write_owned(
            &generated,
            Path::new("Systems/System Provenance.md"),
            "# Provenance\n",
            "provenance",
            "core",
        );
        write_owned(
            &generated,
            Path::new("Systems/Setup History.md"),
            "# Setup\n",
            "setup-history",
            "core",
        );
        write_owned(
            &generated,
            Path::new("Systems/Runtimes/python3.md"),
            "# Python\n",
            "runtime:python3",
            "developer",
        );
        write_owned(
            &generated,
            Path::new("Daily/Today.md"),
            "# Today\n",
            "daily:today",
            "core",
        );
        write_owned(
            &generated,
            Path::new("Daily/2026-09-22.md"),
            "# Today\n",
            "daily:2026-09-22",
            "core",
        );
        write(&unmanifested_human, "# Human Note\nNever annotate me.\n");

        let projects = vec![serde_json::json!({
            "name": "example-project",
            "types": ["rust"]
        })];
        let runtimes = vec![serde_json::json!({
            "name": "python3",
            "kind": "python",
            "manager": "system",
            "scope": "system",
            "active_on_path": true
        })];
        let metadata = BTreeMap::from([(
            "example-project".to_owned(),
            ProjectMetadata {
                category: "Core / Systems".to_owned(),
                status: "active".to_owned(),
            },
        )]);

        render_obsidian_semantic_views(
            &generated,
            "2026-09-22T21:26:28-04:00",
            &projects,
            &runtimes,
            Some(&metadata),
        )
        .unwrap();
        let first = fs::read_to_string(&project).unwrap();

        render_obsidian_semantic_views(
            &generated,
            "2026-09-22T21:26:28-04:00",
            &projects,
            &runtimes,
            Some(&metadata),
        )
        .unwrap();
        let second = fs::read_to_string(&project).unwrap();

        assert_eq!(first, second);
        assert!(second.contains("sm_type: \"project\""));
        assert!(second.contains("sm_category: \"Core / Systems\""));
        assert!(second.contains("sm_status: \"active\""));
        assert!(generated.join("Views/StateMemory.base").is_file());
        assert!(generated.join("Start Here.md").is_file());
        assert!(generated.join("Computer Map.canvas").is_file());
        let start_here = fs::read_to_string(generated.join("Start Here.md")).unwrap();
        assert!(start_here.contains("sm_id: \"orientation:start-here\""));
        assert!(start_here.contains("sm_version: \"2.0.0-preview\""));
        assert!(start_here.contains("[[Generated/Computer Map.canvas|Interactive Computer Map]]"));
        assert!(second.contains("sm_id: \"example-project\""));
        assert!(second.contains("sm_version: \"2.0.0-preview\""));
        assert!(second.contains("sm_last_verified: \"2026-09-22T21:26:28-04:00\""));
        assert_eq!(
            fs::read_to_string(&unmanifested_human).unwrap(),
            "# Human Note\nNever annotate me.\n"
        );
    }

    #[test]
    fn foreign_frontmatter_is_never_replaced() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let project = generated.join("Projects/Details/demo.md");
        let original = "---\nhuman: true\n---\n# Demo\n";
        write(&project, original);

        let projects = vec![serde_json::json!({"name": "demo", "types": ["rust"]})];
        render_obsidian_semantic_views(
            &generated,
            "2026-09-22T21:26:28-04:00",
            &projects,
            &[],
            None,
        )
        .unwrap();

        assert_eq!(fs::read_to_string(project).unwrap(), original);
    }

    #[test]
    fn pass_never_mutates_human_vault_or_obsidian_config() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let human = root.path().join("Home.md");
        let graph = root.path().join(".obsidian/graph.json");
        write(&human, "human home\n");
        write(&graph, "{\"human\":true}\n");
        write(&generated.join("Projects/Dashboard.md"), "# Projects\n");

        render_obsidian_semantic_views(&generated, "2026-09-22T21:26:28-04:00", &[], &[], None)
            .unwrap();

        assert_eq!(fs::read_to_string(human).unwrap(), "human home\n");
        assert_eq!(fs::read_to_string(graph).unwrap(), "{\"human\":true}\n");
    }

    #[test]
    fn owned_frontmatter_can_be_refreshed_without_duplication() {
        let original = concat!(
            "---\n",
            "sm_schema: \"statememory.obsidian.v1\"\n",
            "sm_generated: true\n",
            "sm_type: \"project\"\n",
            "---\n",
            "# Demo\n"
        );
        assert_eq!(without_owned_frontmatter(original), Some("# Demo\n"));

        let foreign = "---\nsm_generated: true\n---\n# Demo\n";
        assert_eq!(without_owned_frontmatter(foreign), None);
    }

    #[test]
    fn reconciliation_semantics_use_only_durable_bounded_evidence() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let generated = root.path().join("Generated");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_v2_coverage(
            &database,
            CONTEXT_COLLECTOR_ID,
            "healthy",
            "2026-09-22T21:30:00-04:00",
            None,
        )
        .unwrap();
        put_v2_coverage(
            &database,
            TOOLCHAIN_COLLECTOR_ID,
            "healthy",
            "2026-09-22T21:30:00-04:00",
            None,
        )
        .unwrap();

        put_v2_state(
            &database,
            CONTEXT_STATE_TYPE,
            CONTEXT_STATE_SUBJECT,
            "2026-09-22T21:30:00-04:00",
            &json!({
                "machine": {
                    "id": "gaming-pc",
                    "recognition": "automatic",
                    "enrollment_status": "enrolled"
                },
                "profile": {"profile_id": "development"},
                "active_project": {
                    "project_id": "demo",
                    "source": "explicit",
                    "confidence": "authoritative"
                },
                "detected_project": {
                    "project_id": "demo",
                    "confidence": "high",
                    "ambiguous": false
                },
                "health": {"status": "current"}
            }),
        )
        .unwrap();

        put_v2_state(
            &database,
            "developer-toolchain-mise",
            "mise:node",
            "2026-09-22T21:30:00-04:00",
            &json!({
                "tool": "node",
                "version": "22.14.0"
            }),
        )
        .unwrap();

        let bear_details = json!({
            "previous_profile": "balanced",
            "profile": "performance",
            "activation": "manual"
        });
        record_external_event(
            &database,
            NewExternalEvent {
                occurred_at: "2026-09-22T21:30:01-04:00",
                recorded_at: "2026-09-22T21:30:01-04:00",
                event_type: "profile.activated",
                category: "operating-profile",
                subject: "BEAR",
                source: "bear",
                observation_type: "reported",
                confidence: "direct",
                source_event_id: "semantic-test-bear-profile",
                before_state: None,
                after_state: None,
                details: Some(&bear_details),
            },
        )
        .unwrap();

        let bear_runtime = generated.join("Systems/BEAR Runtime.md");
        let foreign_authority = generated.join("Systems/Resource Authority.md");
        write_owned(
            &generated,
            Path::new("Systems/BEAR Runtime.md"),
            "# BEAR Runtime\n\nBody stays.\n",
            "bear:runtime",
            "ai",
        );
        write_owned(
            &generated,
            Path::new("Dashboard.md"),
            "# Dashboard\n",
            "bear:dashboard",
            "ai",
        );
        let foreign = "---\nhuman: true\n---\n# Human authority note\n";
        write(&foreign_authority, foreign);

        let result = render_reconciliation_semantic_views(
            &generated,
            &database,
            "2026-09-22T21:31:00-04:00",
            None,
        )
        .unwrap();

        assert_eq!(result.status, "healthy");
        assert_eq!(result.generated_files, 2);

        let evidence = fs::read_to_string(generated.join("Systems/AI OS Evidence.md")).unwrap();
        assert!(evidence.contains("sm_type: \"ai-os-evidence\""));
        assert!(evidence.contains("sm_context_coverage: \"healthy\""));
        assert!(evidence.contains("sm_toolchain_coverage: \"healthy\""));
        assert!(evidence.contains("Retained profile evidence: development"));
        assert!(evidence.contains("Retained active-project evidence: demo"));
        assert!(evidence.contains("developer-toolchain-mise"));
        assert!(evidence.contains("Latest curated operating profile: **performance**"));

        // The semantic view summarizes durable state; it does not dump the
        // underlying Context identity or toolchain state payload.
        assert!(!evidence.contains("gaming-pc"));
        assert!(!evidence.contains("22.14.0"));

        let bear_runtime_text = fs::read_to_string(&bear_runtime).unwrap();
        assert!(bear_runtime_text.contains("sm_type: \"bear-runtime\""));
        assert!(bear_runtime_text.contains("sm_domain: \"bear\""));
        assert!(bear_runtime_text.contains("Body stays."));

        assert_eq!(fs::read_to_string(&foreign_authority).unwrap(), foreign);

        let base = fs::read_to_string(generated.join("Views/StateMemory.base")).unwrap();
        assert!(base.contains("name: \"AI OS\""));
        assert!(base.contains("sm_context_coverage"));
        assert!(base.contains("sm_toolchain_coverage"));
    }

    #[test]
    fn context_coverage_degrades_without_erasing_retained_projection() {
        let root = tempdir().unwrap();
        let database = root.path().join("state/statememory.db");
        let generated = root.path().join("Generated");
        initialize_database(&database).unwrap();
        initialize_v2_extension(&database).unwrap();

        put_v2_state(
            &database,
            CONTEXT_STATE_TYPE,
            CONTEXT_STATE_SUBJECT,
            "2026-09-22T21:30:00-04:00",
            &json!({
                "profile": {"profile_id": "development"},
                "active_project": {
                    "project_id": "demo",
                    "source": "explicit",
                    "confidence": "authoritative"
                },
                "detected_project": {
                    "project_id": "demo",
                    "confidence": "high",
                    "ambiguous": false
                },
                "health": {"status": "current"}
            }),
        )
        .unwrap();
        put_v2_coverage(
            &database,
            CONTEXT_COLLECTOR_ID,
            "degraded",
            "2026-09-22T21:31:00-04:00",
            Some("context-snapshot-private-field"),
        )
        .unwrap();
        put_v2_coverage(
            &database,
            TOOLCHAIN_COLLECTOR_ID,
            "unavailable",
            "2026-09-22T21:31:00-04:00",
            Some("mise-not-installed"),
        )
        .unwrap();

        render_reconciliation_semantic_views(
            &generated,
            &database,
            "2026-09-22T21:31:00-04:00",
            None,
        )
        .unwrap();

        let evidence = fs::read_to_string(generated.join("Systems/AI OS Evidence.md")).unwrap();
        assert!(evidence.contains("sm_context_coverage: \"degraded\""));
        assert!(evidence.contains("sm_toolchain_coverage: \"unavailable\""));
        assert!(evidence.contains("Coverage: **degraded**"));
        assert!(evidence.contains("Retained profile evidence: development"));
        assert!(evidence.contains("Retained active-project evidence: demo"));
    }
}
