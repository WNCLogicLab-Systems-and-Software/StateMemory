use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

pub const GAMING_PLATFORM_COLLECTOR_ID: &str = "gaming-platform";
pub const GAMING_PROTON_COLLECTOR_ID: &str = "gaming-proton";
pub const GAMING_WINE_COLLECTOR_ID: &str = "gaming-wine";
pub const GAMING_LIBRARY_COLLECTOR_ID: &str = "gaming-library";

pub const GAMING_PLATFORM_STATE_TYPE: &str = "gaming-platform";
pub const GAMING_RUNTIME_STATE_TYPE: &str = "gaming-runtime";
pub const GAMING_GAME_STATE_TYPE: &str = "gaming-game";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GamingEvidence {
    pub state_type: String,
    pub subject: String,
    pub state: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GamingCollectorResult {
    pub collector_id: String,
    pub complete: bool,
    pub status: Option<String>,
    pub evidence: Vec<GamingEvidence>,
}

#[derive(Debug, Clone)]
pub struct GamingPaths {
    pub home: PathBuf,
    pub path_search: Option<Vec<PathBuf>>,
}

impl Default for GamingPaths {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/home"));
        Self {
            home,
            path_search: None,
        }
    }
}

pub fn collect_gaming(paths: &GamingPaths) -> Vec<GamingCollectorResult> {
    vec![
        collect_steam_platforms(paths),
        collect_proton_runtimes(paths),
        collect_wine_compatibility(paths),
        collect_steam_library(paths),
    ]
}

