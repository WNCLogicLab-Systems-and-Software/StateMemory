//! Core hardware-only reconciliation; no schema or general authorization changes.
use crate::{
    storage::{open_database_read_write, StorageError},
    v2_observation::{record_v2_observation_tx, V2ObservationResult},
};
use rusqlite::{OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use std::path::Path;
pub(crate) fn is_hardware(id: &str) -> bool {
    matches!(id, "core-hardware" | "core-storage" | "core-graphics")
}
pub(crate) fn record(
    db: &Path,
    id: &str,
    subject: &str,
    incoming: &Value,
    stamp: &str,
) -> Result<(V2ObservationResult, bool), StorageError> {
    let mut conn = open_database_read_write(db)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let previous: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT state_json,last_verified_at FROM v2_states WHERE state_type=? AND subject=?",
            rusqlite::params![id, subject],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let old: Option<Value> = previous
        .as_ref()
        .map(|p| serde_json::from_str(&p.0))
        .transpose()?;
    let mut state = incoming.clone();
    let mut retained: Vec<String> =
        if state["hardware_observation"]["sources"]["inventory"] == "unavailable" {
            state["hardware_observation"]["retained_fields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        } else {
            Vec::new()
        };
    let mut compatible = true;
    if id == "core-storage" && state["device_kind"] == "partition" {
        if let Some((parent_subject, _)) = subject.rsplit_once(':') {
            let parent: Option<String> = tx
                .query_row(
                    "SELECT state_json FROM v2_states WHERE state_type=? AND subject=?",
                    rusqlite::params![id, parent_subject],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(parent) = parent {
                let parent: Value = serde_json::from_str(&parent)?;
                // An unavailable parent anchor retains its applicable location. Reuse
                // that retained location only for the same historical partition relation.
                if parent["hardware_observation"]["retained_fields"]
                    .as_array()
                    .is_some_and(|fields| fields.iter().any(|f| f == "location_ref"))
                    && old.as_ref().is_some_and(|old| {
                        old["parent_location_ref"].is_string()
                            && old["parent_location_ref"] == parent["location_ref"]
                            && old["partition_number"] == state["partition_number"]
                    })
                {
                    state["parent_location_ref"] = parent["location_ref"].clone();
                    retained.push("parent_location_ref".into());
                }
                if state["parent_location_ref"].is_string()
                    && state["parent_location_ref"] == parent["location_ref"]
                    && state["parent_component_ref"] != parent["component_ref"]
                {
                    if let (Some(reference), Some(number)) = (
                        parent["component_ref"].as_str(),
                        state["partition_number"].as_u64(),
                    ) {
                        state["parent_component_ref"] = json!(reference);
                        state["component_ref"] =
                            json!(crate::collectors::hardware::fingerprint(&[
                                reference,
                                &number.to_string()
                            ]));
                        retained.extend(["component_ref".into(), "parent_component_ref".into()]);
                    }
                }
            }
        }
    }
    if let Some(old) = old.as_ref() {
        if id != "core-hardware" {
            for f in [
                "vendor_id",
                "device_id",
                "model",
                "vendor",
                "partition_number",
                "parent_component_ref",
            ] {
                if !old[f].is_null() && !state[f].is_null() && old[f] != state[f] {
                    compatible = false;
                }
            }
        }
        if compatible
            && id == "core-storage"
            && state["namespace_index"].is_null()
            && old["namespace_index"].is_u64()
            && state["location_ref"].is_string()
            && state["location_ref"] == old["location_ref"]
        {
            state["component_ref"] = old["component_ref"].clone();
            retained.push("component_ref".into());
        }
        if compatible
            && state["identity_status"] == "ambiguous"
            && state["hardware_observation"]["sources"]["component_anchor"] == "unavailable"
            && old["component_ref"].is_string()
        {
            state["component_ref"] = old["component_ref"].clone();
            retained.push("component_ref".to_owned());
            if id == "core-storage" && old["location_ref"].is_string() {
                state["location_ref"] = old["location_ref"].clone();
                retained.push("location_ref".into());
            }
        }
        if id != "core-hardware"
            && old["component_ref"].is_string()
            && state["component_ref"].is_string()
            && old["component_ref"] != state["component_ref"]
        {
            compatible = false;
        }
        if compatible {
            if let (Some(a), Some(b)) = (state.as_object_mut(), old.as_object()) {
                for (key, value) in b {
                    if key != "hardware_observation" && !a.contains_key(key) {
                        a.insert(key.clone(), value.clone());
                        retained.push(key.clone());
                    }
                }
            }
        }
    }
    if !retained.is_empty() {
        state["hardware_observation"]["complete"] = json!(false);
    }
    state["hardware_observation"]["retained_fields"] = json!(retained);
    let complete = state["hardware_observation"]["complete"] == true;
    let mut ignored = vec![
        "hardware_observation",
        "component_ref",
        "identity_status",
        "render_node_basis",
    ];
    if let Some(old) = old.as_ref() {
        if let (Some(a), Some(b)) = (state.as_object(), old.as_object()) {
            ignored.extend(a.keys().filter(|k| !b.contains_key(*k)).map(String::as_str));
            ignored.extend(b.keys().filter(|k| !a.contains_key(*k)).map(String::as_str));
        }
    }
    let outcome = record_v2_observation_tx(
        &tx,
        id,
        subject,
        &state,
        stamp,
        "system",
        "core_state_discovered",
        "core_state_changed",
        "statememory-v2-core",
        &ignored,
    )?;
    if !complete {
        let verified = previous.as_ref().and_then(|p| p.1.as_deref());
        tx.execute(
            "UPDATE v2_states SET last_verified_at=? WHERE state_type=? AND subject=?",
            rusqlite::params![verified, id, subject],
        )?;
    }
    tx.commit()?;
    Ok((outcome, complete))
}
pub(crate) fn retained(state: &Value) -> Value {
    let mut state = state.clone();
    let fields: Vec<_> = state
        .as_object()
        .into_iter()
        .flat_map(|o| o.keys())
        .filter(|k| k.as_str() != "hardware_observation")
        .cloned()
        .collect();
    state["hardware_observation"] =
        json!({"complete":false,"sources":{"inventory":"unavailable"},"retained_fields":fields});
    state
}
