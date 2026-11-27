use crate::generated_manifest::{GeneratedError, GeneratedSession};
use crate::storage::{open_database_read_only, StorageError};
use rusqlite::params;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct BearPresentation {
    pub active_profile: Option<String>,
    pub profile_activation: Option<String>,
    pub overridden_resources: Option<i64>,
    pub service_health: BTreeMap<String, String>,
    pub performance_baselines: Vec<Map<String, Value>>,
    pub configuration_events: Vec<BearEvent>,
    pub recent_events: Vec<BearEvent>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BearEvent {
    pub id: i64,
    pub occurred_at: String,
    pub event_type: String,
    pub category: String,
    pub subject: String,
    pub details: Map<String, Value>,
    pub source_event_id: Option<String>,
}

pub fn build_bear_presentation(
    database_path: &Path,
    recent_limit: usize,
) -> Result<BearPresentation, StorageError> {
    let events = bear_events(database_path, recent_limit.max(100))?;
    let mut active_profile = None;
    let mut profile_activation = None;
    let mut overridden_resources = None;
    let mut service_health = BTreeMap::<String, String>::new();

    for event in events.iter().rev() {
        match event.event_type.as_str() {
            "profile.activated" => {
                active_profile = text(event.details.get("profile"));
                profile_activation = text(event.details.get("activation"));
            }
            "resource.budget_approved" => {
                overridden_resources = event
                    .details
                    .get("overridden_resources")
                    .and_then(Value::as_i64);
            }
            "service.health_changed" => {
                let service = text(event.details.get("service"));
                let status = text(event.details.get("status"));
                if let (Some(service), Some(status)) = (service, status) {
                    service_health.insert(service, status);
                }
            }
            _ => {}
        }
    }

    let performance_baselines = events
        .iter()
        .filter(|event| event.event_type == "performance.baseline_recorded")
        .take(20)
        .map(|event| event.details.clone())
        .collect::<Vec<_>>();
    let configuration_events = events
        .iter()
        .filter(|event| event.event_type == "configuration.migrated")
        .take(20)
        .cloned()
        .collect::<Vec<_>>();

    Ok(BearPresentation {
        active_profile,
        profile_activation,
        overridden_resources,
        service_health,
        performance_baselines,
        configuration_events,
        recent_events: events.into_iter().take(recent_limit).collect(),
    })
}

pub fn render_bear_views(
    generated_root: &Path,
    database_path: &Path,
    observed_at: &str,
) -> Result<Vec<PathBuf>, BearViewError> {
    let presentation = build_bear_presentation(database_path, 50)?;
    let targets = [
        (
            "Dashboard.md",
            "bear:dashboard",
            dashboard_markdown(&presentation, observed_at),
        ),
        (
            "Systems/BEAR Runtime.md",
            "bear:runtime",
            bear_runtime_markdown(&presentation, observed_at),
        ),
        (
            "Systems/Resource Authority.md",
            "bear:resource-authority",
            resource_authority_markdown(&presentation, observed_at),
        ),
        (
            "Systems/Performance Baselines.md",
            "bear:performance-baselines",
            performance_markdown(&presentation, observed_at),
        ),
        (
            "Provenance/Timeline.md",
            "bear:timeline",
            timeline_markdown(&presentation, observed_at),
        ),
        (
            "Provenance/Recent Changes.md",
            "bear:recent-changes",
            recent_changes_markdown(&presentation, observed_at),
        ),
        (
            "Provenance/BEAR Events.md",
            "bear:events",
            bear_events_markdown(&presentation, observed_at),
        ),
        (
            "Provenance/Configuration Changes.md",
            "bear:configuration-changes",
            configuration_markdown(&presentation, observed_at),
        ),
    ];

    let mut session = GeneratedSession::open(generated_root)?;
    let mut paths = Vec::new();
    for (rel, identity, content) in &targets {
        let outcome = session.stage_file(
            Path::new(rel),
            content.as_bytes(),
            identity,
            "ai",
            observed_at,
            true,
        )?;
        if outcome.is_managed() {
            paths.push(generated_root.join(rel));
        }
    }
    let conflicts = session.commit()?;
    crate::generated_manifest::exclude_conflicted_paths(generated_root, &mut paths, &conflicts);
    paths.sort();
    Ok(paths)
}

pub fn render_bear_views_safely(
    generated_root: &Path,
    database_path: &Path,
    observed_at: &str,
) -> Vec<PathBuf> {
    render_bear_views(generated_root, database_path, observed_at).unwrap_or_default()
}

pub fn latest_bear_event_id(database_path: &Path) -> Result<i64, StorageError> {
    let connection = open_database_read_only(database_path)?;
    connection
        .query_row(
            "SELECT COALESCE(MAX(id), 0) FROM events WHERE source = 'bear'",
            [],
            |row| row.get(0),
        )
        .map_err(StorageError::from)
}

#[derive(Debug)]
pub enum BearViewError {
    Storage(StorageError),
    Io(std::io::Error),
    PathEscape,
}

impl std::fmt::Display for BearViewError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "{error}"),
            Self::Io(error) => write!(formatter, "{error}"),
            Self::PathEscape => formatter.write_str("generated_path_escape"),
        }
    }
}

