//! Opt-in, deterministic, terminal-safe human-readable text rendering for admitted CLI outputs.
//! Renders strictly from already-admitted `Value` payloads without modifying SQLite or JSON.

use serde_json::Value;
use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputFormat {
    #[default]
    Json,
    Text,
}

impl OutputFormat {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "json" => Ok(Self::Json),
            "text" => Ok(Self::Text),
            "" => Err("--format requires a non-empty value ('json' or 'text')".to_owned()),
            other => Err(format!(
                "unsupported --format value '{other}'; expected 'json' or 'text'"
            )),
        }
    }
}

/// Escape ASCII C0, DEL, C1 controls, Unicode bidi overrides/isolates, and line/paragraph
/// separators so untrusted metadata cannot forge ANSI/OSC sequences or Markdown headings.
pub fn sanitize_terminal_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let code = ch as u32;
        if code <= 0x1F || code == 0x7F {
            let _ = write!(out, "\\x{:02x}", code);
        } else if (0x0080..=0x009F).contains(&code)
            || matches!(
                code,
                0x061C
                    | 0x200E
                    | 0x200F
                    | 0x2028
                    | 0x2029
                    | 0x202A..=0x202E
                    | 0x2066..=0x2069
            )
        {
            let _ = write!(out, "\\u{{{:04x}}}", code);
        } else {
            out.push(ch);
        }
    }
    out
}

fn s_str(value: &Value, pointer: &str, fallback: &str) -> String {
    match value.pointer(pointer) {
        Some(Value::String(text)) => sanitize_terminal_text(text),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(num)) => num.to_string(),
        Some(Value::Null) | None => fallback.to_owned(),
        Some(other) => sanitize_terminal_text(&other.to_string()),
    }
}

fn render_scalar(value: &Value) -> String {
    match value {
        Value::Null => "none".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(num) => num.to_string(),
        Value::String(text) => sanitize_terminal_text(text),
        Value::Array(items) => {
            if items.is_empty() {
                "[]".to_owned()
            } else {
                let parts: Vec<String> = items.iter().map(render_scalar).collect();
                parts.join(", ")
            }
        }
        Value::Object(_) => sanitize_terminal_text(&value.to_string()),
    }
}

fn append_coverage_limitations(out: &mut String, heading: &str, items: &[Value]) {
    let _ = writeln!(out, "{heading}:");
    if items.is_empty() {
        out.push_str("  - none recorded\n");
        return;
    }
    for item in items {
        let stream = s_str(item, "/stream", &s_str(item, "/namespace", "unknown"));
        let id = s_str(item, "/collector_id", &s_str(item, "/profile", "unknown"));
        let status = s_str(
            item,
            "/coverage_status",
            &s_str(item, "/access_status", &s_str(item, "/status", "unknown")),
        );
        let reason = s_str(item, "/reason_code", "none");
        let observed = s_str(
            item,
            "/observed_at",
            &s_str(item, "/last_success_at", "none"),
        );
        let _ = writeln!(
            out,
            "  - [{stream}] {id}: status={status}, reason={reason}, observed_at={observed}"
        );
    }
}

