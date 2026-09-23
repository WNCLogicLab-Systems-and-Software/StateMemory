use chrono::DateTime;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const OLLAMA_INSTALLED_COLLECTOR_ID: &str = "ai-ollama-installed";
pub const OLLAMA_RUNNING_COLLECTOR_ID: &str = "ai-ollama-running";
pub const OLLAMA_INSTALLED_STATE_TYPE: &str = "ai-ollama-model";
pub const OLLAMA_RUNNING_STATE_TYPE: &str = "ai-ollama-running-model";

const DEFAULT_OLLAMA_BASE_URL: &str = "http://127.0.0.1:11434";
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const MAX_MODELS: usize = 512;
const MAX_NAME_BYTES: usize = 480;
const MAX_METADATA_TEXT_BYTES: usize = 256;
const MAX_FAMILIES: usize = 32;
const CURL_TIMEOUT_SECONDS: &str = "2";
const CURL_CONNECT_TIMEOUT_SECONDS: &str = "1";

#[derive(Debug, Clone, PartialEq)]
pub struct LocalAiEvidence {
    pub state_type: String,
    pub subject: String,
    pub state: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointCoverage {
    pub collector_id: String,
    pub coverage_status: String,
    pub reason_code: Option<String>,
    pub authoritative: bool,
}

impl EndpointCoverage {
    fn healthy(collector_id: &str) -> Self {
        Self {
            collector_id: collector_id.to_owned(),
            coverage_status: "healthy".to_owned(),
            reason_code: None,
            authoritative: true,
        }
    }

    fn unavailable(collector_id: &str, reason_code: &str) -> Self {
        Self {
            collector_id: collector_id.to_owned(),
            coverage_status: "unavailable".to_owned(),
            reason_code: Some(reason_code.to_owned()),
            authoritative: false,
        }
    }

    fn degraded(collector_id: &str, reason_code: &str) -> Self {
        Self {
            collector_id: collector_id.to_owned(),
            coverage_status: "degraded".to_owned(),
            reason_code: Some(reason_code.to_owned()),
            authoritative: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalAiCollectorResult {
    pub installed: EndpointCoverage,
    pub running: EndpointCoverage,
    pub evidence: Vec<LocalAiEvidence>,
}

pub fn collect_ollama(curl_override: Option<&Path>) -> LocalAiCollectorResult {
    collect_ollama_from(curl_override, DEFAULT_OLLAMA_BASE_URL)
}

pub fn collect_ollama_from(curl_override: Option<&Path>, base_url: &str) -> LocalAiCollectorResult {
    let curl = curl_override
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("curl"));

    let mut evidence = Vec::new();

    let installed = match fetch_json(&curl, &format!("{base_url}/api/tags")) {
        Ok(value) => match installed_evidence(&value) {
            Ok(mut items) => {
                evidence.append(&mut items);
                EndpointCoverage::healthy(OLLAMA_INSTALLED_COLLECTOR_ID)
            }
            Err(reason) => EndpointCoverage::degraded(OLLAMA_INSTALLED_COLLECTOR_ID, reason),
        },
        Err(reason) => EndpointCoverage::unavailable(OLLAMA_INSTALLED_COLLECTOR_ID, &reason),
    };

    let running = match fetch_json(&curl, &format!("{base_url}/api/ps")) {
        Ok(value) => match running_evidence(&value) {
            Ok(mut items) => {
                evidence.append(&mut items);
                EndpointCoverage::healthy(OLLAMA_RUNNING_COLLECTOR_ID)
            }
            Err(reason) => EndpointCoverage::degraded(OLLAMA_RUNNING_COLLECTOR_ID, reason),
        },
        Err(reason) => EndpointCoverage::unavailable(OLLAMA_RUNNING_COLLECTOR_ID, &reason),
    };

    evidence.sort_by(|left, right| {
        (left.state_type.as_str(), left.subject.as_str())
            .cmp(&(right.state_type.as_str(), right.subject.as_str()))
    });
    evidence.dedup_by(|left, right| {
        left.state_type == right.state_type && left.subject == right.subject
    });

    LocalAiCollectorResult {
        installed,
        running,
        evidence,
    }
}

pub fn local_ai_preview_to_json(result: &LocalAiCollectorResult) -> Value {
    json!({
        "authority": "observation-only",
        "sources": {
            "ollama_installed": {
                "collector_id": result.installed.collector_id,
                "coverage_status": result.installed.coverage_status,
                "reason_code": result.installed.reason_code,
                "authoritative": result.installed.authoritative,
            },
            "ollama_running": {
                "collector_id": result.running.collector_id,
                "coverage_status": result.running.coverage_status,
                "reason_code": result.running.reason_code,
                "authoritative": result.running.authoritative,
            },
        },
        "evidence": result.evidence.iter().map(|item| json!({
            "state_type": item.state_type,
            "subject": item.subject,
            "state": item.state,
        })).collect::<Vec<_>>(),
    })
}

fn fetch_json(curl: &Path, url: &str) -> Result<Value, String> {
    if !url.starts_with("http://127.0.0.1:") {
        return Err("ollama-endpoint-not-loopback".to_owned());
    }

    let output = Command::new(curl)
        .arg("--disable")
        .arg("--silent")
        .arg("--show-error")
        .arg("--fail")
        .arg("--noproxy")
        .arg("*")
        .arg("--connect-timeout")
        .arg(CURL_CONNECT_TIMEOUT_SECONDS)
        .arg("--max-time")
        .arg(CURL_TIMEOUT_SECONDS)
        .arg("--max-filesize")
        .arg(MAX_RESPONSE_BYTES.to_string())
        .arg(url)
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .output()
        .map_err(|_| "ollama-http-unavailable".to_owned())?;

    if !output.status.success() {
        return Err("ollama-http-unavailable".to_owned());
    }
    if output.stdout.len() > MAX_RESPONSE_BYTES {
        return Err("ollama-response-too-large".to_owned());
    }

    serde_json::from_slice::<Value>(&output.stdout)
        .map_err(|_| "ollama-response-json-invalid".to_owned())
}

fn installed_evidence(value: &Value) -> Result<Vec<LocalAiEvidence>, &'static str> {
    model_array(value)?
        .iter()
        .map(installed_model)
        .collect::<Result<Vec<_>, _>>()
}

fn running_evidence(value: &Value) -> Result<Vec<LocalAiEvidence>, &'static str> {
    model_array(value)?
        .iter()
        .map(running_model)
        .collect::<Result<Vec<_>, _>>()
}

fn model_array(value: &Value) -> Result<&Vec<Value>, &'static str> {
    let models = value
        .get("models")
        .and_then(Value::as_array)
        .ok_or("ollama-response-contract-invalid")?;
    if models.len() > MAX_MODELS {
        return Err("ollama-model-count-limit");
    }
    Ok(models)
}