impl std::error::Error for BearViewError {}

impl From<StorageError> for BearViewError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

impl From<std::io::Error> for BearViewError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<GeneratedError> for BearViewError {
    fn from(value: GeneratedError) -> Self {
        match value {
            GeneratedError::UnsafePath { .. }
            | GeneratedError::SymlinkEscape { .. }
            | GeneratedError::IsolationViolation(_) => Self::PathEscape,
            GeneratedError::CorruptManifest { .. } | GeneratedError::Io(_) => {
                Self::Io(value.into())
            }
        }
    }
}

fn bear_events(database_path: &Path, limit: usize) -> Result<Vec<BearEvent>, StorageError> {
    let connection = open_database_read_only(database_path)?;
    let mut statement = connection.prepare(
        "
        SELECT id, occurred_at, event_type, category, subject, details, source_event_id
        FROM events
        WHERE source = 'bear'
        ORDER BY occurred_at DESC, id DESC
        LIMIT ?
        ",
    )?;
    let rows = statement.query_map(params![limit as i64], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<String>>(6)?,
        ))
    })?;

    let mut events = Vec::new();
    for row in rows {
        let (id, occurred_at, event_type, category, subject, details_text, source_event_id) = row?;
        let details = match details_text {
            None => Map::new(),
            Some(text) => match serde_json::from_str::<Value>(&text)? {
                Value::Object(details) => details,
                _ => Map::new(),
            },
        };
        events.push(BearEvent {
            id,
            occurred_at,
            event_type,
            category,
            subject,
            details,
            source_event_id,
        });
    }
    Ok(events)
}

fn dashboard_markdown(p: &BearPresentation, observed_at: &str) -> String {
    page(
        "# 🧠 LogicLab System Dashboard",
        observed_at,
        vec![
            "[[Generated/Systems/Kubuntu Workstation|Kubuntu Workstation]] · [[Generated/Systems/BEAR Runtime|BEAR Runtime]] · [[Generated/Systems/System Provenance|System Provenance]]".to_owned(),
            String::new(),
            "## BEAR".to_owned(),
            format!(
                "- Active profile: **{}**",
                md(p.active_profile.as_deref().unwrap_or("unknown"))
            ),
            format!(
                "- Profile activation: {}",
                md(p.profile_activation.as_deref().unwrap_or("unknown"))
            ),
            format!("- Services tracked: **{}**", p.service_health.len()),
            format!("- Recent curated events: **{}**", p.recent_events.len()),
            String::new(),
            "## Provenance".to_owned(),
            "- [[Generated/Provenance/Recent Changes|Recent Changes]]".to_owned(),
            "- [[Generated/Provenance/Timeline|Timeline]]".to_owned(),
            "- [[Generated/Provenance/BEAR Events|BEAR Events]]".to_owned(),
            "- [[Generated/Provenance/Configuration Changes|Configuration Changes]]".to_owned(),
        ],
    )
}

fn bear_runtime_markdown(p: &BearPresentation, observed_at: &str) -> String {
    let mut lines = vec![
        "[[Generated/Dashboard|← Dashboard]] · [[Generated/Systems/Resource Authority|Resource Authority]]".to_owned(),
        String::new(),
        "## Current runtime presentation".to_owned(),
        format!(
            "- Active profile: **{}**",
            md(p.active_profile.as_deref().unwrap_or("unknown"))
        ),
        format!(
            "- Activation: {}",
            md(p.profile_activation.as_deref().unwrap_or("unknown"))
        ),
        String::new(),
        "## Service health".to_owned(),
    ];
    if p.service_health.is_empty() {
        lines.push("- No curated service-health transition recorded.".to_owned());
    } else {
        for (name, status) in &p.service_health {
            lines.push(format!("- **{}**: {}", md(name), md(status)));
        }
    }
    lines.extend([String::new(), "## Recent curated runtime events".to_owned()]);
    for event in p.recent_events.iter().take(15) {
        lines.push(event_line(event));
    }
    page("# 🐻 BEAR Runtime", observed_at, lines)
}