fn render_project_diagnose(value: &Value) -> String {
    let mut out = String::new();
    let project = s_str(value, "/project", "unknown");
    let ckpt_status = s_str(value, "/checkpoint_status", "unknown");
    let diag = value.pointer("/diagnostic").filter(|v| !v.is_null());
    let hist_comp = value
        .pointer("/comparison_performed")
        .and_then(Value::as_bool)
        .or_else(|| {
            value
                .pointer("/historical_comparison_performed")
                .and_then(Value::as_bool)
        })
        .unwrap_or(diag.is_some());
    let comparison_partial = diag
        .and_then(|d| d.pointer("/diff/comparison_qualification"))
        .and_then(Value::as_object)
        .is_some_and(|q| q.values().any(|v| v != true));
    let causation = diag
        .and_then(|d| d.get("causation"))
        .and_then(Value::as_str)
        .map(sanitize_terminal_text)
        .unwrap_or_else(|| s_str(value, "/current_evidence/causation", "not-inferred"));

    let _ = writeln!(out, "# StateMemory Project Diagnosis: {project}");
    let _ = writeln!(
        out,
        "Authority: {}",
        s_str(value, "/authority", "observation-only")
    );
    let _ = writeln!(out, "Project: {project}");
    let _ = writeln!(out, "Checkpoint status: {ckpt_status}");
    if hist_comp {
        out.push_str("Historical comparison performed: yes\n");
        if comparison_partial {
            out.push_str("Comparison is partial; missing or unqualified inputs remain unknown.\n");
        }
    } else {
        let _ = writeln!(
            out,
            "Historical comparison performed: no (no historical comparison available; checkpoint_status: {ckpt_status})"
        );
    }
    let _ = writeln!(out, "Chronological evidence only; causation: {causation}");

    if let Some(ckpt) = diag
        .and_then(|d| d.get("checkpoint"))
        .or_else(|| value.pointer("/checkpoint"))
        .filter(|v| !v.is_null())
    {
        let cp_id = s_str(ckpt, "/checkpoint_id", "unknown");
        let cp_at = s_str(ckpt, "/observed_at", "unknown");
        let cp_src = s_str(ckpt, "/success_source", "unknown");
        let _ = writeln!(
            out,
            "Known-good checkpoint: {cp_id} at {cp_at} (source={cp_src})"
        );
    }
    if let Some(failure) = diag
        .and_then(|d| d.get("first_observed_failure_or_degradation"))
        .or_else(|| value.pointer("/latest_outcome"))
        .filter(|v| !v.is_null())
    {
        let _ = writeln!(
            out,
            "First failure/degradation: kind={} event_id={} status={} at {} (source={})",
            s_str(failure, "/kind", "unknown"),
            s_str(failure, "/event_id", &s_str(failure, "/outcome_id", "?")),
            s_str(failure, "/status", &s_str(failure, "/relation", "failed")),
            s_str(
                failure,
                "/occurred_at",
                &s_str(failure, "/observed_at", "unknown")
            ),
            s_str(
                failure,
                "/source_label",
                &s_str(failure, "/source", "unknown")
            ),
        );
    }
    if let Some(diff) = diag.and_then(|d| d.get("diff")).filter(|v| !v.is_null()) {
        let _ = writeln!(out, "Diff since checkpoint: {}", render_scalar(diff));
    }

    out.push_str("\nCurrent Evidence:\n");
    if let Some(curr) = value.pointer("/current_evidence").filter(|v| !v.is_null()) {
        let _ = writeln!(out, "  status: {}", s_str(curr, "/status", "unknown"));
        if let Some(records) = curr.pointer("/records").and_then(Value::as_array) {
            if records.is_empty() {
                out.push_str("  - no current evidence records\n");
            } else {
                for rec in records {
                    let st = s_str(rec, "/state_type", "unknown");
                    let subj = s_str(rec, "/subject", "unknown");
                    let obs = s_str(rec, "/observed_at", "unknown");
                    let state_str = render_scalar(rec.pointer("/state").unwrap_or(&Value::Null));
                    let _ = writeln!(out, "  - [{st}] {subj} @ {obs}: {state_str}");
                }
            }
        }
        if let Some(lims) = curr
            .pointer("/coverage_limitations")
            .and_then(Value::as_array)
        {
            let heading = if diag.is_some() {
                "Current Evidence Coverage"
            } else {
                "Coverage & Retained Evidence"
            };
            append_coverage_limitations(&mut out, heading, lims);
        }
    } else {
        out.push_str("  - current_evidence unavailable\n");
    }

    if let Some(lims) = diag
        .and_then(|d| d.get("coverage_limitations"))
        .or_else(|| value.pointer("/coverage_limitations"))
        .and_then(Value::as_array)
    {
        out.push('\n');
        append_coverage_limitations(&mut out, "Coverage & Retained Evidence", lims);
    }

    out.push_str("\nTimeline & Correlated Events (causation: not-inferred):\n");
    if let Some(events) = diag
        .and_then(|d| d.get("candidate_changes"))
        .or_else(|| value.pointer("/timeline"))
        .or_else(|| value.pointer("/changes"))
        .and_then(Value::as_array)
    {
        if events.is_empty() {
            out.push_str("  - none\n");
        } else {
            for ev in events {
                let id = s_str(ev, "/event_id", "?");
                let ts = s_str(ev, "/occurred_at", "unknown");
                let stream = s_str(ev, "/source_stream", "?");
                let etype = s_str(ev, "/event_type", "unknown");
                let subj = s_str(ev, "/subject", "unknown");
                let rel = s_str(ev, "/relevance", "unknown");
                let _ = writeln!(out, "  - [{stream}#{id}] {ts} | {etype} | {subj} | {rel}");
            }
        }
    } else {
        out.push_str("  - none\n");
    }

    out.push_str("\nSuggested Next Inspections:\n");
    let _ = writeln!(
        out,
        "  - Run: statememoryd history --events --project {project} --include-global-context --format text"
    );
    let _ = writeln!(
        out,
        "  - Run: statememoryd v2-history --events --project {project} --include-global-context --format text"
    );
    let _ = writeln!(out, "  - Run: statememoryd status --coverage --format text");
    out
}

