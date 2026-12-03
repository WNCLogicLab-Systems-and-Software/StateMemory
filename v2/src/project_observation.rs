//! Project-only reconciliation. Existing JSON/SQLite contracts; no schema change.
use crate::collectors::project::{git_observation_complete, merge_last_known_good_git};
use crate::observation::ObservationResult;
use crate::storage::{put_observed_state_conn, record_event_conn, NewEvent, StorageError};
use rusqlite::{OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

fn comparable(mut project: Value) -> Value {
    if let Some(git) = project.get_mut("git").and_then(Value::as_object_mut) {
        for key in [
            "probe_status",
            "probe_error",
            "probe_results",
            "last_known_good_preserved",
        ] {
            git.remove(key);
        }
    }
    if let Some(rel) = project
        .get_mut("git")
        .and_then(|g| g.get_mut("relationships"))
        .and_then(Value::as_object_mut)
    {
        rel.remove("identity_status");
        if let Some(upstream) = rel.get_mut("upstream").and_then(Value::as_object_mut) {
            for field in ["probe_status", "comparison_status", "retained"] {
                upstream.remove(field);
            }
        }
    }
    project
}

pub(crate) fn record_project_observation(
    database: &Path,
    subject: &str,
    state: &Value,
    at: &str,
    source: &str,
) -> Result<ObservationResult, StorageError> {
    let mut connection = crate::storage::open_database_read_write(database)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Filter by authoritative attribution before decoding or importing a predecessor.
    let previous: Option<(String, String)> = tx.query_row(
        "SELECT observed_at, state_json FROM observed_states WHERE state_type='project' AND subject=? AND attribution_profile='developer' AND attribution_status='resolved'",
        [subject], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
    let previous = previous
        .map(|(time, text)| serde_json::from_str::<Value>(&text).map(|state| (time, state)))
        .transpose()?;
    let mut current = state.clone();
    if let Some((_, previous)) = &previous {
        merge_last_known_good_git(&mut current, previous);
    }
    let mut current_comparison = comparable(current.clone());
    let mut previous_comparison = previous
        .as_ref()
        .map(|(_, state)| comparable(state.clone()));
    if let Some(before) = previous_comparison.as_mut() {
        // Unavailable relationship attempts cannot establish a semantic change.
        // This affects event comparison only, never imports prior evidence.
        if (current["git"]["relationships"].is_null() && current["git"]["is_repo"] == true)
            || current["git"]["relationships"]["identity_status"] == "unavailable"
            || previous
                .as_ref()
                .is_some_and(|(_, p)| p["git"]["relationships"]["identity_status"] == "unavailable")
        {
            for value in [&mut current_comparison, before] {
                if let Some(git) = value["git"].as_object_mut() {
                    git.remove("relationships");
                }
            }
        } else if current["git"]["relationships"]["upstream"]["status"] == "unavailable"
            || previous.as_ref().is_some_and(|(_, p)| {
                p["git"]["relationships"]["upstream"]["status"] == "unavailable"
            })
        {
            for value in [&mut current_comparison, before] {
                if let Some(rel) = value["git"]["relationships"].as_object_mut() {
                    rel.remove("upstream");
                }
            }
        }
    }
    let changed = previous_comparison != Some(current_comparison);
    let event_id = if changed {
        let before = previous.as_ref().map(|(_, state)| state);
        let comparison = comparable(current.clone());
        let previous_comparison = before.map(|state| comparable(state.clone()));
        let fields = comparison
            .as_object()
            .map(|object| {
                object
                    .keys()
                    .filter(|key| {
                        previous_comparison
                            .as_ref()
                            .and_then(|value| value.get(*key))
                            != comparison.get(*key)
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Some(record_event_conn(
            &tx,
            NewEvent {
                occurred_at: at,
                recorded_at: at,
                event_type: if before.is_some() {
                    "project_state_changed"
                } else {
                    "project_discovered"
                },
                category: "project",
                subject,
                source,
                observation_type: "observed",
                confidence: "direct",
                before_state: before,
                after_state: Some(&current),
                details: Some(&json!({"changed_fields":fields})),
                event_key: None,
            },
        )?)
    } else {
        None
    };
    // One existing envelope clock cannot describe individual fields. Keep its
    // conservative previous time whenever any Git source is unverified; genuine
    // successful changes still get events at the attempt time above.
    let verification_time = if git_observation_complete(&current) {
        at
    } else {
        previous
            .as_ref()
            .map(|(time, _)| time.as_str())
            .unwrap_or(at)
    };
    put_observed_state_conn(&tx, "project", subject, verification_time, &current)?;
    tx.commit()?;
    Ok(ObservationResult { changed, event_id })
}

pub(crate) fn reconcile_project_removals(
    database: &Path,
    subjects: &HashSet<String>,
    complete: bool,
    at: &str,
    source: &str,
) -> Result<Vec<ObservationResult>, StorageError> {
    if !complete {
        return Ok(Vec::new());
    }
    let mut connection = crate::storage::open_database_read_write(database)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let records = {
        let mut statement = tx.prepare("SELECT subject,state_json FROM observed_states WHERE state_type='project' AND attribution_profile='developer' AND attribution_status='resolved' ORDER BY subject")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let mut outcomes = Vec::new();
    for (subject, text) in records {
        if subjects.contains(&subject) {
            continue;
        }
        let state: Value = serde_json::from_str(&text)?;
        let event_id = record_event_conn(
            &tx,
            NewEvent {
                occurred_at: at,
                recorded_at: at,
                event_type: "project_removed",
                category: "project",
                subject: &subject,
                source,
                observation_type: "observed",
                confidence: "direct",
                before_state: Some(&state),
                after_state: None,
                details: Some(&json!({"removed":true})),
                event_key: None,
            },
        )?;
        tx.execute(
            "DELETE FROM observed_states WHERE state_type='project' AND subject=?",
            [&subject],
        )?;
        outcomes.push(ObservationResult {
            changed: true,
            event_id: Some(event_id),
        });
    }
    tx.commit()?;
    Ok(outcomes)
}

#[cfg(test)]
mod relationships_04b_tests {
    use super::*;
    use crate::storage::{get_observed_state, initialize_database, list_observed_state_records};
    use tempfile::tempdir;
    fn state() -> Value {
        json!({"name":"fixture","types":[],"path":"/synthetic/fixture","git":{"is_repo":true,"branch":"main","head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","dirty":false,"probe_status":"healthy","probe_results":{"branch":"verified","head":"verified","status":"verified"},"relationships":{"identity_status":"verified","repository_ref":format!("repo:{}","a".repeat(64)),"worktree_ref":format!("worktree:{}","b".repeat(64)),"upstream":{"status":"configured","probe_status":"verified","branch_ref":format!("branch:{}","c".repeat(64)),"target_ref":format!("upstream:{}","d".repeat(64)),"local_target":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","ahead":0,"behind":0,"diverged":false,"shallow":false,"comparison_status":"verified","comparison_basis":"local_refs","retained":false}}}})
    }
    #[test]
    fn b04_failed_comparison_retains_only_matching_anchors_without_event_or_clock_advance() {
        let t = tempdir().unwrap();
        let db = t.path().join("state.db");
        initialize_database(&db).unwrap();
        let baseline = state();
        record_project_observation(&db, "fixture", &baseline, "2026-01-01T00:00:00Z", "fixture")
            .unwrap();
        let mut failed = baseline.clone();
        failed["git"]["probe_status"] = json!("partial_probe_failed");
        let u = &mut failed["git"]["relationships"]["upstream"];
        u["probe_status"] = json!("timeout");
        u["comparison_status"] = json!("unavailable");
        for f in ["ahead", "behind", "diverged"] {
            u[f] = Value::Null;
        }
        assert!(
            !record_project_observation(&db, "fixture", &failed, "2026-01-02T00:00:00Z", "fixture")
                .unwrap()
                .changed
        );
        let retained = get_observed_state(&db, "project", "fixture")
            .unwrap()
            .unwrap();
        assert_eq!(retained["git"]["relationships"]["upstream"]["ahead"], 0);
        assert_eq!(
            retained["git"]["relationships"]["upstream"]["retained"],
            true
        );
        assert_eq!(
            retained["git"]["relationships"]["upstream"]["probe_status"],
            "timeout"
        );
        assert_eq!(
            list_observed_state_records(&db).unwrap()[0].observed_at,
            "2026-01-01T00:00:00Z"
        );
        assert!(
            !record_project_observation(
                &db,
                "fixture",
                &baseline,
                "2026-01-03T00:00:00Z",
                "fixture"
            )
            .unwrap()
            .changed
        );
        assert_eq!(
            list_observed_state_records(&db).unwrap()[0].observed_at,
            "2026-01-03T00:00:00Z"
        );
        failed["git"]["relationships"]["upstream"]["target_ref"] =
            json!(format!("upstream:{}", "e".repeat(64)));
        assert!(
            record_project_observation(&db, "fixture", &failed, "2026-01-04T00:00:00Z", "fixture")
                .unwrap()
                .changed
        );
        let value = get_observed_state(&db, "project", "fixture")
            .unwrap()
            .unwrap();
        assert!(value["git"]["relationships"]["upstream"]["ahead"].is_null());
    }
    #[test]
    fn b04_unavailable_relationship_recovery_is_not_a_change_event() {
        for unavailable_identity in [false, true] {
            let t = tempdir().unwrap();
            let db = t.path().join("state.db");
            initialize_database(&db).unwrap();
            let baseline = state();
            record_project_observation(
                &db,
                "fixture",
                &baseline,
                "2026-01-01T00:00:00Z",
                "fixture",
            )
            .unwrap();
            let mut failed = baseline.clone();
            failed["git"]["probe_status"] = json!("partial_probe_failed");
            if unavailable_identity {
                failed["git"]["relationships"] = json!({"identity_status":"unavailable","repository_ref":null,"worktree_ref":null});
            } else {
                failed["git"]["branch"] = Value::Null;
                failed["git"]["probe_results"]["branch"] = json!("failed");
                failed["git"]["relationships"]["upstream"] = json!({"status":"unavailable","probe_status":"branch_unavailable","branch_ref":null,"ahead":null,"behind":null});
            }
            assert!(
                !record_project_observation(
                    &db,
                    "fixture",
                    &failed,
                    "2026-01-02T00:00:00Z",
                    "fixture"
                )
                .unwrap()
                .changed
            );
            assert!(
                !record_project_observation(
                    &db,
                    "fixture",
                    &baseline,
                    "2026-01-03T00:00:00Z",
                    "fixture"
                )
                .unwrap()
                .changed,
                "recovery with no known semantic change"
            );
        }
    }
    #[test]
    fn b04_head_shallow_and_config_failures_retain_anchored_evidence_without_false_events() {
        for mode in ["head", "shallow", "configuration"] {
            let t = tempdir().unwrap();
            let db = t.path().join("state.db");
            initialize_database(&db).unwrap();
            let baseline = state();
            record_project_observation(
                &db,
                "fixture",
                &baseline,
                "2026-01-01T00:00:00Z",
                "fixture",
            )
            .unwrap();
            let mut failed = baseline.clone();
            failed["git"]["probe_status"] = json!("partial_probe_failed");
            if mode == "head" {
                failed["git"]["head"] = Value::Null;
                failed["git"]["probe_results"]["head"] = json!("failed");
            }
            let u = &mut failed["git"]["relationships"]["upstream"];
            u["probe_status"] = json!("failed");
            u["comparison_status"] = json!("unavailable");
            for f in ["ahead", "behind", "diverged"] {
                u[f] = Value::Null;
            }
            if mode == "shallow" {
                u["shallow"] = Value::Null;
            }
            if mode == "configuration" {
                u["status"] = json!("unavailable");
                u["target_ref"] = Value::Null;
                u["local_target"] = Value::Null;
            }
            assert!(
                !record_project_observation(
                    &db,
                    "fixture",
                    &failed,
                    "2026-01-02T00:00:00Z",
                    "fixture"
                )
                .unwrap()
                .changed,
                "{mode}"
            );
            let current = get_observed_state(&db, "project", "fixture")
                .unwrap()
                .unwrap();
            assert_eq!(
                current["git"]["relationships"]["upstream"]["retained"], true,
                "{mode}"
            );
            assert_eq!(
                current["git"]["relationships"]["upstream"]["probe_status"],
                "failed"
            );
            assert_eq!(
                list_observed_state_records(&db).unwrap()[0].observed_at,
                "2026-01-01T00:00:00Z"
            );
            assert!(
                !record_project_observation(
                    &db,
                    "fixture",
                    &baseline,
                    "2026-01-03T00:00:00Z",
                    "fixture"
                )
                .unwrap()
                .changed,
                "{mode} recovery"
            );
        }
    }
    #[test]
    fn b04_shallow_failure_cannot_refill_authoritatively_removed_upstream() {
        for status in ["not_configured", "missing_local_ref"] {
            let t = tempdir().unwrap();
            let db = t.path().join("state.db");
            initialize_database(&db).unwrap();
            let baseline = state();
            record_project_observation(
                &db,
                "fixture",
                &baseline,
                "2026-01-01T00:00:00Z",
                "fixture",
            )
            .unwrap();
            let mut current = baseline.clone();
            current["git"]["probe_status"] = json!("partial_probe_failed");
            let u = &mut current["git"]["relationships"]["upstream"];
            u["status"] = json!(status);
            u["probe_status"] = json!("failed");
            u["shallow"] = Value::Null;
            u["local_target"] = Value::Null;
            for f in ["ahead", "behind", "diverged"] {
                u[f] = Value::Null;
            }
            if status == "not_configured" {
                u["target_ref"] = Value::Null;
            }
            assert!(
                record_project_observation(
                    &db,
                    "fixture",
                    &current,
                    "2026-01-02T00:00:00Z",
                    "fixture"
                )
                .unwrap()
                .changed
            );
            let value = get_observed_state(&db, "project", "fixture")
                .unwrap()
                .unwrap();
            for field in ["ahead", "behind", "local_target"] {
                assert!(
                    value["git"]["relationships"]["upstream"][field].is_null(),
                    "{status}: {field}"
                );
            }
        }
    }
    #[test]
    fn b04_hidden_predecessor_cannot_supply_relationships_or_change_checkpoint_history() {
        let t = tempdir().unwrap();
        let db = t.path().join("state.db");
        initialize_database(&db).unwrap();
        let baseline = state();
        record_project_observation(&db, "fixture", &baseline, "2026-01-01T00:00:00Z", "fixture")
            .unwrap();
        let c = rusqlite::Connection::open(&db).unwrap();
        let history: String = c
            .query_row(
                "SELECT after_state FROM events ORDER BY id LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        c.execute("UPDATE observed_states SET attribution_profile='ai', state_json='hidden-private-relation-canary'",[]).unwrap();
        let mut failed = state();
        failed["git"]["relationships"] = Value::Null;
        failed["git"]["probe_status"] = json!("partial_probe_failed");
        let result =
            record_project_observation(&db, "fixture", &failed, "2026-01-02T00:00:00Z", "fixture")
                .unwrap();
        assert!(result.changed);
        let value = get_observed_state(&db, "project", "fixture")
            .unwrap()
            .unwrap();
        assert!(value["git"]["relationships"].is_null());
        let history_after: String = c
            .query_row(
                "SELECT after_state FROM events ORDER BY id LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(history, history_after);
        let before: Option<String> = c
            .query_row(
                "SELECT before_state FROM events ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(before.is_none());
    }
}
