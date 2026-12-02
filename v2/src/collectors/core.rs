use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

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
    pub drm_root: PathBuf,
    pub net_root: PathBuf,
    pub power_root: PathBuf,
    pub thermal_root: PathBuf,
    pub sound_root: PathBuf,
    pub input_root: PathBuf,
    pub usb_root: PathBuf,
    pub mountinfo: PathBuf,
    pub pressure_root: PathBuf,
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
            drm_root: PathBuf::from("/sys/class/drm"),
            net_root: PathBuf::from("/sys/class/net"),
            power_root: PathBuf::from("/sys/class/power_supply"),
            thermal_root: PathBuf::from("/sys/class/thermal"),
            sound_root: PathBuf::from("/sys/class/sound"),
            input_root: PathBuf::from("/sys/class/input"),
            usb_root: PathBuf::from("/sys/bus/usb/devices"),
            mountinfo: PathBuf::from("/proc/self/mountinfo"),
            pressure_root: PathBuf::from("/proc/pressure"),
        }
    }
}

pub fn collect_core_preview(paths: &CorePaths) -> Vec<CoreCollectorResult> {
    collect_core_preview_guarded(paths, || true)
}

/// Recheck the admitted policy before every independent collector dispatch.
/// Callers must also validate before publishing the returned evidence.
pub fn collect_core_preview_guarded(
    paths: &CorePaths,
    mut guard: impl FnMut() -> bool,
) -> Vec<CoreCollectorResult> {
    let mut results = collect_core_path_preview_guarded(paths, &mut guard);
    if results.len() != 13 {
        return results;
    }
    for collector in [
        collect_desktop_session_from_env,
        collect_user_service_failures,
        collect_system_service_failures,
    ] {
        if !guard() {
            break;
        }
        results.push(collector());
    }
    results
}

pub fn collect_core_path_preview(paths: &CorePaths) -> Vec<CoreCollectorResult> {
    collect_core_path_preview_guarded(paths, || true)
}