fn render_project_incidents(value: &Value) -> String {
    let mut out = String::new();
    let project = s_str(value, "/project_id", &s_str(value, "/project", "unknown"));
    let causation = s_str(value, "/causation", "not-inferred");
    let _ = writeln!(out, "# StateMemory Project Incidents: {project}");
    let _ = writeln!(out, "Chronological evidence only; causation: {causation}");
    if let Some(incidents) = value.pointer("/incidents").and_then(Value::as_array) {
        if incidents.is_empty() {
            out.push_str("  - no incidents recorded\n");
        } else {
            for inc in incidents {
                let id = s_str(inc, "/incident_id", "unknown");
                let state = s_str(inc, "/state", &s_str(inc, "/status", "unknown"));
                let anchor_cp = s_str(inc, "/anchor/checkpoint_id", "unknown");
                let failure_at = s_str(
                    inc,
                    "/failure/observed_at",
                    &s_str(inc, "/started_at", "unknown"),
                );
                let failure_kind = s_str(inc, "/failure/kind", "unknown");
                let failure_status = s_str(inc, "/failure/status", "unknown");
                let failure_src = s_str(inc, "/failure/source_label", "unknown");
                let recovery_cp = s_str(
                    inc,
                    "/recovery/checkpoint_id",
                    &s_str(inc, "/resolved_at", "unresolved"),
                );
                let _ = writeln!(
                    out,
                    "  - {id}: state={state}, anchor={anchor_cp}, failure=({failure_kind}/{failure_status} at {failure_at}, source={failure_src}), recovery={recovery_cp}"
                );
            }
        }
    } else {
        out.push_str("  - no incidents field\n");
    }
    out.push_str("\nSuggested Next Inspections:\n");
    let _ = writeln!(
        out,
        "  - Run: statememoryd project-diagnose --project {project} --format text"
    );
    let _ = writeln!(
        out,
        "  - Run: statememoryd v2-history --events --project {project} --include-global-context --format text"
    );
    out
}