pub fn collect_steam_platforms(paths: &GamingPaths) -> GamingCollectorResult {
    let mut evidence = Vec::new();

    let candidates = [
        (
            "native",
            paths.home.join(".local/share/Steam"),
            false,
            false,
        ),
        (
            "flatpak",
            paths
                .home
                .join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            true,
            false,
        ),
        (
            "snap",
            paths.home.join("snap/steam/common/.local/share/Steam"),
            false,
            true,
        ),
    ];

    for (pkg_type, path, is_flatpak, is_snap) in candidates {
        if path.is_dir() {
            evidence.push(GamingEvidence {
                state_type: GAMING_PLATFORM_STATE_TYPE.to_owned(),
                subject: format!("platform:steam:{pkg_type}"),
                state: json!({
                    "client": "steam",
                    "package_type": pkg_type,
                    "is_flatpak": is_flatpak,
                    "is_snap": is_snap,
                    "installed": true,
                }),
            });
        }
    }

    let complete = true;
    GamingCollectorResult {
        collector_id: GAMING_PLATFORM_COLLECTOR_ID.to_owned(),
        complete,
        status: if evidence.is_empty() {
            Some("steam-not-detected".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_proton_runtimes(paths: &GamingPaths) -> GamingCollectorResult {
    let mut evidence = Vec::new();

    let steam_roots = [
        paths.home.join(".local/share/Steam"),
        paths.home.join(".steam/root"),
        paths
            .home
            .join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ];

    let mut seen_names = BTreeMap::<String, PathBuf>::new();

    for steam_root in steam_roots {
        if !steam_root.is_dir() {
            continue;
        }

        // 1. Check compatibilitytools.d
        let compat_dir = steam_root.join("compatibilitytools.d");
        if let Ok(entries) = fs::read_dir(&compat_dir) {
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if path.is_dir() {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        seen_names.entry(name.to_owned()).or_insert(path);
                    }
                }
            }
        }

        // 2. Check steamapps/common for Proton installs
        let common_dir = steam_root.join("steamapps/common");
        if let Ok(entries) = fs::read_dir(&common_dir) {
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if path.is_dir() {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        if name.starts_with("Proton") || name.starts_with("GE-Proton") {
                            seen_names.entry(name.to_owned()).or_insert(path);
                        }
                    }
                }
            }
        }
    }

    for (name, _path) in seen_names {
        evidence.push(GamingEvidence {
            state_type: GAMING_RUNTIME_STATE_TYPE.to_owned(),
            subject: format!("runtime:proton:{name}"),
            state: json!({
                "name": name,
                "runtime_type": "proton",
                "available": true,
            }),
        });
    }

    GamingCollectorResult {
        collector_id: GAMING_PROTON_COLLECTOR_ID.to_owned(),
        complete: true,
        status: if evidence.is_empty() {
            Some("no-proton-runtimes-detected".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn collect_wine_compatibility(paths: &GamingPaths) -> GamingCollectorResult {
    let mut evidence = Vec::new();

    let search_dirs = paths.path_search.clone().unwrap_or_else(|| {
        std::env::var_os("PATH")
            .map(|val| std::env::split_paths(&val).collect())
            .unwrap_or_default()
    });

    let mut wine_found = false;
    for dir in search_dirs {
        let candidate = dir.join("wine");
        if candidate.is_file() {
            wine_found = true;
            break;
        }
    }

    if wine_found {
        evidence.push(GamingEvidence {
            state_type: GAMING_RUNTIME_STATE_TYPE.to_owned(),
            subject: "runtime:wine".to_owned(),
            state: json!({
                "name": "wine",
                "runtime_type": "wine",
                "available": true,
            }),
        });
    }

    let lutris = paths.home.join(".local/share/lutris").is_dir();
    let bottles = paths.home.join(".var/app/com.usebottles.bottles").is_dir()
        || paths.home.join(".local/share/bottles").is_dir();
    let heroic = paths.home.join(".config/heroic").is_dir();

    if lutris || bottles || heroic {
        evidence.push(GamingEvidence {
            state_type: GAMING_PLATFORM_STATE_TYPE.to_owned(),
            subject: "platform:wine-managers".to_owned(),
            state: json!({
                "lutris_present": lutris,
                "bottles_present": bottles,
                "heroic_present": heroic,
            }),
        });
    }

    GamingCollectorResult {
        collector_id: GAMING_WINE_COLLECTOR_ID.to_owned(),
        complete: true,
        status: if evidence.is_empty() {
            Some("wine-stack-not-detected".to_owned())
        } else {
            None
        },
        evidence,
    }
}

pub fn parse_appmanifest(content: &str) -> Option<(String, String, String)> {
    let mut appid = None;
    let mut name = None;
    let mut installdir = None;

    for line in content.lines() {
        let trimmed = line.trim();
        let parts: Vec<&str> = trimmed
            .split('"')
            .filter(|s| !s.trim().is_empty())
            .collect();
        if parts.len() >= 2 {
            match parts[0].to_ascii_lowercase().as_str() {
                "appid" => appid = Some(parts[1].trim().to_string()),
                "name" => name = Some(parts[1].trim().to_string()),
                "installdir" => installdir = Some(parts[1].trim().to_string()),
                _ => {}
            }
        }
    }

    if let (Some(id), Some(n)) = (appid, name) {
        Some((id, n, installdir.unwrap_or_default()))
    } else {
        None
    }
}

pub fn collect_steam_library(paths: &GamingPaths) -> GamingCollectorResult {
    let mut evidence = Vec::new();

    let steam_roots = [
        paths.home.join(".local/share/Steam"),
        paths.home.join(".steam/root"),
        paths
            .home
            .join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ];

    let mut seen_appids = std::collections::BTreeSet::new();

    for steam_root in steam_roots {
        let steamapps = steam_root.join("steamapps");
        if !steamapps.is_dir() {
            continue;
        }

        if let Ok(entries) = fs::read_dir(&steamapps) {
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if let Some(filename) = path.file_name().and_then(|f| f.to_str()) {
                    if filename.starts_with("appmanifest_") && filename.ends_with(".acf") {
                        if let Ok(content) = fs::read_to_string(&path) {
                            if let Some((appid, title, install_dir)) = parse_appmanifest(&content) {
                                if seen_appids.insert(appid.clone()) {
                                    let compat_version_path = steamapps
                                        .join("compatdata")
                                        .join(&appid)
                                        .join("version");
                                    let proton_version = if compat_version_path.is_file() {
                                        fs::read_to_string(&compat_version_path)
                                            .map(|v| v.trim().to_string())
                                            .ok()
                                    } else {
                                        None
                                    };

                                    evidence.push(GamingEvidence {
                                        state_type: GAMING_GAME_STATE_TYPE.to_owned(),
                                        subject: format!("game:steam:{appid}"),
                                        state: json!({
                                            "appid": appid,
                                            "title": title,
                                            "install_dir": install_dir,
                                            "proton_version": proton_version,
                                            "platform": "steam",
                                            "installed": true,
                                        }),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    GamingCollectorResult {
        collector_id: GAMING_LIBRARY_COLLECTOR_ID.to_owned(),
        complete: true,
        status: if evidence.is_empty() {
            Some("no-steam-games-detected".to_owned())
        } else {
            None
        },
        evidence,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn collect_gaming_detects_native_steam_and_proton_without_private_library_data() {
        let root = tempdir().unwrap();
        let home = root.path().join("user");
        let steam = home.join(".local/share/Steam");
        let proton = steam.join("steamapps/common/Proton 9.0");
        let custom_proton = steam.join("compatibilitytools.d/GE-Proton8-25");
        fs::create_dir_all(&proton).unwrap();
        fs::create_dir_all(&custom_proton).unwrap();

        // Also add a game directory to verify it is NOT collected
        let game = steam.join("steamapps/common/Secret Game");
        fs::create_dir_all(&game).unwrap();

        let paths = GamingPaths {
            home,
            path_search: Some(Vec::new()),
        };

        let results = collect_gaming(&paths);
        assert_eq!(results.len(), 4);

        let platform_result = &results[0];
        assert_eq!(platform_result.collector_id, GAMING_PLATFORM_COLLECTOR_ID);
        assert_eq!(platform_result.evidence.len(), 1);
        assert_eq!(platform_result.evidence[0].subject, "platform:steam:native");

        let proton_result = &results[1];
        assert_eq!(proton_result.collector_id, GAMING_PROTON_COLLECTOR_ID);
        assert_eq!(proton_result.evidence.len(), 2);
        let subjects = proton_result
            .evidence
            .iter()
            .map(|e| e.subject.as_str())
            .collect::<Vec<_>>();
        assert!(subjects.contains(&"runtime:proton:Proton 9.0"));
        assert!(subjects.contains(&"runtime:proton:GE-Proton8-25"));

        // Verify privacy: no game titles in proton result
        let serialized = serde_json::to_string(&proton_result.evidence).unwrap();
        assert!(!serialized.contains("Secret Game"));
    }

    #[test]
    fn collect_gaming_detects_flatpak_steam_and_wine_manager() {
        let root = tempdir().unwrap();
        let home = root.path().join("user");
        let flatpak_steam = home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam");
        let heroic = home.join(".config/heroic");
        fs::create_dir_all(&flatpak_steam).unwrap();
        fs::create_dir_all(&heroic).unwrap();

        let bin_dir = root.path().join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::write(bin_dir.join("wine"), "mock-wine").unwrap();

        let paths = GamingPaths {
            home,
            path_search: Some(vec![bin_dir]),
        };

        let results = collect_gaming(&paths);
        assert_eq!(results.len(), 4);

        let platform_result = &results[0];
        assert_eq!(
            platform_result.evidence[0].subject,
            "platform:steam:flatpak"
        );

        let wine_result = &results[2];
        assert_eq!(wine_result.evidence.len(), 2);
        assert_eq!(wine_result.evidence[0].subject, "runtime:wine");
        assert_eq!(wine_result.evidence[1].subject, "platform:wine-managers");
        assert_eq!(
            wine_result.evidence[1].state["heroic_present"],
            Value::Bool(true)
        );
    }

    #[test]
    fn collect_gaming_handles_clean_environment_with_bounded_statuses() {
        let root = tempdir().unwrap();
        let paths = GamingPaths {
            home: root.path().join("empty_home"),
            path_search: Some(Vec::new()),
        };

        let results = collect_gaming(&paths);
        assert_eq!(results.len(), 4);
        assert_eq!(results[0].status.as_deref(), Some("steam-not-detected"));
        assert_eq!(
            results[1].status.as_deref(),
            Some("no-proton-runtimes-detected")
        );
        assert_eq!(
            results[2].status.as_deref(),
            Some("wine-stack-not-detected")
        );
        assert_eq!(
            results[3].status.as_deref(),
            Some("no-steam-games-detected")
        );
        assert!(results[0].evidence.is_empty());
        assert!(results[1].evidence.is_empty());
        assert!(results[2].evidence.is_empty());
        assert!(results[3].evidence.is_empty());
    }

    #[test]
    fn collect_steam_library_parses_manifest_and_proton_version() {
        let root = tempdir().unwrap();
        let home = root.path().join("user");
        let steam = home.join(".local/share/Steam");
        let steamapps = steam.join("steamapps");
        let compat = steamapps.join("compatdata/570");
        fs::create_dir_all(&compat).unwrap();

        let manifest = r#"
"AppState"
{
    "appid"    "570"
    "name"     "Dota 2"
    "installdir"   "dota 2 beta"
    "StateFlags"   "4"
}
"#;
        fs::write(steamapps.join("appmanifest_570.acf"), manifest).unwrap();
        fs::write(compat.join("version"), "Proton 9.0-3\n").unwrap();

        let paths = GamingPaths {
            home,
            path_search: Some(Vec::new()),
        };

        let result = collect_steam_library(&paths);
        assert_eq!(result.collector_id, GAMING_LIBRARY_COLLECTOR_ID);
        assert_eq!(result.evidence.len(), 1);
        assert_eq!(result.evidence[0].subject, "game:steam:570");
        assert_eq!(result.evidence[0].state["title"], "Dota 2");
        assert_eq!(result.evidence[0].state["install_dir"], "dota 2 beta");
        assert_eq!(result.evidence[0].state["proton_version"], "Proton 9.0-3");
    }
}