pub fn collect_core_path_preview_guarded(
    paths: &CorePaths,
    mut guard: impl FnMut() -> bool,
) -> Vec<CoreCollectorResult> {
    let mut results = Vec::new();
    for collector in [
        collect_os_kernel,
        collect_hardware,
        collect_storage,
        collect_graphics,
        collect_displays,
        collect_network,
        collect_power,
        collect_thermal,
        collect_audio,
        collect_input_peripherals,
        collect_usb_peripherals,
        collect_filesystems,
        collect_resource_pressure,
    ] {
        if !guard() {
            break;
        }
        results.push(collector(paths));
    }
    results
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
                state.insert(
                    "memory_total_kib".to_owned(),
                    Value::Number(total_kib.into()),
                );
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

pub fn collect_graphics(paths: &CorePaths) -> CoreCollectorResult {
    let entries = match fs::read_dir(&paths.drm_root) {
        Ok(entries) => entries,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-graphics".to_owned(),
                complete: false,
                status: Some("drm-root-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    let mut cards = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(is_drm_card_name)
        })
        .collect::<Vec<_>>();
    cards.sort();

    let mut evidence = Vec::new();
    let mut partial = false;

    for card in &cards {
        let Some(name) = card.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let device_root = card.join("device");
        let mut state = Map::new();
        state.insert("name".to_owned(), Value::String(name.to_owned()));

        for (field, file) in [
            ("vendor_id", "vendor"),
            ("device_id", "device"),
            ("subsystem_vendor_id", "subsystem_vendor"),
            ("subsystem_device_id", "subsystem_device"),
        ] {
            match read_trimmed(&device_root.join(file)) {
                Some(value) => {
                    state.insert(field.to_owned(), Value::String(value));
                }
                None if matches!(field, "vendor_id" | "device_id") => partial = true,
                None => {}
            }
        }

        let driver = symlink_basename(&device_root.join("driver"));
        state.insert("driver_bound".to_owned(), Value::Bool(driver.is_some()));
        state.insert(
            "driver".to_owned(),
            driver.map(Value::String).unwrap_or(Value::Null),
        );
        let render_count = count_card_render_nodes(card, &paths.drm_root, cards.len());
        state.insert(
            "render_node_present".to_owned(),
            Value::Bool(render_count > 0),
        );
        state.insert(
            "render_node_count".to_owned(),
            Value::Number((render_count as u64).into()),
        );

        evidence.push(CoreEvidence {
            subject: format!("graphics:{name}"),
            state: Value::Object(state),
        });
    }

    CoreCollectorResult {
        collector_id: "core-graphics".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-device-metadata".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_displays(paths: &CorePaths) -> CoreCollectorResult {
    let entries = match fs::read_dir(&paths.drm_root) {
        Ok(entries) => entries,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-displays".to_owned(),
                complete: false,
                status: Some("drm-root-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    let mut connectors = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(is_drm_connector_name)
        })
        .collect::<Vec<_>>();
    connectors.sort();

    let mut evidence = Vec::new();
    let mut partial = false;
    for connector in connectors {
        let Some(name) = connector.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let mut state = Map::new();
        state.insert("connector".to_owned(), Value::String(name.to_owned()));

        match read_trimmed(&connector.join("status")) {
            Some(value) => {
                state.insert("status".to_owned(), Value::String(value));
            }
            None => partial = true,
        }
        if let Some(value) = read_trimmed(&connector.join("enabled")) {
            state.insert("enabled".to_owned(), Value::String(value));
        }
        if let Ok(text) = fs::read_to_string(connector.join("modes")) {
            let modes = text
                .lines()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .take(32)
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>();
            if let Some(first) = modes.first() {
                state.insert("preferred_mode".to_owned(), Value::String(first.clone()));
            }
            state.insert(
                "usable_mode_count".to_owned(),
                Value::Number((modes.len() as u64).into()),
            );
            state.insert(
                "has_usable_modes".to_owned(),
                Value::Bool(!modes.is_empty()),
            );
            state.insert(
                "reported_mode_count".to_owned(),
                Value::Number((modes.len() as u64).into()),
            );
        }
        match fs::metadata(connector.join("edid")) {
            Ok(metadata) if metadata.is_file() => {
                state.insert("edid_present".to_owned(), Value::Bool(true));
                state.insert(
                    "edid_byte_count".to_owned(),
                    Value::Number(metadata.len().into()),
                );
            }
            _ => {
                state.insert("edid_present".to_owned(), Value::Bool(false));
            }
        }

        evidence.push(CoreEvidence {
            subject: format!("display:{name}"),
            state: Value::Object(state),
        });
    }

    CoreCollectorResult {
        collector_id: "core-displays".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-display-metadata".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_network(paths: &CorePaths) -> CoreCollectorResult {
    let entries = match fs::read_dir(&paths.net_root) {
        Ok(entries) => entries,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-network".to_owned(),
                complete: false,
                status: Some("net-root-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    let mut interfaces = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| !is_virtual_network_interface(path))
        .collect::<Vec<_>>();
    interfaces.sort();

    let mut evidence = Vec::new();
    let mut partial = false;

    for interface in interfaces {
        let Some(name) = interface.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let mut state = Map::new();
        state.insert("name".to_owned(), Value::String(name.to_owned()));
        state.insert(
            "wireless".to_owned(),
            Value::Bool(interface.join("wireless").exists()),
        );
        match read_trimmed(&interface.join("operstate")) {
            Some(value) => {
                state.insert("operstate".to_owned(), Value::String(value));
            }
            None => partial = true,
        }

        if let Some(value) =
            read_trimmed(&interface.join("carrier")).and_then(|value| parse_bool01(&value))
        {
            state.insert("carrier".to_owned(), Value::Bool(value));
        }
        if let Some(value) =
            read_trimmed(&interface.join("speed")).and_then(|value| value.parse::<u64>().ok())
        {
            state.insert("speed_mbps".to_owned(), Value::Number(value.into()));
        }
        if let Some(driver) = symlink_basename(&interface.join("device/driver")) {
            state.insert("driver".to_owned(), Value::String(driver));
        }

        evidence.push(CoreEvidence {
            subject: format!("network:{name}"),
            state: Value::Object(state),
        });
    }

    CoreCollectorResult {
        collector_id: "core-network".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-interface-metadata".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_power(paths: &CorePaths) -> CoreCollectorResult {
    let entries = match fs::read_dir(&paths.power_root) {
        Ok(entries) => entries,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-power".to_owned(),
                complete: false,
                status: Some("power-root-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    let mut supplies = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    supplies.sort();

    let mut evidence = Vec::new();
    let mut partial = false;

    for supply in supplies {
        let Some(name) = supply.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let mut state = Map::new();
        state.insert("name".to_owned(), Value::String(name.to_owned()));

        let supply_type = read_trimmed(&supply.join("type"));
        if let Some(value) = &supply_type {
            state.insert("type".to_owned(), Value::String(value.clone()));
        } else {
            partial = true;
        }

        if let Some(value) = read_trimmed(&supply.join("status")) {
            state.insert("status".to_owned(), Value::String(value));
        }
        if let Some(value) =
            read_trimmed(&supply.join("online")).and_then(|value| parse_bool01(&value))
        {
            state.insert("online".to_owned(), Value::Bool(value));
        }
        if let Some(value) =
            read_trimmed(&supply.join("capacity")).and_then(|value| value.parse::<u64>().ok())
        {
            if value <= 100 {
                state.insert("capacity_percent".to_owned(), Value::Number(value.into()));
            }
        }
        if let Some(value) =
            read_trimmed(&supply.join("cycle_count")).and_then(|value| value.parse::<u64>().ok())
        {
            state.insert("cycle_count".to_owned(), Value::Number(value.into()));
        }

        evidence.push(CoreEvidence {
            subject: format!("power:{name}"),
            state: Value::Object(state),
        });
    }

    CoreCollectorResult {
        collector_id: "core-power".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-power-metadata".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_thermal(paths: &CorePaths) -> CoreCollectorResult {
    let entries = match fs::read_dir(&paths.thermal_root) {
        Ok(entries) => entries,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-thermal".to_owned(),
                complete: false,
                status: Some("thermal-root-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    let mut zones = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|name| name.starts_with("thermal_zone"))
        })
        .collect::<Vec<_>>();
    zones.sort();

    let mut evidence = Vec::new();
    let mut partial = false;

    for zone in zones {
        let Some(name) = zone.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        let Some(zone_type) = read_trimmed(&zone.join("type")) else {
            partial = true;
            continue;
        };
        let Some(temp_millicelsius) =
            read_trimmed(&zone.join("temp")).and_then(|value| value.parse::<i64>().ok())
        else {
            partial = true;
            continue;
        };

        evidence.push(CoreEvidence {
            subject: format!("thermal:{name}"),
            state: json!({
                "name": name,
                "type": zone_type,
                "temperature_millicelsius": temp_millicelsius,
            }),
        });
    }

    CoreCollectorResult {
        collector_id: "core-thermal".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-thermal-metadata".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_usb_peripherals(paths: &CorePaths) -> CoreCollectorResult {
    let entries = match fs::read_dir(&paths.usb_root) {
        Ok(entries) => entries,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-usb".to_owned(),
                complete: false,
                status: Some("usb-root-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    let mut devices = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join("idVendor").is_file() && path.join("idProduct").is_file())
        .collect::<Vec<_>>();
    devices.sort();

    let mut grouped = BTreeMap::<(String, String, String, String, String), u64>::new();
    let mut partial = false;
    for device in devices {
        let Some(vendor_id) = read_trimmed(&device.join("idVendor")) else {
            partial = true;
            continue;
        };
        let Some(product_id) = read_trimmed(&device.join("idProduct")) else {
            partial = true;
            continue;
        };
        let device_class = read_trimmed(&device.join("bDeviceClass")).unwrap_or_default();
        let manufacturer = read_trimmed(&device.join("manufacturer"))
            .and_then(|value| bounded_identity_value(&value, 128))
            .unwrap_or_default();
        let product = read_trimmed(&device.join("product"))
            .and_then(|value| bounded_identity_value(&value, 128))
            .unwrap_or_default();

        *grouped
            .entry((vendor_id, product_id, device_class, manufacturer, product))
            .or_insert(0) += 1;
    }

    let evidence = grouped
        .into_iter()
        .map(
            |((vendor_id, product_id, device_class, manufacturer, product), count)| {
                let subject = format!(
                    "usb:{}",
                    stable_fingerprint(&[
                        &vendor_id,
                        &product_id,
                        &device_class,
                        &manufacturer,
                        &product,
                    ])
                );
                let mut state = Map::new();
                state.insert("vendor_id".to_owned(), Value::String(vendor_id));
                state.insert("product_id".to_owned(), Value::String(product_id));
                if !device_class.is_empty() {
                    state.insert("device_class".to_owned(), Value::String(device_class));
                }
                if !manufacturer.is_empty() {
                    state.insert("manufacturer".to_owned(), Value::String(manufacturer));
                }
                if !product.is_empty() {
                    state.insert("product".to_owned(), Value::String(product));
                }
                state.insert("count".to_owned(), Value::Number(count.into()));
                CoreEvidence {
                    subject,
                    state: Value::Object(state),
                }
            },
        )
        .collect();

    CoreCollectorResult {
        collector_id: "core-usb".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-usb-metadata".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_filesystems(paths: &CorePaths) -> CoreCollectorResult {
    let text = match fs::read_to_string(&paths.mountinfo) {
        Ok(text) => text,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-filesystems".to_owned(),
                complete: false,
                status: Some("mountinfo-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    collect_filesystems_from_mountinfo(&text)
}

pub fn collect_filesystems_from_mountinfo(text: &str) -> CoreCollectorResult {
    let mut grouped = BTreeMap::<(String, String, bool), u64>::new();
    let mut partial = false;

    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let Some(parsed) = parse_mountinfo_line(line) else {
            partial = true;
            continue;
        };
        let Some(mount_class) = classify_mount(&parsed.mount_point, &parsed.source) else {
            continue;
        };
        let read_only = parsed.mount_options.split(',').any(|option| option == "ro");
        *grouped
            .entry((mount_class.to_owned(), parsed.filesystem_type, read_only))
            .or_insert(0) += 1;
    }

    let evidence = grouped
        .into_iter()
        .map(|((mount_class, filesystem_type, read_only), count)| {
            let read_only_text = if read_only { "ro" } else { "rw" };
            CoreEvidence {
                subject: format!(
                    "filesystem:{}",
                    stable_fingerprint(&[&mount_class, &filesystem_type, read_only_text,])
                ),
                state: json!({
                    "mount_class": mount_class,
                    "filesystem_type": filesystem_type,
                    "read_only": read_only,
                    "count": count,
                }),
            }
        })
        .collect();

    CoreCollectorResult {
        collector_id: "core-filesystems".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-mountinfo-parse".to_owned())
        } else {
            None
        },
        evidence,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedMountInfo {
    mount_point: String,
    mount_options: String,
    filesystem_type: String,
    source: String,
}

fn parse_mountinfo_line(line: &str) -> Option<ParsedMountInfo> {
    let fields = line.split_whitespace().collect::<Vec<_>>();
    let separator = fields.iter().position(|value| *value == "-")?;
    if separator < 6 || fields.len() <= separator + 2 {
        return None;
    }

    Some(ParsedMountInfo {
        mount_point: unescape_mountinfo(fields[4]),
        mount_options: fields[5].to_owned(),
        filesystem_type: fields[separator + 1].to_owned(),
        source: unescape_mountinfo(fields[separator + 2]),
    })
}

fn classify_mount(mount_point: &str, source: &str) -> Option<&'static str> {
    if mount_point == "/" {
        return Some("root");
    }
    if mount_point == "/home" {
        return Some("home");
    }
    if matches!(mount_point, "/boot" | "/boot/efi") {
        return Some("boot");
    }
    if mount_point.starts_with("/run/media/") || mount_point.starts_with("/media/") {
        return Some("removable");
    }
    if mount_point.starts_with("/mnt/") {
        return Some("mounted");
    }
    if source.starts_with("/dev/") {
        return Some("block");
    }
    None
}

fn unescape_mountinfo(value: &str) -> String {
    value
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

pub fn collect_resource_pressure(paths: &CorePaths) -> CoreCollectorResult {
    let mut evidence = Vec::new();
    let mut missing = Vec::new();

    for resource in ["cpu", "memory", "io"] {
        let path = paths.pressure_root.join(resource);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(_) => {
                missing.push(resource);
                continue;
            }
        };

        let state = parse_pressure_state(resource, &text);
        if match state.as_object() {
            Some(object) => object.len() <= 1,
            None => true,
        } {
            missing.push(resource);
            continue;
        }
        evidence.push(CoreEvidence {
            subject: format!("pressure:{resource}"),
            state,
        });
    }

    CoreCollectorResult {
        collector_id: "core-pressure".to_owned(),
        complete: missing.is_empty(),
        status: partial_status(&missing),
        evidence,
    }
}

fn parse_pressure_state(resource: &str, text: &str) -> Value {
    let mut state = Map::new();
    state.insert("resource".to_owned(), Value::String(resource.to_owned()));

    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let mut fields = line.split_whitespace();
        let Some(kind) = fields.next() else {
            continue;
        };
        if !matches!(kind, "some" | "full") {
            continue;
        }

        for field in fields {
            let Some((name, raw_value)) = field.split_once('=') else {
                continue;
            };
            if !matches!(name, "avg10" | "avg60" | "avg300") {
                continue;
            }
            let Some(value) = raw_value
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && *value >= 0.0)
            else {
                continue;
            };
            if let Some(number) = serde_json::Number::from_f64(value) {
                state.insert(format!("{kind}_{name}"), Value::Number(number));
            }
        }
    }

    Value::Object(state)
}

pub fn collect_desktop_session_from_env() -> CoreCollectorResult {
    // Do not enumerate or read process environment values for publication.
    collect_desktop_session(&BTreeMap::new())
}

pub fn collect_desktop_session(_values: &BTreeMap<String, String>) -> CoreCollectorResult {
    CoreCollectorResult {
        collector_id: "core-desktop-session".to_owned(),
        complete: false,
        status: Some("environment-values-not-collected".to_owned()),
        evidence: vec![CoreEvidence {
            subject: "session:desktop".to_owned(),
            state: crate::environment_projection::unavailable_session_state(),
        }],
    }
}

pub fn collect_audio(paths: &CorePaths) -> CoreCollectorResult {
    let entries = match fs::read_dir(&paths.sound_root) {
        Ok(entries) => entries,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-audio".to_owned(),
                complete: false,
                status: Some("sound-root-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    let mut cards = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(is_sound_card_name)
        })
        .collect::<Vec<_>>();
    cards.sort();

    let mut grouped = BTreeMap::<(String, String), u64>::new();
    let mut partial = false;
    for card in cards {
        let Some(id) = read_trimmed(&card.join("id")) else {
            partial = true;
            continue;
        };
        let driver = symlink_basename(&card.join("device/driver")).unwrap_or_default();
        *grouped.entry((id, driver)).or_insert(0) += 1;
    }

    let evidence = grouped
        .into_iter()
        .map(|((id, driver), count)| {
            let subject = format!("audio:{}", stable_fingerprint(&[&id, &driver]));
            let mut state = Map::new();
            state.insert("id".to_owned(), Value::String(id));
            if !driver.is_empty() {
                state.insert("driver".to_owned(), Value::String(driver));
            }
            state.insert("count".to_owned(), Value::Number(count.into()));
            CoreEvidence {
                subject,
                state: Value::Object(state),
            }
        })
        .collect();

    CoreCollectorResult {
        collector_id: "core-audio".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-audio-metadata".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_input_peripherals(paths: &CorePaths) -> CoreCollectorResult {
    let entries = match fs::read_dir(&paths.input_root) {
        Ok(entries) => entries,
        Err(_) => {
            return CoreCollectorResult {
                collector_id: "core-input".to_owned(),
                complete: false,
                status: Some("input-root-unavailable".to_owned()),
                evidence: Vec::new(),
            }
        }
    };

    let mut events = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(is_input_event_name)
        })
        .collect::<Vec<_>>();
    events.sort();

    let mut grouped = BTreeMap::<(String, String), u64>::new();
    let mut partial = false;
    for event in events {
        let Some(device_name) = read_trimmed(&event.join("device/name")) else {
            partial = true;
            continue;
        };
        let modalias = read_trimmed(&event.join("device/modalias")).unwrap_or_default();
        *grouped.entry((device_name, modalias)).or_insert(0) += 1;
    }

    let evidence = grouped
        .into_iter()
        .map(|((device_name, modalias), count)| {
            let subject = format!("input:{}", stable_fingerprint(&[&device_name, &modalias]));
            let mut state = Map::new();
            state.insert("device_name".to_owned(), Value::String(device_name));
            if !modalias.is_empty() {
                state.insert("modalias".to_owned(), Value::String(modalias));
            }
            state.insert("count".to_owned(), Value::Number(count.into()));
            CoreEvidence {
                subject,
                state: Value::Object(state),
            }
        })
        .collect();

    CoreCollectorResult {
        collector_id: "core-input".to_owned(),
        complete: !partial,
        status: if partial {
            Some("partial-input-metadata".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_user_service_failures() -> CoreCollectorResult {
    collect_service_failures_command(true, "core-user-services")
}

pub fn collect_system_service_failures() -> CoreCollectorResult {
    collect_service_failures_command(false, "core-system-services")
}

fn collect_service_failures_command(user_scope: bool, collector_id: &str) -> CoreCollectorResult {
    const MAX_SYSTEMCTL_OUTPUT_BYTES: usize = 64 * 1024;
    const SYSTEMCTL_TIMEOUT: Duration = Duration::from_secs(2);

    let mut command = Command::new("systemctl");
    if user_scope {
        command.arg("--user");
    }
    command.args(["--failed", "--no-legend", "--plain", "--no-pager"]);

    let mut child = match command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(_) => return unavailable_service_result(collector_id, "systemctl-unavailable"),
    };

    let deadline = Instant::now() + SYSTEMCTL_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return unavailable_service_result(collector_id, "systemctl-timeout");
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return unavailable_service_result(collector_id, "systemctl-failed");
            }
        }
    };

    let Some(stdout) = child.stdout.take() else {
        return unavailable_service_result(collector_id, "systemctl-stdout-unavailable");
    };

    let mut bytes = Vec::new();
    if stdout
        .take((MAX_SYSTEMCTL_OUTPUT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return unavailable_service_result(collector_id, "systemctl-read-failed");
    }

    if bytes.len() > MAX_SYSTEMCTL_OUTPUT_BYTES {
        return unavailable_service_result(collector_id, "systemctl-output-too-large");
    }

    if !status.success() && bytes.is_empty() {
        return unavailable_service_result(
            collector_id,
            if user_scope {
                "user-systemd-unavailable"
            } else {
                "system-systemd-unavailable"
            },
        );
    }

    let text = String::from_utf8_lossy(&bytes);
    collect_service_failures_from_text(&text, collector_id)
}

fn unavailable_service_result(collector_id: &str, status: &str) -> CoreCollectorResult {
    CoreCollectorResult {
        collector_id: collector_id.to_owned(),
        complete: false,
        status: Some(status.to_owned()),
        evidence: Vec::new(),
    }
}

pub fn collect_user_service_failures_from_text(text: &str) -> CoreCollectorResult {
    collect_service_failures_from_text(text, "core-user-services")
}

pub fn collect_system_service_failures_from_text(text: &str) -> CoreCollectorResult {
    collect_service_failures_from_text(text, "core-system-services")
}

fn collect_service_failures_from_text(text: &str, collector_id: &str) -> CoreCollectorResult {
    let mut evidence = Vec::new();

    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let columns = line.split_whitespace().collect::<Vec<_>>();
        let offset = if matches!(columns.first().copied(), Some("●" | "×")) {
            1
        } else {
            0
        };
        if columns.len() < offset + 4 {
            continue;
        }

        let unit = columns[offset];
        let load = columns[offset + 1];
        let active = columns[offset + 2];
        let sub = columns[offset + 3];

        if !safe_systemd_unit_name(unit) {
            continue;
        }

        evidence.push(CoreEvidence {
            subject: format!("service:{unit}"),
            state: json!({
                "unit": unit,
                "load": load,
                "active": active,
                "sub": sub,
            }),
        });
    }

    CoreCollectorResult {
        collector_id: collector_id.to_owned(),
        complete: true,
        status: None,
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
                || (value.as_bytes().first() == Some(&39) && value.as_bytes().last() == Some(&39)))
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
        if model.is_none()
            && matches!(key, "model name" | "Hardware" | "Processor")
            && !value.is_empty()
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

fn bounded_identity_value(value: &str, max_chars: usize) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value.chars().count() > max_chars
        || value.chars().any(|character| character.is_control())
    {
        return None;
    }
    Some(value.to_owned())
}

fn stable_fingerprint(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    let digest = hasher.finalize();
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_drm_connector_name(name: &str) -> bool {
    name.starts_with("card") && name.contains('-') && !name.contains("-render")
}

fn is_sound_card_name(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix("card") else {
        return false;
    };
    !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_input_event_name(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix("event") else {
        return false;
    };
    !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
}

fn safe_systemd_unit_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'@' | b':' | b'\\')
        })
        && (value.ends_with(".service")
            || value.ends_with(".socket")
            || value.ends_with(".timer")
            || value.ends_with(".path")
            || value.ends_with(".mount")
            || value.ends_with(".target"))
}

fn is_drm_card_name(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix("card") else {
        return false;
    };
    !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_drm_render_node_name(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix("renderD") else {
        return false;
    };
    !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
}

fn count_card_render_nodes(card: &Path, drm_root: &Path, card_count: usize) -> usize {
    let device_drm = card.join("device/drm");
    if let Ok(entries) = fs::read_dir(&device_drm) {
        let count = entries
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(is_drm_render_node_name)
            })
            .count();
        if count > 0 {
            return count;
        }
    }

    if let (Ok(card_dev), Ok(entries)) = (
        fs::canonicalize(card.join("device")),
        fs::read_dir(drm_root),
    ) {
        let count = entries
            .filter_map(Result::ok)
            .filter(|entry| {
                let name = entry.file_name();
                let is_render = name.to_str().is_some_and(is_drm_render_node_name);
                if !is_render {
                    return false;
                }
                if let Ok(render_dev) = fs::canonicalize(entry.path().join("device")) {
                    render_dev == card_dev
                } else {
                    false
                }
            })
            .count();
        if count > 0 {
            return count;
        }
    }

    if card_count == 1 {
        if let Ok(entries) = fs::read_dir(drm_root) {
            return entries
                .filter_map(Result::ok)
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_str()
                        .is_some_and(is_drm_render_node_name)
                })
                .count();
        }
    }

    0
}

fn symlink_basename(path: &Path) -> Option<String> {
    fs::read_link(path)
        .ok()
        .and_then(|target| {
            target
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
        })
        .filter(|value| !value.is_empty())
}

fn is_virtual_network_interface(path: &Path) -> bool {
    fs::canonicalize(path)
        .ok()
        .is_some_and(|resolved| resolved.to_string_lossy().contains("/devices/virtual/net/"))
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
            drm_root: root.join("sys/class/drm"),
            net_root: root.join("sys/class/net"),
            power_root: root.join("sys/class/power_supply"),
            thermal_root: root.join("sys/class/thermal"),
            sound_root: root.join("sys/class/sound"),
            input_root: root.join("sys/class/input"),
            usb_root: root.join("sys/bus/usb/devices"),
            mountinfo: root.join("proc/self/mountinfo"),
            pressure_root: root.join("proc/pressure"),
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
    fn graphics_collector_exposes_driver_and_pci_ids_without_serials() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let card = paths.drm_root.join("card0");
        write(&card.join("device/vendor"), "0x10de\n");
        write(&card.join("device/device"), "0x2d04\n");
        write(&card.join("device/serial"), "must-not-be-read\n");
        let drivers = root.path().join("sys/bus/pci/drivers/nvidia");
        fs::create_dir_all(&drivers).unwrap();
        std::os::unix::fs::symlink(&drivers, card.join("device/driver")).unwrap();

        let result = collect_graphics(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("0x10de"));
        assert!(serialized.contains("nvidia"));
        assert!(!serialized.contains("must-not-be-read"));
        assert!(!serialized.contains("serial"));
    }

    #[test]
    fn graphics_collector_records_unbound_driver_and_render_node_state() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let card = paths.drm_root.join("card0");
        write(&card.join("device/vendor"), "0x10de\n");
        write(&card.join("device/device"), "0x2d04\n");
        fs::create_dir_all(paths.drm_root.join("renderD128")).unwrap();

        let result = collect_graphics(&paths);

        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        let state = result.evidence[0].state.as_object().unwrap();
        assert_eq!(state["driver_bound"], false);
        assert_eq!(state["driver"], Value::Null);
        assert_eq!(state["render_node_count"], 1);
        assert_eq!(state["render_node_present"], true);
    }

    #[test]
    fn graphics_collector_records_multiple_cards_and_partial_disappearing_card() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let card0 = paths.drm_root.join("card0");
        write(&card0.join("device/vendor"), "0x1002\n");
        write(&card0.join("device/device"), "0x73bf\n");
        let drivers = root.path().join("sys/bus/pci/drivers/amdgpu");
        fs::create_dir_all(&drivers).unwrap();
        std::os::unix::fs::symlink(&drivers, card0.join("device/driver")).unwrap();

        let card1 = paths.drm_root.join("card1");
        write(&card1.join("device/device"), "0x2d04\n");

        let result = collect_graphics(&paths);

        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("partial-device-metadata"));
        assert_eq!(result.evidence.len(), 2);
        assert_eq!(result.evidence[0].subject, "graphics:card0");
        assert_eq!(result.evidence[1].subject, "graphics:card1");
        assert_eq!(result.evidence[0].state["driver_bound"], true);
        assert_eq!(result.evidence[0].state["driver"], "amdgpu");
        assert_eq!(result.evidence[1].state["driver_bound"], false);
    }

    #[test]
    fn graphics_collector_attributes_render_nodes_per_gpu_not_globally() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let card0 = paths.drm_root.join("card0");
        write(&card0.join("device/vendor"), "0x10de\n");
        write(&card0.join("device/device"), "0x2d04\n");
        fs::create_dir_all(card0.join("device/drm/renderD128")).unwrap();

        let card1 = paths.drm_root.join("card1");
        write(&card1.join("device/vendor"), "0x1002\n");
        write(&card1.join("device/device"), "0x73bf\n");
        fs::create_dir_all(card1.join("device/drm/renderD129")).unwrap();

        let card2 = paths.drm_root.join("card2");
        write(&card2.join("device/vendor"), "0x8086\n");
        write(&card2.join("device/device"), "0x9bc5\n");

        let result = collect_graphics(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 3);
        assert_eq!(result.evidence[0].state["render_node_count"], 1);
        assert_eq!(result.evidence[0].state["render_node_present"], true);
        assert_eq!(result.evidence[1].state["render_node_count"], 1);
        assert_eq!(result.evidence[1].state["render_node_present"], true);
        assert_eq!(result.evidence[2].state["render_node_count"], 0);
        assert_eq!(result.evidence[2].state["render_node_present"], false);
    }

    #[test]
    fn display_collector_records_connected_zero_modes_and_bounded_edid_metadata() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let connector = paths.drm_root.join("card0-HDMI-A-1");
        write(&connector.join("status"), "connected\n");
        write(&connector.join("enabled"), "enabled\n");
        write(&connector.join("modes"), "\n");
        write(&connector.join("edid"), "raw-edid-must-not-be-persisted");

        let result = collect_displays(&paths);

        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        let state = result.evidence[0].state.as_object().unwrap();
        assert_eq!(state["status"], "connected");
        assert_eq!(state["usable_mode_count"], 0);
        assert_eq!(state["has_usable_modes"], false);
        assert_eq!(state["edid_present"], true);
        assert_eq!(state["edid_byte_count"], 30);
        let serialized = result.evidence[0].state.to_string();
        assert!(!serialized.contains("raw-edid-must-not-be-persisted"));
    }

    #[test]
    fn display_collector_handles_multiple_connectors_and_missing_metadata_as_degraded() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let connected = paths.drm_root.join("card0-DP-1");
        write(&connected.join("status"), "connected\n");
        write(&connected.join("modes"), "2560x1440\n1920x1080\n");

        let degraded = paths.drm_root.join("card0-HDMI-A-1");
        fs::create_dir_all(&degraded).unwrap();

        let result = collect_displays(&paths);

        assert!(!result.complete);
        assert_eq!(result.status.as_deref(), Some("partial-display-metadata"));
        assert_eq!(result.evidence.len(), 2);
        assert_eq!(result.evidence[0].subject, "display:card0-DP-1");
        assert_eq!(result.evidence[0].state["usable_mode_count"], 2);
        assert_eq!(result.evidence[0].state["has_usable_modes"], true);
        assert_eq!(result.evidence[0].state["edid_present"], false);
        assert_eq!(result.evidence[1].subject, "display:card0-HDMI-A-1");
        assert_eq!(result.evidence[1].state["edid_present"], false);
    }

    #[test]
    fn network_collector_omits_address_and_ip_data() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let interface = paths.net_root.join("eno1");
        write(&interface.join("operstate"), "up\n");
        write(&interface.join("carrier"), "1\n");
        write(&interface.join("speed"), "1000\n");
        write(&interface.join("address"), "aa:bb:cc:dd:ee:ff\n");

        let result = collect_network(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("1000"));
        assert!(!serialized.contains("aa:bb:cc:dd:ee:ff"));
        assert!(!serialized.contains("address"));
        assert!(!serialized.contains("ip"));
    }

    #[test]
    fn network_collector_excludes_transient_virtual_interfaces() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        fs::create_dir_all(&paths.net_root).unwrap();

        let physical_target = root
            .path()
            .join("sys/devices/pci0000:00/0000:00:01.0/net/eno1");
        write(&physical_target.join("operstate"), "up\n");
        std::os::unix::fs::symlink(&physical_target, paths.net_root.join("eno1")).unwrap();

        let virtual_target = root.path().join("sys/devices/virtual/net/veth1234");
        write(&virtual_target.join("operstate"), "up\n");
        std::os::unix::fs::symlink(&virtual_target, paths.net_root.join("veth1234")).unwrap();

        let result = collect_network(&paths);
        assert_eq!(result.evidence.len(), 1);
        assert_eq!(result.evidence[0].subject, "network:eno1");
    }

    #[test]
    fn power_collector_omits_serial_and_reports_health_shape() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let battery = paths.power_root.join("BAT0");
        write(&battery.join("type"), "Battery\n");
        write(&battery.join("status"), "Discharging\n");
        write(&battery.join("capacity"), "82\n");
        write(&battery.join("cycle_count"), "231\n");
        write(&battery.join("serial_number"), "must-not-be-read\n");

        let result = collect_power(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("82"));
        assert!(serialized.contains("231"));
        assert!(!serialized.contains("must-not-be-read"));
        assert!(!serialized.contains("serial"));
    }

    #[test]
    fn thermal_collector_reports_bounded_zone_temperature() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let zone = paths.thermal_root.join("thermal_zone0");
        write(&zone.join("type"), "x86_pkg_temp\n");
        write(&zone.join("temp"), "47500\n");

        let result = collect_thermal(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        assert_eq!(result.evidence[0].state["temperature_millicelsius"], 47500);
    }

    #[test]
    fn resource_pressure_parser_keeps_only_bounded_averages() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        write(
            &paths.pressure_root.join("cpu"),
            "some avg10=0.12 avg60=0.34 avg300=0.56 total=999999\n",
        );
        write(
            &paths.pressure_root.join("memory"),
            "some avg10=1.00 avg60=2.00 avg300=3.00 total=123\nfull avg10=0.10 avg60=0.20 avg300=0.30 total=456\n",
        );
        write(
            &paths.pressure_root.join("io"),
            "some avg10=4.00 avg60=5.00 avg300=6.00 total=789\n",
        );

        let result = collect_resource_pressure(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 3);
        let serialized = preview_to_json(&[result]).to_string();
        assert!(serialized.contains("some_avg10"));
        assert!(serialized.contains("full_avg300"));
        assert!(!serialized.contains("999999"));
        assert!(!serialized.contains("\"total\""));
    }

    #[test]
    fn usb_collector_aggregates_structural_identity_without_serials() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        for name in ["1-1", "2-1"] {
            let device = paths.usb_root.join(name);
            write(&device.join("idVendor"), "046d\n");
            write(&device.join("idProduct"), "c534\n");
            write(&device.join("bDeviceClass"), "00\n");
            write(&device.join("manufacturer"), "Example Corp\n");
            write(&device.join("product"), "USB Receiver\n");
            write(&device.join("serial"), "must-not-be-read\n");
        }

        let result = collect_usb_peripherals(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        assert_eq!(result.evidence[0].state["count"], 2);
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("046d"));
        assert!(serialized.contains("USB Receiver"));
        assert!(!serialized.contains("must-not-be-read"));
        assert!(!serialized.contains("serial"));
    }

    #[test]
    fn filesystem_collector_classifies_mounts_without_storing_paths() {
        let text = "36 25 259:2 / / rw,relatime - ext4 /dev/nvme0n1p2 rw\n\
40 36 8:1 / /run/media/synthetic/Backup rw,nosuid - ext4 /dev/sda1 rw\n\
41 36 0:28 / /run/user/1000 rw,nosuid - tmpfs tmpfs rw\n";

        let result = collect_filesystems_from_mountinfo(text);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 2);
        let serialized = preview_to_json(&[result]).to_string();
        assert!(serialized.contains("\"root\""));
        assert!(serialized.contains("\"removable\""));
        assert!(!serialized.contains("/run/media/synthetic/Backup"));
        assert!(!serialized.contains("/dev/sda1"));
        assert!(!serialized.contains("/run/user/1000"));
    }

    #[test]
    fn f09_session_environment_canary_is_not_published() {
        let values = BTreeMap::from([
            (
                "XDG_CURRENT_DESKTOP".to_owned(),
                "f09-env-canary".to_owned(),
            ),
            ("XDG_SESSION_TYPE".to_owned(), "f09-env-canary".to_owned()),
            ("KDE_FULL_SESSION".to_owned(), "true".to_owned()),
        ]);
        let result = collect_desktop_session(&values);
        assert!(!preview_to_json(&[result])
            .to_string()
            .contains("f09-env-canary"));
    }

    #[test]
    fn desktop_session_retains_unavailable_field_shapes_without_environment_values() {
        let values = BTreeMap::from([
            ("XDG_CURRENT_DESKTOP".to_owned(), "KDE".to_owned()),
            ("XDG_SESSION_DESKTOP".to_owned(), "KDE".to_owned()),
            ("XDG_SESSION_TYPE".to_owned(), "wayland".to_owned()),
            ("DESKTOP_SESSION".to_owned(), "plasma".to_owned()),
            ("KDE_SESSION_VERSION".to_owned(), "6".to_owned()),
            ("USER".to_owned(), "must-not-be-read".to_owned()),
            ("HOSTNAME".to_owned(), "must-not-be-read".to_owned()),
            ("SSH_AUTH_SOCK".to_owned(), "must-not-be-read".to_owned()),
        ]);

        let result = collect_desktop_session(&values);
        assert!(!result.complete);
        assert_eq!(
            result.status.as_deref(),
            Some("environment-values-not-collected")
        );
        let serialized = result.evidence[0].state.to_string();
        assert!(!serialized.contains("wayland"));
        assert!(!serialized.contains("KDE"));
        assert!(result.evidence[0]
            .state
            .as_object()
            .unwrap()
            .values()
            .all(Value::is_null));
        assert!(!serialized.contains("must-not-be-read"));
        assert!(!serialized.contains("USER"));
        assert!(!serialized.contains("HOSTNAME"));
    }

    #[test]
    fn display_collector_avoids_edid_and_reports_connector_shape() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let connector = paths.drm_root.join("card0-DP-1");
        write(&connector.join("status"), "connected\n");
        write(&connector.join("enabled"), "enabled\n");
        write(&connector.join("modes"), "2560x1440\n1920x1080\n");
        write(&connector.join("edid"), "must-not-be-read\n");

        let result = collect_displays(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("2560x1440"));
        assert!(!serialized.contains("must-not-be-read"));
        assert_eq!(result.evidence[0].state["edid_present"], true);
    }

    #[test]
    fn desktop_session_rejects_unbounded_or_control_character_values() {
        let values = BTreeMap::from([
            ("XDG_CURRENT_DESKTOP".to_owned(), "KDE".to_owned()),
            ("XDG_SESSION_TYPE".to_owned(), "x".repeat(200)),
            ("DESKTOP_SESSION".to_owned(), "bad\nvalue".to_owned()),
        ]);

        let result = collect_desktop_session(&values);
        let serialized = result.evidence[0].state.to_string();
        assert!(!serialized.contains("KDE"));
        assert!(!serialized.contains(&"x".repeat(50)));
        assert!(!serialized.contains("bad"));
        assert!(!result.complete);
    }

    #[test]
    fn audio_collector_omits_device_serials() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let card = paths.sound_root.join("card0");
        write(&card.join("id"), "NVidia\n");
        write(&card.join("device/serial"), "must-not-be-read\n");

        let result = collect_audio(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("NVidia"));
        assert!(!serialized.contains("must-not-be-read"));
        assert!(!serialized.contains("serial"));
    }

    #[test]
    fn input_collector_records_name_and_modalias_without_unique_identity() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        let event = paths.input_root.join("event4");
        write(&event.join("device/name"), "Example Keyboard\n");
        write(
            &event.join("device/modalias"),
            "input:b0003v1234p5678e0001\n",
        );
        write(&event.join("device/uniq"), "must-not-be-read\n");

        let result = collect_input_peripherals(&paths);
        assert!(result.complete);
        assert_eq!(result.evidence.len(), 1);
        let serialized = result.evidence[0].state.to_string();
        assert!(serialized.contains("Example Keyboard"));
        assert!(serialized.contains("v1234p5678"));
        assert!(!serialized.contains("must-not-be-read"));
        assert!(!serialized.contains("uniq"));
    }

    #[test]
    fn input_identity_is_stable_across_event_number_changes() {
        let root = tempdir().unwrap();
        let paths = fixture_paths(root.path());
        for event_name in ["event4", "event9"] {
            let event = paths.input_root.join(event_name);
            write(&event.join("device/name"), "Example Keyboard\n");
            write(
                &event.join("device/modalias"),
                "input:b0003v1234p5678e0001\n",
            );
        }

        let result = collect_input_peripherals(&paths);
        assert_eq!(result.evidence.len(), 1);
        assert_eq!(result.evidence[0].state["count"], 2);
        assert!(result.evidence[0].subject.starts_with("input:"));
        assert!(!result.evidence[0].subject.contains("event"));
    }

    #[test]
    fn service_reliability_parser_keeps_only_unit_and_states() {
        let result = collect_user_service_failures_from_text(
            "example.service loaded failed failed Secret description text here\n\
helper.timer loaded failed failed Another description\n",
        );

        assert!(result.complete);
        assert_eq!(result.evidence.len(), 2);
        let serialized = serde_json::to_string(&preview_to_json(&[result])).unwrap();
        assert!(serialized.contains("example.service"));
        assert!(serialized.contains("failed"));
        assert!(!serialized.contains("Secret description"));
        assert!(!serialized.contains("Another description"));
    }

    #[test]
    fn service_parser_accepts_optional_systemctl_failure_marker() {
        let result = collect_user_service_failures_from_text(
            "● example.service loaded failed failed ignored description\n",
        );
        assert_eq!(result.evidence.len(), 1);
        assert_eq!(result.evidence[0].state["unit"], "example.service");
    }

    #[test]
    fn system_service_parser_uses_separate_collector_identity() {
        let result = collect_system_service_failures_from_text(
            "NetworkManager.service loaded failed failed ignored description\n",
        );
        assert_eq!(result.collector_id, "core-system-services");
        assert_eq!(result.evidence.len(), 1);
        assert_eq!(result.evidence[0].state["unit"], "NetworkManager.service");
        assert!(!result.evidence[0]
            .state
            .to_string()
            .contains("ignored description"));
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