fn render_doctor(value: &Value) -> String {
    let mut out = String::new();
    out.push_str("# StateMemory Doctor\n");
    let _ = writeln!(out, "status: {}", s_str(value, "/status", "unknown"));
    let _ = writeln!(
        out,
        "access_mode: {} (role: administrative; diagnosis commands are project-diagnose / project-incidents)",
        s_str(value, "/access_mode", "administrative")
    );
    let _ = writeln!(
        out,
        "metadata_scope: {}",
        s_str(value, "/metadata_scope", "whole-database")
    );
    if let Some(db) = value.pointer("/database_path") {
        let _ = writeln!(out, "database_path: {}", render_scalar(db));
    }
    if let Some(checks) = value.pointer("/checks").and_then(Value::as_array) {
        out.push_str("Checks:\n");
        for item in checks {
            let name = s_str(item, "/name", "unknown");
            let status = s_str(item, "/status", "unknown");
            let details = s_str(item, "/details", "");
            let _ = writeln!(out, "  - {name}: {status} ({details})");
        }
    }
    if let Some(obs_cov) = value
        .pointer("/observation_coverage")
        .filter(|v| !v.is_null())
    {
        let _ = writeln!(
            out,
            "\nobservation_coverage status: {}",
            s_str(obs_cov, "/status", "unknown")
        );
        if let Some(lims) = obs_cov.pointer("/limitations").and_then(Value::as_array) {
            append_coverage_limitations(&mut out, "Coverage & Retained Evidence", lims);
        }
    } else if let Some(cov) = value.pointer("/coverage").and_then(Value::as_array) {
        append_coverage_limitations(&mut out, "Coverage & Retained Evidence", cov);
    }
    out.push_str("\nSuggested Next Inspections:\n");
    out.push_str("  - Run: statememoryd status --coverage --format text\n");
    out.push_str("  - Run: statememoryd computer-map --limit 25 --format text\n");
    out
}

fn render_status(value: &Value) -> String {
    let mut out = String::new();
    out.push_str("# StateMemory Status\n");
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            if k == "collector_coverage"
                || k == "v2_collector_coverage"
                || k == "coverage"
                || k == "observation_coverage"
            {
                continue;
            }
            let _ = writeln!(out, "{}: {}", sanitize_terminal_text(k), render_scalar(v));
        }
    }
    if let Some(cov_obj) = value.get("coverage").and_then(Value::as_object) {
        out.push_str("\ncoverage:\n");
        for (k, v) in cov_obj {
            let _ = writeln!(
                out,
                "  - {}: {}",
                sanitize_terminal_text(k),
                render_scalar(v)
            );
        }
    }
    if let Some(obs_cov) = value
        .pointer("/observation_coverage")
        .filter(|v| !v.is_null())
    {
        let _ = writeln!(
            out,
            "\nobservation_coverage status: {}",
            s_str(obs_cov, "/status", "unknown")
        );
        if let Some(lims) = obs_cov.pointer("/limitations").and_then(Value::as_array) {
            append_coverage_limitations(&mut out, "Coverage & Retained Evidence", lims);
        }
    }
    for key in ["coverage", "collector_coverage", "v2_collector_coverage"] {
        if let Some(arr) = value.get(key).and_then(Value::as_array) {
            let _ = writeln!(out, "\n{}:", sanitize_terminal_text(key));
            if arr.is_empty() {
                out.push_str("  - none\n");
            } else {
                for item in arr {
                    let id = s_str(item, "/collector_id", "unknown");
                    let st = s_str(item, "/coverage_status", "unknown");
                    let reason = s_str(item, "/reason_code", "none");
                    let obs = s_str(
                        item,
                        "/observed_at",
                        &s_str(item, "/last_success_at", "none"),
                    );
                    let _ = writeln!(
                        out,
                        "  - {id}: status={st}, reason={reason}, observed_at={obs}"
                    );
                }
            }
        }
    }
    out
}