fn resource_authority_markdown(p: &BearPresentation, observed_at: &str) -> String {
    let value = p
        .overridden_resources
        .map(|value| value.to_string())
        .unwrap_or_else(|| "unknown".to_owned());
    let events = p
        .recent_events
        .iter()
        .filter(|event| event.category == "resource-authority")
        .take(20)
        .collect::<Vec<_>>();
    let mut lines = vec![
        "[[Generated/Dashboard|← Dashboard]] · [[Generated/Systems/BEAR Runtime|BEAR Runtime]]"
            .to_owned(),
        String::new(),
        format!("Latest approved overridden-resource count: **{value}**"),
        String::new(),
        "## Recent resource-authority provenance".to_owned(),
    ];
    if events.is_empty() {
        lines.push("- No curated resource-authority event recorded.".to_owned());
    } else {
        for event in events {
            lines.push(event_line(event));
        }
    }
    page("# ⚖️ Resource Authority", observed_at, lines)
}

fn performance_markdown(p: &BearPresentation, observed_at: &str) -> String {
    let mut lines = vec![
        "[[Generated/Dashboard|← Dashboard]]".to_owned(),
        String::new(),
        "| Baseline | CPU millis | RSS KiB | Duration s |".to_owned(),
        "|---|---:|---:|---:|".to_owned(),
    ];
    for details in &p.performance_baselines {
        lines.push(format!(
            "| {} | {} | {} | {} |",
            details
                .get("name")
                .map(table)
                .unwrap_or_else(|| "baseline".to_owned()),
            integer(details.get("cpu_millis")),
            integer(details.get("rss_kib")),
            integer(details.get("duration_seconds")),
        ));
    }
    if p.performance_baselines.is_empty() {
        lines.push("| — | — | — | — |".to_owned());
    }
    page("# 📈 Performance Baselines", observed_at, lines)
}

fn timeline_markdown(p: &BearPresentation, observed_at: &str) -> String {
    let mut lines = vec![
        "[[Generated/Dashboard|← Dashboard]]".to_owned(),
        String::new(),
        "## Curated timeline".to_owned(),
    ];
    if p.recent_events.is_empty() {
        lines.push("- No curated BEAR events recorded.".to_owned());
    } else {
        for event in p.recent_events.iter().rev() {
            lines.push(event_line(event));
        }
    }
    page("# 🕰 Provenance Timeline", observed_at, lines)
}

fn recent_changes_markdown(p: &BearPresentation, observed_at: &str) -> String {
    let mut lines = vec![
        "[[Generated/Dashboard|← Dashboard]]".to_owned(),
        String::new(),
        "## Recent meaningful changes".to_owned(),
    ];
    if p.recent_events.is_empty() {
        lines.push("- No curated BEAR changes recorded.".to_owned());
    } else {
        for event in p.recent_events.iter().take(20) {
            lines.push(event_line(event));
        }
    }
    page("# 🔄 Recent Changes", observed_at, lines)
}

fn bear_events_markdown(p: &BearPresentation, observed_at: &str) -> String {
    let mut lines = vec![
        "[[Generated/Dashboard|← Dashboard]]".to_owned(),
        String::new(),
        "| Time | Event | Subject | Event ID |".to_owned(),
        "|---|---|---|---|".to_owned(),
    ];
    for event in &p.recent_events {
        lines.push(format!(
            "| {} | {} | {} | `{}` |",
            table(&Value::String(event.occurred_at.clone())),
            table(&Value::String(event.event_type.clone())),
            table(&Value::String(event.subject.clone())),
            code(event.source_event_id.as_deref().unwrap_or("—")),
        ));
    }
    if p.recent_events.is_empty() {
        lines.push("| — | — | — | — |".to_owned());
    }
    page("# 🐻 BEAR Events", observed_at, lines)
}

fn configuration_markdown(p: &BearPresentation, observed_at: &str) -> String {
    let mut lines = vec![
        "[[Generated/Dashboard|← Dashboard]]".to_owned(),
        String::new(),
        "| Time | Component | From | To |".to_owned(),
        "|---|---|---:|---:|".to_owned(),
    ];
    for event in &p.configuration_events {
        lines.push(format!(
            "| {} | {} | {} | {} |",
            table(&Value::String(event.occurred_at.clone())),
            event
                .details
                .get("component")
                .map(table)
                .unwrap_or_else(|| "unknown".to_owned()),
            integer(event.details.get("from_version")),
            integer(event.details.get("to_version")),
        ));
    }
    if p.configuration_events.is_empty() {
        lines.push("| — | — | — | — |".to_owned());
    }
    page("# ⚙️ Configuration Changes", observed_at, lines)
}

