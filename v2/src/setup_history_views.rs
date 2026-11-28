use crate::generated_manifest::GeneratedSession;
use crate::history::{HistoryEvent, HistorySummary};
use chrono::{DateTime, FixedOffset};
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};

pub fn render_setup_history_view(
    generated_root: &Path,
    observed_at: &str,
    history_summary: &HistorySummary,
    recent_setup_events: &[HistoryEvent],
) -> std::io::Result<Vec<PathBuf>> {
    let rel = Path::new("Systems/Setup History.md");
    let path = generated_root.join(rel);
    let content = setup_history_markdown(observed_at, history_summary, recent_setup_events);
    let mut session = GeneratedSession::open(generated_root).map_err(std::io::Error::from)?;
    let outcome = session
        .stage_file(
            rel,
            content.as_bytes(),
            "setup-history",
            "core",
            observed_at,
            true,
        )
        .map_err(std::io::Error::from)?;
    let conflicts = session.commit().map_err(std::io::Error::from)?;
    let mut generated = if outcome.is_managed() {
        vec![path]
    } else {
        Vec::new()
    };
    crate::generated_manifest::exclude_conflicted_paths(generated_root, &mut generated, &conflicts);
    Ok(generated)
}

fn setup_history_markdown(
    observed_at: &str,
    history_summary: &HistorySummary,
    recent_setup_events: &[HistoryEvent],
) -> String {
    let reconstructed = history_summary
        .observation_types
        .get("reconstructed")
        .copied()
        .unwrap_or(0);
    let first = history_summary.first_occurred_at.as_deref().unwrap_or("—");
    let last = history_summary.last_occurred_at.as_deref().unwrap_or("—");
    let count = |event_type: &str| {
        history_summary
            .event_types
            .get(event_type)
            .copied()
            .unwrap_or(0)
    };

    let mut lines = vec![
        "# 🧾 Setup History".to_owned(),
        String::new(),
        "[[Generated/Daily/Today|Today]] · [[Generated/Systems/Kubuntu Workstation|Workstation]] · [[Generated/Systems/System Provenance|System Provenance]]".to_owned(),
        String::new(),
        "> [!summary] Recorded history".to_owned(),
        format!("> Reconstructed events: **{reconstructed}**"),
        format!("> Earliest recorded event: `{first}`"),
        format!("> Latest recorded event: `{last}`"),
        String::new(),
        "## Package history".to_owned(),
        String::new(),
        format!("- Installed: **{}**", count("software_installed")),
        format!("- Upgraded: **{}**", count("software_upgraded")),
        format!("- Removed: **{}**", count("software_removed")),
        format!("- Purged: **{}**", count("software_purged")),
        String::new(),
        "## Recent package activity".to_owned(),
        String::new(),
    ];

    let setup_events = recent_setup_events
        .iter()
        .filter(|event| is_setup_event(&event.event_type))
        .take(20)
        .collect::<Vec<_>>();
    if setup_events.is_empty() {
        lines.push("- No package-history events are currently available.".to_owned());
    } else {
        for event in setup_events {
            lines.push(setup_event_summary(event));
        }
    }

    lines.extend([
        String::new(),
        format!("Last generated: `{observed_at}`"),
        String::new(),
        "> This page is generated from StateMemory's existing event database; it does not add a new observation source.".to_owned(),
        String::new(),
    ]);
    lines.join("\n")
}

fn is_setup_event(event_type: &str) -> bool {
    matches!(
        event_type,
        "software_installed" | "software_upgraded" | "software_removed" | "software_purged"
    )
}

fn setup_event_summary(event: &HistoryEvent) -> String {
    let label = match event.event_type.as_str() {
        "software_installed" => "Installed",
        "software_upgraded" => "Upgraded",
        "software_removed" => "Removed",
        "software_purged" => "Purged",
        _ => "Package event",
    };
    let stamp = DateTime::<FixedOffset>::parse_from_rfc3339(&event.occurred_at)
        .map(|stamp| stamp.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|_| event.occurred_at.clone());
    let subject = if event.subject.is_empty() {
        "unknown"
    } else {
        &event.subject
    };
    format!("- `{stamp}` **{label}** — {subject}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tempfile::tempdir;

    fn event(id: i64, event_type: &str, subject: &str) -> HistoryEvent {
        HistoryEvent {
            id,
            occurred_at: format!("2026-09-20T1{id}:05:00-04:00"),
            recorded_at: format!("2026-09-20T1{id}:05:00-04:00"),
            event_type: event_type.to_owned(),
            category: "software".to_owned(),
            subject: subject.to_owned(),
            source: "apt-history".to_owned(),
            observation_type: "reconstructed".to_owned(),
            confidence: "reconstructed".to_owned(),
            before_state: None,
            after_state: None,
            details: None,
            attribution: crate::attribution::Attribution::default(),
        }
    }

    #[test]
    fn renders_setup_history_counts_and_recent_activity() {
        let root = tempdir().unwrap();
        let events = vec![
            event(1, "software_upgraded", "openssl"),
            event(2, "software_installed", "curl"),
        ];
        let summary = HistorySummary {
            total: 2,
            first_occurred_at: Some(events[0].occurred_at.clone()),
            last_occurred_at: Some(events[1].occurred_at.clone()),
            observation_types: BTreeMap::from([("reconstructed".to_owned(), 2)]),
            categories: BTreeMap::new(),
            event_types: BTreeMap::from([
                ("software_installed".to_owned(), 1),
                ("software_upgraded".to_owned(), 1),
            ]),
        };

        render_setup_history_view(root.path(), "2026-09-20T20:30:00-04:00", &summary, &events)
            .unwrap();

        let text = fs::read_to_string(root.path().join("Systems/Setup History.md")).unwrap();
        assert!(text.contains("Reconstructed events: **2**"));
        assert!(text.contains("- Installed: **1**"));
        assert!(text.contains("- Upgraded: **1**"));
        assert!(text.contains("**Upgraded** — openssl"));
        assert!(text.contains("**Installed** — curl"));
    }
}