fn append_computer_map_body(out: &mut String, value: &Value) {
    let _ = writeln!(
        out,
        "protocol: {} (schema_version={}, authority={})",
        s_str(value, "/protocol", "unknown"),
        s_str(value, "/schema_version", "1"),
        s_str(value, "/authority", "observation-only"),
    );
    if let Some(bounds) = value.pointer("/bounds").and_then(Value::as_object) {
        let truncated = bounds
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let limit = bounds
            .get("limit")
            .and_then(Value::as_u64)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "none".to_owned());
        let domains = bounds
            .get("domains")
            .map(render_scalar)
            .unwrap_or_else(|| "all".to_owned());
        let _ = writeln!(
            out,
            "bounds: domains={domains}, limit={limit}, truncated={truncated}"
        );
    }
    if let Some(domains) = value.pointer("/domains").and_then(Value::as_object) {
        if domains.is_empty() {
            out.push_str("Domains: none visible or selected\n");
            return;
        }
        for (domain_name, domain_val) in domains {
            let cov_status = s_str(domain_val, "/coverage_status", "unknown");
            let implemented = domain_val
                .pointer("/implemented")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let reason = s_str(domain_val, "/reason_code", "none");
            let _ = writeln!(
                out,
                "\nDomain: {} (status={cov_status}, implemented={implemented}, reason={reason})",
                sanitize_terminal_text(domain_name)
            );
            if let Some(collections) = domain_val
                .pointer("/collections")
                .and_then(Value::as_object)
            {
                if collections.is_empty() {
                    out.push_str("  collections: none\n");
                } else {
                    for (col_name, items) in collections {
                        let arr = items.as_array().map(Vec::as_slice).unwrap_or(&[]);
                        let _ = writeln!(
                            out,
                            "  - {} ({} items):",
                            sanitize_terminal_text(col_name),
                            arr.len()
                        );
                        for item in arr {
                            let subj = s_str(item, "/subject", "-");
                            let obs = s_str(item, "/observed_at", "-");
                            let partial = item
                                .get("partial")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let rel_trunc = item
                                .get("relationships_truncated")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let summary = render_scalar(item.get("state").unwrap_or(item));
                            let mut flags = String::new();
                            if partial {
                                flags.push_str(" [partial]");
                            }
                            if rel_trunc {
                                flags.push_str(" [relationships_truncated]");
                            }
                            let _ = writeln!(out, "      * {subj} @ {obs}{flags}: {summary}");
                        }
                    }
                }
            }
        }
    }
}

fn render_computer_map(value: &Value) -> String {
    let mut out = String::from("# StateMemory Computer Map\n");
    append_computer_map_body(&mut out, value);
    out
}

fn render_inventory(value: &Value) -> String {
    let mut out = String::from("# StateMemory Inventory\n");
    let _ = writeln!(
        out,
        "authority: {}",
        s_str(value, "/authority", "observation-only")
    );
    let _ = writeln!(
        out,
        "generated_at: {}",
        s_str(value, "/generated_at", "unknown")
    );
    if let Some(inv) = value.get("inventory") {
        out.push('\n');
        append_computer_map_body(&mut out, inv);
    }
    out
}

fn render_project_checkpoint(value: &Value) -> String {
    let mut out = String::new();
    let project = s_str(
        value,
        "/project",
        &s_str(value, "/checkpoint/project_id", "unknown"),
    );
    let _ = writeln!(out, "# StateMemory Project Checkpoints: {project}");
    if let Some(list) = value.get("checkpoints").and_then(Value::as_array) {
        let _ = writeln!(out, "Total checkpoints: {}", list.len());
        if list.is_empty() {
            out.push_str("  - none recorded\n");
        } else {
            for cp in list {
                let id = s_str(cp, "/checkpoint_id", "unknown");
                let at = s_str(cp, "/observed_at", "unknown");
                let src = s_str(cp, "/success_source", "unknown");
                let _ = writeln!(out, "  - {id} @ {at} (source={src})");
            }
        }
    } else if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            let _ = writeln!(out, "{}: {}", sanitize_terminal_text(k), render_scalar(v));
        }
    }
    out
}