fn page(title: &str, observed_at: &str, lines: Vec<String>) -> String {
    let mut output = vec![
        title.to_owned(),
        String::new(),
        "> Generated by LogicLab StateMemory from durable provenance. Do not edit by hand."
            .to_owned(),
        String::new(),
    ];
    output.extend(lines);
    output.extend([
        String::new(),
        format!("Generated: `{}`", code(observed_at)),
        String::new(),
    ]);
    output.join("\n")
}

fn event_line(event: &BearEvent) -> String {
    format!(
        "- `{}` **{}** — {}",
        code(&event.occurred_at),
        md(&event.event_type),
        md(&event.subject)
    )
}

#[cfg(test)]
fn write_generated(root: &Path, path: &Path, content: &str) -> Result<(), BearViewError> {
    crate::generated_manifest::publish_manifest_file(
        root,
        path,
        content.as_bytes(),
        "bear:view",
        "ai",
        &crate::generated_manifest::utc_now(),
    )?;
    Ok(())
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn md(value: &str) -> String {
    value
        .replace(['\r', '\n'], " ")
        .replace('|', "\\|")
        .replace('`', "'")
}

fn table(value: &Value) -> String {
    match value {
        Value::String(value) => md(value),
        other => md(&other.to_string()),
    }
}

fn code(value: &str) -> String {
    value
        .replace('`', "'")
        .replace(['\r', '\n'], " ")
        .replace('|', "\\|")
}

fn integer(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_i64)
        .map(|value| value.to_string())
        .unwrap_or_else(|| "—".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{initialize_database, record_external_event, NewExternalEvent};
    use serde_json::json;
    use tempfile::tempdir;

    fn seed(database: &Path) {
        initialize_database(database).unwrap();
        let rows = vec![
            (
                "bear-profile-1",
                "2026-08-19T19:00:00Z",
                "profile.activated",
                "operating-profile",
                json!({"previous_profile":"balanced","profile":"performance","activation":"manual"}),
            ),
            (
                "bear-resource-1",
                "2026-08-19T19:00:01Z",
                "resource.budget_approved",
                "resource-authority",
                json!({"overridden_resources":2}),
            ),
            (
                "bear-health-1",
                "2026-08-19T19:00:02Z",
                "service.health_changed",
                "service-health",
                json!({"service":"StateManager","previous_status":"degraded","status":"healthy"}),
            ),
            (
                "bear-config-1",
                "2026-08-19T19:00:03Z",
                "configuration.migrated",
                "configuration",
                json!({"component":"runtime","from_version":2,"to_version":3}),
            ),
            (
                "bear-perf-1",
                "2026-08-19T19:00:04Z",
                "performance.baseline_recorded",
                "performance",
                json!({"name":"idle","cpu_millis":125,"rss_kib":42000,"duration_seconds":300}),
            ),
        ];

        for (source_event_id, occurred_at, event_type, category, details) in rows {
            record_external_event(
                database,
                NewExternalEvent {
                    occurred_at,
                    recorded_at: occurred_at,
                    event_type,
                    category,
                    subject: "BEAR",
                    source: "bear",
                    observation_type: "reported",
                    confidence: "direct",
                    source_event_id,
                    before_state: None,
                    after_state: None,
                    details: Some(&details),
                },
            )
            .unwrap();
        }
    }

    #[test]
    fn presentation_reduces_latest_bear_status() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed(&database);

        let presentation = build_bear_presentation(&database, 50).unwrap();

        assert_eq!(presentation.active_profile.as_deref(), Some("performance"));
        assert_eq!(presentation.profile_activation.as_deref(), Some("manual"));
        assert_eq!(presentation.overridden_resources, Some(2));
        assert_eq!(
            presentation
                .service_health
                .get("StateManager")
                .map(String::as_str),
            Some("healthy")
        );
        assert_eq!(
            presentation.performance_baselines[0]
                .get("name")
                .and_then(Value::as_str),
            Some("idle")
        );
        assert_eq!(presentation.recent_events.len(), 5);
    }

    #[test]
    fn safe_renderer_failure_does_not_change_durable_bear_history() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        seed(&database);
        let before = build_bear_presentation(&database, 50).unwrap();

        let blocked_root = root.path().join("blocked");
        fs::write(&blocked_root, "not a directory").unwrap();
        let rendered = render_bear_views_safely(&blocked_root, &database, "2026-08-19T19:05:00Z");

        assert!(rendered.is_empty());
        let after = build_bear_presentation(&database, 50).unwrap();
        assert_eq!(after, before);
    }

    #[test]
    fn user_action_provenance_flows_through_existing_bear_views() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        let generated = root.path().join("Generated");
        initialize_database(&database).unwrap();

        for (source_event_id, occurred_at, event_type, subject, details) in [
            (
                "bear-fixture-application-launch-1",
                "2026-08-21T04:00:00Z",
                "application.launch",
                "steam",
                json!({
                    "application":"steam",
                    "outcome":"succeeded",
                    "authority":"explicit-user-request"
                }),
            ),
            (
                "bear-fixture-game-launch-1",
                "2026-08-21T04:00:01Z",
                "game.launch",
                "The Elder Scrolls V: Skyrim Special Edition",
                json!({
                    "game":"The Elder Scrolls V: Skyrim Special Edition",
                    "source":"steam",
                    "app_id":489830,
                    "outcome":"succeeded",
                    "authority":"explicit-user-request"
                }),
            ),
        ] {
            record_external_event(
                &database,
                NewExternalEvent {
                    occurred_at,
                    recorded_at: occurred_at,
                    event_type,
                    category: "user-action",
                    subject,
                    source: "bear",
                    observation_type: "reported",
                    confidence: "direct",
                    source_event_id,
                    before_state: None,
                    after_state: None,
                    details: Some(&details),
                },
            )
            .unwrap();
        }

        let paths = render_bear_views(&generated, &database, "2026-08-21T04:03:00Z").unwrap();
        assert_eq!(paths.len(), 8);

        let events = fs::read_to_string(generated.join("Provenance/BEAR Events.md")).unwrap();
        let timeline = fs::read_to_string(generated.join("Provenance/Timeline.md")).unwrap();

        for expected in [
            "application.launch",
            "bear-fixture-application-launch-1",
            "game.launch",
            "bear-fixture-game-launch-1",
            "The Elder Scrolls V: Skyrim Special Edition",
        ] {
            assert!(
                events.contains(expected),
                "missing BEAR event view value: {expected}"
            );
        }
        assert!(timeline.contains("application.launch"));
        assert!(timeline.contains("game.launch"));
    }

    #[test]
    fn generated_writer_rejects_symlink_escape() {
        use std::os::unix::fs::symlink;

        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let outside = root.path().join("outside");
        fs::create_dir_all(&generated).unwrap();
        fs::create_dir_all(&outside).unwrap();
        symlink(&outside, generated.join("Systems")).unwrap();

        let target = generated.join("Systems/BEAR Runtime.md");
        let result = write_generated(&generated, &target, "escape");

        assert!(matches!(result, Err(BearViewError::PathEscape)));
        assert!(!outside.join("BEAR Runtime.md").exists());
    }

    #[test]
    fn generated_writer_rejects_paths_outside_root() {
        let root = tempdir().unwrap();
        let generated = root.path().join("Generated");
        let escaped = root.path().join("escape.md");

        let result = write_generated(&generated, &escaped, "escape");

        assert!(matches!(result, Err(BearViewError::PathEscape)));
        assert!(!escaped.exists());
    }

    #[test]
    fn rendered_views_are_rebuildable_and_confined_to_generated_root() {
        let root = tempdir().unwrap();
        let database = root.path().join("statememory.db");
        let generated = root.path().join("Generated");
        seed(&database);

        let paths = render_bear_views(&generated, &database, "2026-08-19T19:05:00Z").unwrap();

        assert_eq!(paths.len(), 8);
        assert!(generated.join("Dashboard.md").exists());
        assert!(generated.join("Systems/BEAR Runtime.md").exists());
        assert!(generated.join("Systems/Resource Authority.md").exists());
        assert!(generated.join("Systems/Performance Baselines.md").exists());
        assert!(generated.join("Provenance/Timeline.md").exists());
        assert!(generated.join("Provenance/Recent Changes.md").exists());
        assert!(generated.join("Provenance/BEAR Events.md").exists());
        assert!(generated
            .join("Provenance/Configuration Changes.md")
            .exists());

        let runtime = fs::read_to_string(generated.join("Systems/BEAR Runtime.md")).unwrap();
        assert!(runtime.contains("performance"));
        let combined = paths
            .iter()
            .map(|path| fs::read_to_string(path).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!combined.contains("\"details\""));
        assert!(!combined.to_lowercase().contains("api_key"));
        assert!(!combined.to_lowercase().contains("stdout"));
    }
}