fn installed_model(value: &Value) -> Result<LocalAiEvidence, &'static str> {
    let object = value
        .as_object()
        .ok_or("ollama-response-contract-invalid")?;
    let model = model_name(object)?;
    let digest = required_text(object.get("digest"), MAX_NAME_BYTES)?;
    let size = object
        .get("size")
        .and_then(Value::as_u64)
        .ok_or("ollama-response-contract-invalid")?;
    let modified_at = required_timestamp(object.get("modified_at"))?;
    let details = model_details(object.get("details"))?;

    Ok(LocalAiEvidence {
        state_type: OLLAMA_INSTALLED_STATE_TYPE.to_owned(),
        subject: format!("ollama:{model}"),
        state: json!({
            "model": model,
            "digest": digest,
            "size_bytes": size,
            "modified_at": modified_at,
            "format": details.format,
            "family": details.family,
            "families": details.families,
            "parameter_size": details.parameter_size,
            "quantization_level": details.quantization_level,
        }),
    })
}

fn running_model(value: &Value) -> Result<LocalAiEvidence, &'static str> {
    let object = value
        .as_object()
        .ok_or("ollama-response-contract-invalid")?;
    let model = model_name(object)?;
    let digest = required_text(object.get("digest"), MAX_NAME_BYTES)?;
    let size = object
        .get("size")
        .and_then(Value::as_u64)
        .ok_or("ollama-response-contract-invalid")?;
    let expires_at = required_timestamp(object.get("expires_at"))?;
    let size_vram = object
        .get("size_vram")
        .and_then(Value::as_u64)
        .ok_or("ollama-response-contract-invalid")?;
    let context_length = object
        .get("context_length")
        .and_then(Value::as_u64)
        .ok_or("ollama-response-contract-invalid")?;
    let details = model_details(object.get("details"))?;

    Ok(LocalAiEvidence {
        state_type: OLLAMA_RUNNING_STATE_TYPE.to_owned(),
        subject: format!("ollama-running:{model}"),
        state: json!({
            "model": model,
            "digest": digest,
            "size_bytes": size,
            "expires_at": expires_at,
            "size_vram_bytes": size_vram,
            "context_length": context_length,
            "format": details.format,
            "family": details.family,
            "families": details.families,
            "parameter_size": details.parameter_size,
            "quantization_level": details.quantization_level,
        }),
    })
}

struct ModelDetails {
    format: String,
    family: String,
    families: Vec<String>,
    parameter_size: String,
    quantization_level: String,
}

fn model_details(value: Option<&Value>) -> Result<ModelDetails, &'static str> {
    let details = value
        .and_then(Value::as_object)
        .ok_or("ollama-response-contract-invalid")?;
    let families = details
        .get("families")
        .and_then(Value::as_array)
        .ok_or("ollama-response-contract-invalid")?;
    if families.len() > MAX_FAMILIES {
        return Err("ollama-family-count-limit");
    }
    let families = families
        .iter()
        .map(|value| required_text(Some(value), MAX_METADATA_TEXT_BYTES))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ModelDetails {
        format: required_text(details.get("format"), MAX_METADATA_TEXT_BYTES)?,
        family: required_text(details.get("family"), MAX_METADATA_TEXT_BYTES)?,
        families,
        parameter_size: required_text(details.get("parameter_size"), MAX_METADATA_TEXT_BYTES)?,
        quantization_level: required_text(
            details.get("quantization_level"),
            MAX_METADATA_TEXT_BYTES,
        )?,
    })
}

