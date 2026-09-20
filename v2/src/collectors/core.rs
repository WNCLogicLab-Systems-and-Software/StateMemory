use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct CoreEvidence {
    pub subject: String,
    pub state: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CoreCollectorResult {
    pub collector_id: String,
    pub complete: bool,
    pub status: Option<String>,
    pub evidence: Vec<CoreEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorePaths {
    pub os_release: PathBuf,
    pub kernel_release: PathBuf,
    pub boot_id: PathBuf,
    pub cpuinfo: PathBuf,
    pub meminfo: PathBuf,
    pub dmi_root: PathBuf,
    pub block_root: PathBuf,
}

impl Default for CorePaths {
    fn default() -> Self {
        Self {
            os_release: PathBuf::from("/etc/os-release"),
            kernel_release: PathBuf::from("/proc/sys/kernel/osrelease"),
            boot_id: PathBuf::from("/proc/sys/kernel/random/boot_id"),
            cpuinfo: PathBuf::from("/proc/cpuinfo"),
            meminfo: PathBuf::from("/proc/meminfo"),
            dmi_root: PathBuf::from("/sys/class/dmi/id"),
            block_root: PathBuf::from("/sys/block"),
        }
    }
}

pub fn collect_core_preview(paths: &CorePaths) -> Vec<CoreCollectorResult> {
    vec![
        collect_os_kernel(paths),
        collect_hardware(paths),
        collect_storage(paths),
    ]
}

pub fn collect_os_kernel(paths: &CorePaths) -> CoreCollectorResult {
    let mut state = Map::new();
    let mut missing = Vec::new();

    match fs::read_to_string(&paths.os_release) {
        Ok(text) => {
            let values = parse_os_release(&text);
            for key in ["ID", "VERSION_ID", "PRETTY_NAME"] {
                if let Some(value) = values.get(key) {
                    state.insert(key.to_ascii_lowercase(), Value::String(value.clone()));
                }
            }
        }
        Err(_) => missing.push("os-release"),
    }

    match read_trimmed(&paths.kernel_release) {
        Some(value) => {
            state.insert("kernel_release".to_owned(), Value::String(value));
        }
        None => missing.push("kernel-release"),
    }

    match read_trimmed(&paths.boot_id) {
        Some(value) => {
            state.insert("boot_id".to_owned(), Value::String(value));
        }
        None => missing.push("boot-id"),
    }

    state.insert(
        "architecture".to_owned(),
        Value::String(std::env::consts::ARCH.to_owned()),
    );

    CoreCollectorResult {
        collector_id: "core-os".to_owned(),
        complete: missing.is_empty(),
        status: partial_status(&missing),
        evidence: if state.is_empty() {
            Vec::new()
        } else {
            vec![CoreEvidence {
                subject: "system:os".to_owned(),
                state: Value::Object(state),
            }]
        },
    }
}

pub fn collect_hardware(paths: &CorePaths) -> CoreCollectorResult {
    let mut state = Map::new();
    let mut missing = Vec::new();

    for (field, file) in [
        ("system_vendor", "sys_vendor"),
        ("product_name", "product_name"),
        ("product_version", "product_version"),
        ("board_name", "board_name"),
        ("bios_vendor", "bios_vendor"),
        ("bios_version", "bios_version"),
    ] {
        if let Some(value) = read_trimmed(&paths.dmi_root.join(file)) {
            state.insert(field.to_owned(), Value::String(value));
        }
    }

    match fs::read_to_string(&paths.cpuinfo) {
        Ok(text) => {
            let (model, logical_processors) = parse_cpuinfo(&text);
            if let Some(model) = model {
                state.insert("cpu_model".to_owned(), Value::String(model));
            }
            state.insert(
                "logical_processors".to_owned(),
                Value::Number(logical_processors.into()),
            );
        }
        Err(_) => missing.push("cpuinfo"),
    }

    match fs::read_to_string(&paths.meminfo) {
        Ok(text) => {
            if let Some(total_kib) = parse_mem_total_kib(&text) {
                state.insert("memory_total_kib".to_owned(), Value::Number(total_kib.into()));
            } else {
                missing.push("mem-total");
            }
        }
        Err(_) => missing.push("meminfo"),
    }

    if !paths.dmi_root.is_dir() {
        missing.push("dmi");
    }

    CoreCollectorResult {
        collector_id: "core-hardware".to_owned(),
        complete: missing.is_empty(),
        status: partial_status(&missing),
        evidence: if state.is_empty() {
            Vec::new()
        } else {
            vec![CoreEvidence {
                subject: "system:hardware".to_owned(),
                state: Value::Object(state),
            }]
        },
    }
}

pub fn collect_storage(paths: &CorePaths) -> CoreCollectorResult {
    let entries = match fs::read_dir(&paths.block_root) {
        Ok(entries) => entries,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-storage".to_owned(),
                complete: false,
                status: Some("block-root-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    let mut evidence = Vec::new();
    let mut partial = false;

    let mut devices = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| include_block_device(path))
        .collect::<Vec<_>>();
    devices.sort();

    for device in devices {
        let Some(name) = device.file_name().and_then(|value| value.to_str()) else {
            continue;
        };

        let mut state = Map::new();
        state.insert("name".to_owned(), Value::String(name.to_owned()));

        for (field, file) in [
            ("removable", "removable"),
            ("rotational", "queue/rotational"),
        ] {
            match read_trimmed(&device.join(file)).and_then(|value| parse_bool01(&value)) {
                Some(value) => {
                    state.insert(field.to_owned(), Value::Bool(value));
                }
                None => partial = true,
            }
        }

        match read_trimmed(&device.join("size")).and_then(|value| value.parse::<u64>().ok()) {
            Some(sectors) => {
                state.insert("size_sectors_512".to_owned(), Value::Number(sectors.into()));
                if let Some(bytes) = sectors.checked_mul(512) {
                    state.insert("size_bytes".to_owned(), Value::Number(bytes.into()));
                }
            }
            None => partial = true,
        }

        for (field, file) in [("vendor", "device/vendor"), ("model", "device/model")] {
            if let Some(value) = read_trimmed(&device.join(file)) {
                state.insert(field.to_owned(), Value::String(value));
            }
        }

        evidence.push(CoreEvidence {
            subject: format!("storage:{name}"),
            state: Value::Object(state),
        });
    }

    CoreCollectorResult {
        collector_id: "core-storage".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-device-metadata".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn preview_to_json(results: &[CoreCollectorResult]) -> Value {
    Value::Array(
        results
            .iter()
            .map(|result| {
                json!({
                    "collector_id": result.collector_id,
                    "complete": result.complete,
                    "status": result.status,
                    "evidence": result
                        .evidence
                        .iter()
                        .map(|item| json!({
                            "subject": item.subject,
                            "state": item.state,
                        }))
                        .collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

fn parse_os_release(text: &str) -> std::collections::BTreeMap<String, String> {
    let mut values = std::collections::BTreeMap::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, raw_value)) = line.split_once('=') else {
            continue;
        };
        let value = raw_value.trim();
        let value = if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.as_bytes().first() == Some(&39)
                    && value.as_bytes().last() == Some(&39)))
        {
            &value[1..value.len() - 1]
        } else {
            value
        };
        values.insert(key.trim().to_owned(), value.to_owned());
    }
    values
}

fn parse_cpuinfo(text: &str) -> (Option<String>, u64) {
    let mut model = None;
    let mut logical_processors = 0_u64;

    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key == "processor" {
            logical_processors += 1;
        }
        if model.is_none() && matches!(key, "model name" | "Hardware" | "Processor") && !value.is_empty()
        {
            model = Some(value.to_owned());
        }
    }

    (model, logical_processors)
}

fn parse_mem_total_kib(text: &str) -> Option<u64> {
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim() != "MemTotal" {
            continue;
        }
        return value
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u64>().ok());
    }
    None
}

fn include_block_device(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
        return false;
    };
    !(name.starts_with("loop") || name.starts_with("ram"))
}

fn parse_bool01(value: &str) -> Option<bool> {
    match value.trim() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn partial_status(missing: &[&str]) -> Option<String> {
    if missing.is_empty() {
        None
    } else {
        Some(format!("partial:{}", missing.join(",")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn fixture_paths(root: &Path) -> CorePaths {
        CorePaths {
            os_release: root.join("etc/os-release"),
            kernel_release: root.join("proc/sys/kernel/osrelease"),
            boot_id: root.join("proc/sys/kernel/random/boot_id"),
            cpuinfo: root.join("proc/cpuinfo"),
            meminfo: root.join("proc/meminfo"),
            dmi_root: root.join("sys/class/dmi/id"),
            block_root: root.join("sys/block"),
        }
    }

    fn write(path: &Path, value: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value).unwrap();
    }

    #[test]
    fn os_collector_is_bounded_and_structural() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        write(
            &paths.os_release,
            "ID=kubuntu\nVERSION_ID=\"26.04\"\nPRETTY_NAME=\"Kubuntu 26.04 LTS\"\nHOME_URL=https://example.invalid\n",
        );
        write(&paths.kernel_release, "7.0.0-31-generic\n");
        write(&paths.boot_id, "11111111-2222-3333-4444-555555555555\n");

        let result = collect_os_kernel(&paths);
        assert!(result.complete);
        let state = result.evidence[0].state.as_object().unwrap();
        assert_eq!(state["id"], "kubuntu");
        assert_eq!(state["version_id"], "26.04");
        assert_eq!(state["kernel_release"], "7.0.0-31-generic");
        assert!(state.get("home_url").is_none());
    }

    #[test]
    fn hardware_collector_excludes_machine_serials_and_uuid() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        write(&paths.dmi_root.join("sys_vendor"), "CyberPowerPC\n");
        write(&paths.dmi_root.join("product_name"), "Gamer Master\n");
        write(&paths.dmi_root.join("product_uuid"), "must-not-be-read\n");
        write(&paths.dmi_root.join("product_serial"), "must-not-be-read\n");
        write(
            &paths.cpuinfo,
            "processor : 0\nmodel name : AMD Ryzen Test\nprocessor : 1\nmodel name : AMD Ryzen Test\n",
        );
        write(&paths.meminfo, "MemTotal:       16384000 kB\n");

        let result = collect_hardware(&paths);
        assert!(result.complete);
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("CyberPowerPC"));
        assert!(serialized.contains("AMD Ryzen Test"));
        assert!(!serialized.contains("must-not-be-read"));
        assert!(!serialized.contains("serial"));
        assert!(!serialized.contains("uuid"));
    }

    #[test]
    fn storage_collector_records_shape_not_serial_identity() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let nvme = paths.block_root.join("nvme0n1");
        write(&nvme.join("removable"), "0\n");
        write(&nvme.join("queue/rotational"), "0\n");
        write(&nvme.join("size"), "2000000\n");
        write(&nvme.join("device/vendor"), "NVME\n");
        write(&nvme.join("device/model"), "Example Drive\n");
        write(&nvme.join("device/serial"), "must-not-be-read\n");
        let loop_device = paths.block_root.join("loop0");
        write(&loop_device.join("size"), "100\n");

        let result = collect_storage(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        assert_eq!(result.evidence[0].subject, "storage:nvme0n1");
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("Example Drive"));
        assert!(!serialized.contains("must-not-be-read"));
        assert!(!serialized.contains("serial"));
    }

    #[test]
    fn missing_sources_are_explicitly_degraded_not_absent() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());

        let os = collect_os_kernel(&paths);
        let hardware = collect_hardware(&paths);
        let storage = collect_storage(&paths);

        assert!(!os.complete);
        assert!(os.status.as_deref().unwrap().starts_with("partial:"));
        assert!(!hardware.complete);
        assert!(!storage.complete);
        assert_eq!(storage.status.as_deref(), Some("block-root-unavailable"));
    }
}