fn render_history(command: &str, value: &Value) -> String {
    let mut out = String::new();
    let mode = value
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("summary");
    if mode == "events" {
        let stream = s_str(value, "/stream", "unknown");
        let causation = s_str(value, "/causation", "not-inferred");
        let returned = s_str(value, "/returned_count", "0");
        let limit = s_str(value, "/limit", "50");
        let truncated = s_str(value, "/truncated", "false");
        let project = s_str(value, "/project", "all");
        let _ = writeln!(out, "# StateMemory Timeline ({command}, stream={stream})");
        let _ = writeln!(
            out,
            "mode: events | project: {project} | returned: {returned} / limit: {limit} | truncated: {truncated}"
        );
        let _ = writeln!(out, "Chronological evidence only; causation: {causation}");
        if let Some(events) = value.get("events").and_then(Value::as_array) {
            if events.is_empty() {
                out.push_str("  - no matching events\n");
            } else {
                for ev in events {
                    let id = s_str(ev, "/event_id", "?");
                    let ts = s_str(ev, "/occurred_at", "unknown");
                    let etype = s_str(ev, "/event_type", "unknown");
                    let cat = s_str(ev, "/category", "unknown");
                    let subj = s_str(ev, "/subject", "unknown");
                    let src = s_str(ev, "/source", "unknown");
                    let scope = s_str(ev, "/context_scope", "unknown");
                    let prof = s_str(ev, "/attribution_profile", "unknown");
                    let extra = if let Some(fields) =
                        ev.get("changed_fields").and_then(Value::as_array)
                    {
                        if fields.is_empty() {
                            String::new()
                        } else {
                            let joined: Vec<String> = fields.iter().map(render_scalar).collect();
                            format!(" | changed_fields=[{}]", joined.join(", "))
                        }
                    } else if let Some(obs) = ev.get("observation_type") {
                        format!(" | observation={}", render_scalar(obs))
                    } else {
                        String::new()
                    };
                    let _ = writeln!(
                        out,
                        "  - [#{id}] {ts} | {etype} | {cat} | {subj} | scope={scope} | profile={prof} | source={src}{extra}"
                    );
                }
            }
        }
    } else {
        let _ = writeln!(out, "# StateMemory History Summary ({command})");
        if let Some(obj) = value.as_object() {
            for (k, v) in obj {
                let _ = writeln!(out, "{}: {}", sanitize_terminal_text(k), render_scalar(v));
            }
        }
    }
    out
}

fn render_install_lifecycle(command: &str, value: &Value) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# StateMemory {}", sanitize_terminal_text(command));
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            let safe_k = sanitize_terminal_text(k);
            match v {
                Value::Array(items) if !items.is_empty() && items.iter().all(|i| i.is_object()) => {
                    let _ = writeln!(out, "{safe_k}:");
                    for item in items {
                        if let Some(map) = item.as_object() {
                            let summary = map
                                .iter()
                                .map(|(ik, iv)| {
                                    format!("{}={}", sanitize_terminal_text(ik), render_scalar(iv))
                                })
                                .collect::<Vec<_>>()
                                .join(" ");
                            let _ = writeln!(out, "  - {summary}");
                        }
                    }
                }
                Value::Array(items) => {
                    let _ = writeln!(out, "{safe_k}:");
                    for item in items {
                        let _ = writeln!(out, "  - {}", render_scalar(item));
                    }
                }
                Value::Object(map) => {
                    let _ = writeln!(out, "{safe_k}:");
                    for (sub_k, sub_v) in map {
                        let _ = writeln!(
                            out,
                            "  {}: {}",
                            sanitize_terminal_text(sub_k),
                            render_scalar(sub_v)
                        );
                    }
                }
                _ => {
                    let _ = writeln!(out, "{safe_k}: {}", render_scalar(v));
                }
            }
        }
    } else {
        let _ = writeln!(out, "{}", render_scalar(value));
    }
    out
}

pub fn render_command_text(command: &str, value: &Value) -> String {
    match command {
        "project-diagnose" => render_project_diagnose(value),
        "project-incidents" => render_project_incidents(value),
        "doctor" => render_doctor(value),
        "status" => render_status(value),
        "computer-map" => render_computer_map(value),
        "inventory" => render_inventory(value),
        "project-checkpoint" => render_project_checkpoint(value),
        "history" | "v2-history" => render_history(command, value),
        "preflight" | "privacy" | "install" | "setup" | "service" | "rollback" | "uninstall" => {
            render_install_lifecycle(command, value)
        }
        _ => sanitize_terminal_text(&value.to_string()),
    }
}