fn model_name(object: &serde_json::Map<String, Value>) -> Result<String, &'static str> {
    object
        .get("model")
        .or_else(|| object.get("name"))
        .map(|value| required_text(Some(value), MAX_NAME_BYTES))
        .transpose()?
        .ok_or("ollama-response-contract-invalid")
}

fn required_text(value: Option<&Value>, max_bytes: usize) -> Result<String, &'static str> {
    let text = value
        .and_then(Value::as_str)
        .ok_or("ollama-response-contract-invalid")?;
    if text.is_empty() || text.len() > max_bytes || text.chars().any(char::is_control) {
        return Err("ollama-response-contract-invalid");
    }
    Ok(text.to_owned())
}

fn required_timestamp(value: Option<&Value>) -> Result<String, &'static str> {
    let text = required_text(value, MAX_METADATA_TEXT_BYTES)?;
    DateTime::parse_from_rfc3339(&text).map_err(|_| "ollama-response-contract-invalid")?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::tempdir;

    fn fake_curl(path: &Path) {
        fs::write(
            path,
            r#"#!/bin/sh
case "$*" in
  *"/api/tags")
    printf '%s\n' '{"models":[{"name":"qwen:test","model":"qwen:test","modified_at":"2026-09-23T00:00:00Z","size":1234,"digest":"abc123","details":{"format":"gguf","family":"qwen","families":["qwen"],"parameter_size":"3B","quantization_level":"Q4_K_M"},"template":"must-not-persist","system":"must-not-persist"}]}'
    ;;
  *"/api/ps")
    printf '%s\n' '{"models":[{"name":"qwen:test","model":"qwen:test","size":1200,"digest":"abc123","details":{"parent_model":"","format":"gguf","family":"qwen","families":["qwen"],"parameter_size":"3B","quantization_level":"Q4_K_M"},"expires_at":"2026-09-23T00:05:00Z","size_vram":900,"context_length":4096,"prompt":"must-not-persist"}]}'
    ;;
  *)
    exit 22
    ;;
esac
"#,
        )
        .unwrap();
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o700);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn ollama_projection_is_allowlisted_and_separately_authoritative() {
        let root = tempdir().unwrap();
        let curl = root.path().join("curl");
        fake_curl(&curl);

        let result = collect_ollama_from(Some(&curl), "http://127.0.0.1:11434");

        assert_eq!(result.installed.coverage_status, "healthy");
        assert!(result.installed.authoritative);
        assert_eq!(result.running.coverage_status, "healthy");
        assert!(result.running.authoritative);
        assert_eq!(result.evidence.len(), 2);

        let serialized = serde_json::to_string(&local_ai_preview_to_json(&result)).unwrap();
        assert!(!serialized.contains("template"));
        assert!(!serialized.contains("system"));
        assert!(!serialized.contains("prompt"));
        assert!(!serialized.contains("must-not-persist"));
        assert!(serialized.contains("size_vram_bytes"));
        assert!(serialized.contains("context_length"));
    }

    #[test]
    fn non_loopback_endpoint_is_unavailable_without_execution() {
        let result = collect_ollama_from(None, "http://192.0.2.1:11434");
        assert_eq!(result.installed.coverage_status, "unavailable");
        assert_eq!(
            result.installed.reason_code.as_deref(),
            Some("ollama-endpoint-not-loopback")
        );
        assert_eq!(result.running.coverage_status, "unavailable");
        assert!(result.evidence.is_empty());
    }

    #[test]
    fn curl_transport_disables_default_config_and_bypasses_proxies() {
        let root = tempdir().unwrap();
        let curl = root.path().join("curl");
        fs::write(
            &curl,
            r#"#!/bin/sh
[ "$1" = "--disable" ] || exit 97
previous=""
saw_noproxy=0
for argument in "$@"; do
  if [ "$previous" = "--noproxy" ] && [ "$argument" = "*" ]; then
    saw_noproxy=1
  fi
  previous="$argument"
done
[ "$saw_noproxy" -eq 1 ] || exit 98
printf '%s\n' '{"models":[]}'
"#,
        )
        .unwrap();
        let mut permissions = fs::metadata(&curl).unwrap().permissions();
        permissions.set_mode(0o700);
        fs::set_permissions(&curl, permissions).unwrap();

        let result = collect_ollama_from(Some(&curl), "http://127.0.0.1:11434");

        assert_eq!(result.installed.coverage_status, "healthy");
        assert_eq!(result.running.coverage_status, "healthy");
    }
}
