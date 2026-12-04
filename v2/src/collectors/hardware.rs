//! Bounded Core hardware facts. Structural topology is not permanent physical identity.
use super::core::{CoreCollectorResult, CoreEvidence, CorePaths};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};
const CAP: u64 = 65_536;
const MAX_ENTRIES: usize = 256;
fn reason(e: &io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::PermissionDenied => "permission_denied",
        io::ErrorKind::NotFound => "unavailable",
        io::ErrorKind::InvalidData => "malformed",
        _ => "unavailable",
    }
}
fn error(s: &str) -> io::Error {
    io::Error::new(
        if s == "malformed" {
            io::ErrorKind::InvalidData
        } else {
            io::ErrorKind::PermissionDenied
        },
        "hardware-source-unavailable",
    )
}
// Fixed source paths grant only their proc/sys subtree. A class alias may resolve
// within the same approved sys tree, never to an unrelated filesystem root.
fn base(path: &Path) -> PathBuf {
    let mut p = path.to_path_buf();
    loop {
        if p.file_name().is_some_and(|n| n == "sys" || n == "proc") {
            return p;
        }
        if !p.pop() {
            break;
        }
    }
    path.parent().unwrap_or(path).to_path_buf()
}
fn resolve(path: &Path, root: &Path) -> io::Result<PathBuf> {
    let p = path.canonicalize()?;
    if !p.starts_with(root) {
        return Err(error("denied"));
    }
    Ok(p)
}
fn text(path: &Path, root: &Path, cap: u64) -> io::Result<String> {
    let resolved = resolve(path, root)?;
    let parent = resolved.parent().ok_or_else(|| error("denied"))?;
    let dir = crate::source_capture::open_directory(
        root,
        parent.strip_prefix(root).map_err(|_| error("denied"))?,
    )?;
    let pinned = PathBuf::from(format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        dir.as_raw_fd()
    ))
    .join(resolved.file_name().ok_or_else(|| error("denied"))?);
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(pinned)?;
    if !file.metadata()?.is_file() {
        return Err(error("denied"));
    }
    let before = file.metadata()?;
    let mut bytes = Vec::new();
    (&file).take(cap + 1).read_to_end(&mut bytes)?;
    let reopened_dir = crate::source_capture::open_directory(
        root,
        parent.strip_prefix(root).map_err(|_| error("denied"))?,
    )?;
    let reopened = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(
            PathBuf::from(format!(
                "/proc/{}/fd/{}",
                std::process::id(),
                reopened_dir.as_raw_fd()
            ))
            .join(resolved.file_name().ok_or_else(|| error("denied"))?),
        )?;
    let after = file.metadata()?;
    let current = reopened.metadata()?;
    if before.dev() != after.dev()
        || before.ino() != after.ino()
        || before.mtime() != after.mtime()
        || before.mtime_nsec() != after.mtime_nsec()
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
        || before.dev() != current.dev()
        || before.ino() != current.ino()
        || dir.metadata()?.ino() != reopened_dir.metadata()?.ino()
    {
        return Err(error("denied"));
    }
    if bytes.len() as u64 > cap || resolve(path, root)? != resolved {
        return Err(error("malformed"));
    }
    let s = String::from_utf8(bytes).map_err(|_| error("malformed"))?;
    let s = s.trim();
    if s.is_empty() {
        return Err(error("malformed"));
    }
    Ok(s.to_owned())
}
fn label(s: String) -> io::Result<String> {
    if s.len() > 512 || s.chars().any(char::is_control) {
        Err(error("malformed"))
    } else {
        Ok(s)
    }
}
fn entries(path: &Path, root: &Path) -> (Vec<PathBuf>, bool) {
    entries_hook(path, root, || {})
}
fn entries_hook(path: &Path, root: &Path, hook: impl FnOnce()) -> (Vec<PathBuf>, bool) {
    let Ok(p) = resolve(path, root) else {
        return (Vec::new(), false);
    };
    let Ok(dir) =
        crate::source_capture::open_directory(root, p.strip_prefix(root).unwrap_or(Path::new("")))
    else {
        return (Vec::new(), false);
    };
    let before = dir.metadata().ok();
    hook();
    let Ok(iter) = fs::read_dir(format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        dir.as_raw_fd()
    )) else {
        return (Vec::new(), false);
    };
    let mut out = Vec::new();
    let mut complete = true;
    for item in iter.take(MAX_ENTRIES + 1) {
        match item {
            Ok(e) => {
                if out.len() == MAX_ENTRIES {
                    complete = false;
                    break;
                }
                out.push(path.join(e.file_name()))
            }
            Err(_) => complete = false,
        }
    }
    let current = resolve(path, root)
        .ok()
        .and_then(|p| crate::source_capture::open_directory(root, p.strip_prefix(root).ok()?).ok())
        .and_then(|d| d.metadata().ok());
    if !before
        .zip(current)
        .is_some_and(|(a, b)| a.dev() == b.dev() && a.ino() == b.ino())
    {
        complete = false;
    }
    out.sort();
    (out, complete)
}
#[derive(Default)]
struct Observation {
    sources: Map<String, Value>,
    complete: bool,
}
impl Observation {
    fn new() -> Self {
        Self {
            sources: Map::new(),
            complete: true,
        }
    }
    fn source(&mut self, key: &str, status: &str, required: bool) {
        self.sources.insert(key.into(), json!(status));
        if required && status != "observed" && status != "verified_absent" {
            self.complete = false
        }
    }
    fn field(
        &mut self,
        state: &mut Map<String, Value>,
        field: &str,
        path: &Path,
        root: &Path,
        required: bool,
    ) {
        match text(path, root, CAP).and_then(label) {
            Ok(v) => {
                state.insert(field.into(), json!(v));
                self.source(field, "observed", required)
            }
            Err(e) => {
                self.source(
                    field,
                    if !required && e.kind() == io::ErrorKind::NotFound {
                        "unsupported"
                    } else {
                        reason(&e)
                    },
                    required,
                );
                if e.kind() != io::ErrorKind::NotFound {
                    self.complete = false;
                }
            }
        }
    }
    fn number(
        &mut self,
        state: &mut Map<String, Value>,
        field: &str,
        path: &Path,
        root: &Path,
        required: bool,
    ) {
        match text(path, root, CAP).and_then(|s| s.parse::<u64>().map_err(|_| error("malformed"))) {
            Ok(v) => {
                state.insert(field.into(), json!(v));
                self.source(field, "observed", required)
            }
            Err(e) => {
                let status = if !required && e.kind() == io::ErrorKind::NotFound {
                    "unsupported"
                } else {
                    reason(&e)
                };
                self.source(field, status, required);
                if status != "unsupported" {
                    self.complete = false
                }
            }
        }
    }
    fn finish(self, state: &mut Map<String, Value>) {
        state.insert(
            "hardware_observation".into(),
            json!({"complete":self.complete,"sources":self.sources,"retained_fields":[]}),
        );
    }
}
fn result(id: &str, items: Vec<CoreEvidence>, complete: bool, status: &str) -> CoreCollectorResult {
    CoreCollectorResult {
        collector_id: id.into(),
        complete,
        status: if complete { None } else { Some(status.into()) },
        evidence: items,
    }
}
pub(crate) fn fingerprint(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p.as_bytes())
    }
    format!("component:{:x}", h.finalize())
}
fn identity(state: &mut Map<String, Value>, device: &Path, root: &Path, subject: &str) {
    let anchor = resolve(device, root).ok();
    let reference = fingerprint(&[
        &root.to_string_lossy(),
        &anchor
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| subject.to_owned()),
    ]);
    state.insert("component_ref".into(), json!(reference));
    state.insert(
        "identity_status".into(),
        json!(if anchor.is_some() {
            "structural_location"
        } else {
            "ambiguous"
        }),
    );
}
fn parse_cpu(s: &str, state: &mut Map<String, Value>, o: &mut Observation) {
    let mut records: Vec<BTreeMap<&str, &str>> = Vec::new();
    let mut row = BTreeMap::new();
    for l in s.lines().chain(std::iter::once("")) {
        if l.trim().is_empty() {
            if !row.is_empty() {
                records.push(std::mem::take(&mut row));
            }
            continue;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.trim() == "processor" && row.contains_key("processor") {
                records.push(std::mem::take(&mut row));
            }
            row.insert(k.trim(), v.trim());
        }
    }
    let cpus: Vec<_> = records
        .iter()
        .filter(|r| r.contains_key("processor"))
        .collect();
    let mut indices = BTreeSet::new();
    let mut valid = !cpus.is_empty();
    for r in &cpus {
        match r["processor"].parse::<u64>() {
            Ok(n) => valid &= indices.insert(n),
            Err(_) => valid = false,
        }
    }
    if cpus.iter().any(|r| {
        !["model name", "Processor"]
            .iter()
            .any(|k| r.get(k).is_some_and(|v| !v.is_empty()))
            && !records
                .iter()
                .any(|g| g.get("Hardware").is_some_and(|v| !v.is_empty()))
    }) {
        valid = false;
    }
    let models: BTreeSet<_> = records
        .iter()
        .filter_map(|r| {
            ["model name", "Hardware", "Processor"]
                .iter()
                .find_map(|k| r.get(k).copied())
        })
        .filter(|v| !v.is_empty() && v.len() <= 512 && !v.chars().any(char::is_control))
        .collect();
    if let Some(m) = models.first() {
        state.insert("cpu_model".into(), json!(m));
        state.insert(
            "cpu_models".into(),
            json!(models.iter().take(256).collect::<Vec<_>>()),
        );
    }
    if valid {
        state.insert("logical_processors".into(), json!(indices.len()));
    }
    o.source(
        "cpu",
        if valid && !models.is_empty() {
            "observed"
        } else {
            "malformed"
        },
        true,
    );
    state.insert("architecture".into(), json!(std::env::consts::ARCH));
    let topology: Option<Vec<_>> = cpus
        .iter()
        .map(|r| {
            Some((
                r.get("physical id")?.parse::<u64>().ok()?,
                r.get("core id")?.parse::<u64>().ok()?,
            ))
        })
        .collect();
    if let Some(topology) = topology.filter(|_| valid) {
        let cores: BTreeSet<_> = topology.iter().copied().collect();
        let sockets: BTreeSet<_> = topology.iter().map(|p| p.0).collect();
        state.insert("physical_cores".into(), json!(cores.len()));
        state.insert("sockets".into(), json!(sockets.len()));
        o.source("cpu_topology", "observed", false);
    } else {
        let supplied = cpus
            .iter()
            .any(|r| r.contains_key("physical id") || r.contains_key("core id"));
        o.source(
            "cpu_topology",
            if supplied { "malformed" } else { "unsupported" },
            supplied,
        );
    }
    let allow = [
        "sse2", "sse4_1", "sse4_2", "avx", "avx2", "avx512f", "aes", "sha_ni", "vmx", "svm",
        "neon", "asimd", "sve", "sve2", "fp",
    ];
    let features: Option<Vec<BTreeSet<&str>>> = cpus
        .iter()
        .map(|r| {
            r.get("flags")
                .or_else(|| r.get("Features"))
                .map(|s| s.split_whitespace().filter(|f| allow.contains(f)).collect())
        })
        .collect();
    if let Some(v) = features.filter(|v| valid && !v.is_empty()) {
        let common = v
            .iter()
            .skip(1)
            .fold(v[0].clone(), |a, b| a.intersection(b).copied().collect());
        state.insert("instruction_capabilities".into(), json!(common));
        state.insert(
            "virtualization_capable".into(),
            json!(v.iter().all(|f| f.contains("vmx") || f.contains("svm"))),
        );
        o.source("cpu_capabilities", "observed", false);
    } else {
        o.source("cpu_capabilities", "unsupported", false);
    }
}
pub fn hardware(paths: &CorePaths) -> CoreCollectorResult {
    let mut state = Map::new();
    let mut o = Observation::new();
    match text(&paths.cpuinfo, &base(&paths.cpuinfo), 1_048_576) {
        Ok(s) => parse_cpu(&s, &mut state, &mut o),
        Err(e) => o.source("cpu", reason(&e), true),
    }
    match text(&paths.meminfo, &base(&paths.meminfo), CAP) {
        Ok(s) => {
            let totals: Vec<_> = s
                .lines()
                .filter_map(|l| l.split_once(':'))
                .filter(|(k, _)| *k == "MemTotal")
                .collect();
            let value = if totals.len() == 1 {
                let p: Vec<_> = totals[0].1.split_whitespace().collect();
                if p.len() == 2 && p[1] == "kB" {
                    p[0].parse::<u64>().ok().filter(|n| *n > 0)
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(n) = value {
                state.insert("memory_total_kib".into(), json!(n));
                state.insert("memory_capacity_basis".into(), json!("os_visible"));
                o.source("memory", "observed", true)
            } else {
                o.source("memory", "malformed", true)
            }
        }
        Err(e) => o.source("memory", reason(&e), true),
    }
    let root = base(&paths.dmi_root);
    let mut platform = false;
    for (field, file) in [
        ("system_vendor", "sys_vendor"),
        ("product_name", "product_name"),
        ("product_version", "product_version"),
        ("board_vendor", "board_vendor"),
        ("board_name", "board_name"),
        ("bios_vendor", "bios_vendor"),
        ("bios_version", "bios_version"),
        ("bios_date", "bios_date"),
    ] {
        o.field(&mut state, field, &paths.dmi_root.join(file), &root, false);
        platform |= state.contains_key(field);
    }
    o.source(
        "platform",
        if platform {
            "observed"
        } else if !paths.dmi_root.exists() {
            "unsupported"
        } else {
            "unavailable"
        },
        true,
    );
    state.insert(
        "component_ref".into(),
        json!(fingerprint(&["hardware", &root.to_string_lossy()])),
    );
    state.insert("identity_status".into(), json!("scope_location"));
    let complete = o.complete;
    o.finish(&mut state);
    result(
        "core-hardware",
        vec![CoreEvidence {
            subject: "system:hardware".into(),
            state: Value::Object(state),
        }],
        complete,
        "partial:hardware-sources",
    )
}
pub fn graphics(paths: &CorePaths) -> CoreCollectorResult {
    let root = base(&paths.drm_root);
    let (drm_entries, mut complete) = entries(&paths.drm_root, &root);
    if !paths.drm_root.exists() {
        return result("core-graphics", vec![], false, "drm-root-unavailable");
    }
    let cards: Vec<_> = drm_entries
        .iter()
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(super::core::is_drm_card_name)
        })
        .collect();
    let mut evidence = Vec::new();
    let enumeration_complete = complete;
    for card in &cards {
        let Some(name) = card.file_name().and_then(|s| s.to_str()) else {
            complete = false;
            continue;
        };
        let device = card.join("device");
        let mut state = Map::new();
        let mut o = Observation::new();
        state.insert("name".into(), json!(name));
        identity(&mut state, &device, &root, name);
        o.source(
            "component_anchor",
            if resolve(&device, &root).is_ok() {
                "observed"
            } else {
                "unavailable"
            },
            false,
        );
        for (field, file) in [
            ("vendor_id", "vendor"),
            ("device_id", "device"),
            ("subsystem_vendor_id", "subsystem_vendor"),
            ("subsystem_device_id", "subsystem_device"),
        ] {
            o.field(
                &mut state,
                field,
                &device.join(file),
                &root,
                matches!(field, "vendor_id" | "device_id"),
            );
        }
        let driver = device.join("driver");
        match fs::symlink_metadata(&driver) {
            Ok(m) if m.file_type().is_symlink() => match resolve(&driver, &root) {
                Ok(p) => {
                    if let Some(v) = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .and_then(|s| label(s.into()).ok())
                    {
                        state.insert("driver".into(), json!(v));
                        state.insert("driver_bound".into(), json!(true));
                        o.source("driver", "observed", true)
                    } else {
                        o.source("driver", "malformed", true)
                    }
                }
                Err(e) => o.source("driver", reason(&e), true),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound && resolve(&device, &root).is_ok() => {
                state.insert("driver".into(), Value::Null);
                state.insert("driver_bound".into(), json!(false));
                o.source("driver", "verified_absent", true)
            }
            Err(e) => o.source("driver", reason(&e), true),
            _ => o.source("driver", "malformed", true),
        }
        // AMD exposes dedicated VRAM explicitly; absence is unsupported, never shared memory.
        o.number(
            &mut state,
            "dedicated_memory_bytes",
            &device.join("mem_info_vram_total"),
            &root,
            false,
        );
        let own_path = device.join("drm");
        let (own, own_complete) = entries(&own_path, &root);
        let own_absent = matches!(own_path.symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound)
            && resolve(&device, &root).is_ok();
        let mut render_count = 0;
        let mut render_complete = own_complete || own_absent;
        let mut basis = "device_metadata";
        for node in own.iter().filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(super::core::is_drm_render_node_name)
        }) {
            if resolve(node, &root).is_ok() {
                render_count += 1
            } else {
                render_complete = false
            }
        }
        if render_count == 0 {
            render_complete &= enumeration_complete;
            for node in drm_entries.iter().filter(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(super::core::is_drm_render_node_name)
            }) {
                if resolve(node, &root).is_err() {
                    render_complete = false;
                    continue;
                }
                match resolve(&node.join("device"), &root) {
                    Ok(p) => {
                        if resolve(&device, &root).ok().as_ref() == Some(&p) {
                            render_count += 1;
                        }
                    }
                    Err(e)
                        if e.kind() == io::ErrorKind::NotFound
                            && cards.len() == 1
                            && matches!(node.join("device").symlink_metadata(),Err(e) if e.kind()==io::ErrorKind::NotFound) =>
                    {
                        render_count += 1;
                        basis = "single_card_class";
                    }
                    Err(_) => render_complete = false,
                }
            }
        }
        if render_complete {
            state.insert("render_node_count".into(), json!(render_count));
            state.insert("render_node_present".into(), json!(render_count > 0));
            state.insert("render_node_basis".into(), json!(basis));
            o.source("render_nodes", "observed", true);
        } else {
            o.source("render_nodes", "unavailable", true);
        }
        complete &= o.complete;
        o.finish(&mut state);
        evidence.push(CoreEvidence {
            subject: format!("graphics:{name}"),
            state: Value::Object(state),
        });
    }
    result(
        "core-graphics",
        evidence,
        complete,
        "partial-device-metadata",
    )
}
pub fn storage(paths: &CorePaths) -> CoreCollectorResult {
    let root = base(&paths.block_root);
    let (devices, mut complete) = entries(&paths.block_root, &root);
    if !paths.block_root.exists() {
        return result("core-storage", vec![], false, "block-root-unavailable");
    }
    let mut evidence = Vec::new();
    for device in devices {
        if evidence.len() >= MAX_ENTRIES {
            complete = false;
            break;
        }
        let Some(name) = device.file_name().and_then(|s| s.to_str()) else {
            complete = false;
            continue;
        };
        if name.starts_with("loop") || name.starts_with("ram") {
            continue;
        }
        let mut state = Map::new();
        let mut o = Observation::new();
        state.insert("name".into(), json!(name));
        state.insert(
            "device_kind".into(),
            json!(if name.starts_with("dm-") || name.starts_with("md") {
                "logical"
            } else {
                "whole_device"
            }),
        );
        let anchor = resolve(&device.join("device"), &root).ok();
        o.source(
            "component_anchor",
            if anchor.is_some() {
                "observed"
            } else {
                "unavailable"
            },
            false,
        );
        let namespace_source = match device.join("nsid").symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => device.join("device/nsid"),
            _ => device.join("nsid"),
        };
        o.number(
            &mut state,
            "namespace_index",
            &namespace_source,
            &root,
            false,
        );
        let namespace = state
            .get("namespace_index")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0);
        let basis = anchor
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.into());
        state.insert(
            "location_ref".into(),
            json!(fingerprint(&[&root.to_string_lossy(), &basis])),
        );
        let slot = namespace
            .map(|n| format!("namespace:{n}"))
            .unwrap_or_else(|| format!("slot:{name}"));
        state.insert(
            "component_ref".into(),
            json!(fingerprint(&[&root.to_string_lossy(), &basis, &slot])),
        );
        state.insert(
            "identity_status".into(),
            json!(if namespace.is_some() && anchor.is_some() {
                "structural_namespace"
            } else {
                "ambiguous"
            }),
        );
        for (field, file) in [
            ("removable", "removable"),
            ("rotational", "queue/rotational"),
        ] {
            match text(&device.join(file), &root, CAP) {
                Ok(v) if v == "0" || v == "1" => {
                    state.insert(field.into(), json!(v == "1"));
                    o.source(field, "observed", true)
                }
                Ok(_) => o.source(field, "malformed", true),
                Err(e) => o.source(field, reason(&e), true),
            }
        }
        o.number(
            &mut state,
            "size_sectors_512",
            &device.join("size"),
            &root,
            true,
        );
        if let Some(n) = state.get("size_sectors_512").and_then(Value::as_u64) {
            if let Some(b) = n.checked_mul(512) {
                state.insert("size_bytes".into(), json!(b));
            } else {
                o.source("size_bytes", "malformed", true)
            }
        }
        for (field, file) in [("vendor", "device/vendor"), ("model", "device/model")] {
            o.field(&mut state, field, &device.join(file), &root, false)
        }
        let (children, children_ok) = entries(&device, &root);
        if !children_ok {
            o.source("partitions", "unavailable", true)
        } else {
            o.source("partitions", "observed", false)
        }
        let parent_ref = state["component_ref"].clone();
        let parent_location = state["location_ref"].clone();
        for child in children {
            if evidence.len() + 1 >= MAX_ENTRIES {
                complete = false;
                break;
            }
            match child.symlink_metadata() {
                Ok(m) if m.is_file() => continue,
                Ok(_) => {}
                Err(_) => {
                    complete = false;
                    continue;
                }
            }
            let partition = child.join("partition");
            match fs::symlink_metadata(&partition) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => {
                    complete = false;
                    continue;
                }
                Ok(_) => {}
            }
            let Some(child_name) = child.file_name().and_then(|s| s.to_str()) else {
                complete = false;
                continue;
            };
            let mut part = Map::new();
            let mut po = Observation::new();
            part.insert("name".into(), json!(child_name));
            part.insert("device_kind".into(), json!("partition"));
            part.insert("parent_component_ref".into(), parent_ref.clone());
            part.insert("parent_location_ref".into(), parent_location.clone());
            po.number(&mut part, "partition_number", &partition, &root, true);
            po.number(
                &mut part,
                "size_sectors_512",
                &child.join("size"),
                &root,
                true,
            );
            if let Some(b) = part
                .get("size_sectors_512")
                .and_then(Value::as_u64)
                .and_then(|n| n.checked_mul(512))
            {
                part.insert("size_bytes".into(), json!(b));
            } else {
                po.source("size_bytes", "malformed", true)
            }
            let number = part
                .get("partition_number")
                .map(Value::to_string)
                .unwrap_or_else(|| child_name.to_owned());
            part.insert(
                "component_ref".into(),
                json!(fingerprint(&[
                    parent_ref.as_str().unwrap_or("unknown"),
                    &number
                ])),
            );
            part.insert("identity_status".into(), json!("parent_location"));
            complete &= po.complete;
            po.finish(&mut part);
            evidence.push(CoreEvidence {
                subject: format!("storage:{name}:{child_name}"),
                state: Value::Object(part),
            });
        }
        complete &= o.complete;
        o.finish(&mut state);
        evidence.push(CoreEvidence {
            subject: format!("storage:{name}"),
            state: Value::Object(state),
        });
    }
    evidence.sort_by_key(|e| e.state["device_kind"] == "partition");
    result(
        "core-storage",
        evidence,
        complete,
        "partial-device-metadata",
    )
}

#[cfg(test)]
mod bounded_inventory_tests {
    use super::*;
    #[test]
    fn h05_directory_replacement_cannot_authorize_removal() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        let p = root.join("devices");
        fs::create_dir(&p).unwrap();
        let (_, complete) = entries_hook(&p, root, || {
            fs::rename(&p, root.join("retired")).unwrap();
            fs::create_dir(&p).unwrap();
        });
        assert!(!complete);
    }
    #[test]
    fn h05_enumeration_cap_is_incomplete() {
        let t = tempfile::tempdir().unwrap();
        for n in 0..MAX_ENTRIES + 1 {
            fs::create_dir(t.path().join(n.to_string())).unwrap();
        }
        let (v, complete) = entries(t.path(), t.path());
        assert!(!complete);
        assert_eq!(v.len(), MAX_ENTRIES);
    }
}
