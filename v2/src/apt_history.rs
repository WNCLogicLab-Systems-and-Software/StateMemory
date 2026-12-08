use serde_json::{json, Value};
use std::collections::BTreeMap;

const ACTIONS: &[(&str, &str)] = &[
    ("Install", "software_installed"),
    ("Upgrade", "software_upgraded"),
    ("Remove", "software_removed"),
    ("Purge", "software_purged"),
];

pub fn parse_apt_history(log_text: &str, utc_offset: &str) -> Vec<Value> {
    let mut events = Vec::new();

    for transaction in parse_transactions(log_text) {
        let Some(start_date) = transaction.get("Start-Date") else {
            continue;
        };
        let Some(occurred_at) = normalize_timestamp(start_date, utc_offset) else {
            continue;
        };
        let commandline = transaction.get("Commandline").cloned().unwrap_or_default();

        for (action_name, event_type) in ACTIONS {
            let Some(action_value) = transaction.get(*action_name) else {
                continue;
            };

            for entry in split_package_entries(action_value) {
                let Some(package) = parse_package_entry(&entry) else {
                    continue;
                };
                let (before_state, after_state) =
                    states_for_action(action_name, &package.architecture, &package.states);

                events.push(json!({
                    "occurred_at": occurred_at,
                    "event_type": event_type,
                    "category": "software",
                    "subject": package.name,
                    "source": "apt-history",
                    "observation_type": "reconstructed",
                    "confidence": "high",
                    "before_state": before_state,
                    "after_state": after_state,
                    "details": {"commandline": commandline},
                }));
            }
        }
    }

    events
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PackageEntry {
    name: String,
    architecture: String,
    states: Vec<String>,
}

fn parse_transactions(log_text: &str) -> Vec<BTreeMap<String, String>> {
    let mut transactions = Vec::new();
    let mut current = BTreeMap::new();

    for line in log_text.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                transactions.push(std::mem::take(&mut current));
            }
            continue;
        }

        let Some((key, value)) = line.split_once(": ") else {
            continue;
        };
        current.insert(key.to_owned(), value.to_owned());
    }

    if !current.is_empty() {
        transactions.push(current);
    }
    transactions
}

fn split_package_entries(value: &str) -> Vec<String> {
    let mut entries = Vec::new();
    let mut start = 0;
    let mut depth = 0_i32;

    for (index, character) in value.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            ',' if depth == 0 => {
                let entry = value[start..index].trim();
                if !entry.is_empty() {
                    entries.push(entry.to_owned());
                }
                start = index + character.len_utf8();
            }
            _ => {}
        }
    }

    let final_entry = value[start..].trim();
    if !final_entry.is_empty() {
        entries.push(final_entry.to_owned());
    }
    entries
}

fn parse_package_entry(entry: &str) -> Option<PackageEntry> {
    let entry = entry.trim();
    let open = entry.find(" (")?;
    if !entry.ends_with(')') {
        return None;
    }

    let identity = &entry[..open];
    let states_text = &entry[open + 2..entry.len() - 1];
    let (name, architecture) = identity.rsplit_once(':')?;
    if name.is_empty() || architecture.is_empty() || architecture.chars().any(char::is_whitespace) {
        return None;
    }

    Some(PackageEntry {
        name: name.to_owned(),
        architecture: architecture.to_owned(),
        states: states_text
            .split(',')
            .map(str::trim)
            .map(ToOwned::to_owned)
            .collect(),
    })
}

fn states_for_action(
    action_name: &str,
    architecture: &str,
    states: &[String],
) -> (Option<Value>, Option<Value>) {
    if states.is_empty() {
        return (None, None);
    }

    match action_name {
        "Install" => (
            None,
            Some(json!({
                "architecture": architecture,
                "version": states[0],
            })),
        ),
        "Upgrade" if states.len() >= 2 => (
            Some(json!({
                "architecture": architecture,
                "version": states[0],
            })),
            Some(json!({
                "architecture": architecture,
                "version": states[1],
            })),
        ),
        "Remove" | "Purge" => (
            Some(json!({
                "architecture": architecture,
                "version": states[0],
            })),
            None,
        ),
        _ => (None, None),
    }
}

fn normalize_timestamp(value: &str, utc_offset: &str) -> Option<String> {
    let mut parts = value.split_whitespace();
    let date = parts.next()?;
    let time = parts.next()?;
    Some(format!("{date}T{time}{utc_offset}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_install_transaction() {
        let log_text = "Start-Date: 2026-08-18  18:33:00\n\
Commandline: apt install /home/tester/Downloads/obsidian_1.13.7_amd64.deb\n\
Requested-By: tester (1000)\n\
Install: obsidian:amd64 (1.13.7)\n\
End-Date: 2026-08-18  18:33:04\n";

        let events = parse_apt_history(log_text, "-04:00");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["occurred_at"], "2026-08-18T18:33:00-04:00");
        assert_eq!(events[0]["event_type"], "software_installed");
        assert_eq!(events[0]["subject"], "obsidian");
        assert!(events[0]["before_state"].is_null());
        assert_eq!(events[0]["after_state"]["version"], "1.13.7");
    }

    #[test]
    fn parses_upgrade_one_event_per_package() {
        let log_text = "Start-Date: 2026-08-18  12:00:00\n\
Commandline: apt upgrade\n\
Upgrade: alpha:amd64 (1.0, 1.1), beta:all (2.0, 2.1)\n\
End-Date: 2026-08-18  12:00:05\n";

        let events = parse_apt_history(log_text, "-04:00");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["subject"], "alpha");
        assert_eq!(events[0]["before_state"]["version"], "1.0");
        assert_eq!(events[0]["after_state"]["version"], "1.1");
        assert_eq!(events[1]["subject"], "beta");
    }

    #[test]
    fn parses_remove_purge_and_ignores_automatic_install_marker() {
        let log_text = "Start-Date: 2026-08-18  13:00:00\n\
Commandline: apt remove alpha\n\
Remove: alpha:amd64 (1.1)\n\
End-Date: 2026-08-18  13:00:02\n\n\
Start-Date: 2026-08-18  14:00:00\n\
Commandline: apt purge beta\n\
Purge: beta:all (2.1)\n\
End-Date: 2026-08-18  14:00:02\n\n\
Start-Date: 2026-08-18  15:00:00\n\
Commandline: apt install gamma\n\
Install: gamma:amd64 (1.2.3, automatic)\n\
End-Date: 2026-08-18  15:00:01\n";

        let events = parse_apt_history(log_text, "-04:00");
        assert_eq!(events.len(), 3);
        assert_eq!(events[0]["event_type"], "software_removed");
        assert!(events[0]["after_state"].is_null());
        assert_eq!(events[1]["event_type"], "software_purged");
        assert_eq!(events[2]["after_state"]["version"], "1.2.3");
    }
}
