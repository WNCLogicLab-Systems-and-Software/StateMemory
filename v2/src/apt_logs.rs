use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn discover_apt_history_logs(apt_directory: &Path) -> Vec<PathBuf> {
    if !apt_directory.is_dir() {
        return Vec::new();
    }

    let Ok(entries) = fs::read_dir(apt_directory) else {
        return Vec::new();
    };

    let mut rotated = Vec::<(u64, PathBuf)>::new();
    let mut current = None;

    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };

        if name == "history.log" {
            current = Some(path);
            continue;
        }

        if let Some(number) = rotated_number(name) {
            rotated.push((number, path));
        }
    }

    rotated.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    let mut ordered = rotated
        .into_iter()
        .map(|(_, path)| path)
        .collect::<Vec<_>>();
    if let Some(current) = current {
        ordered.push(current);
    }
    ordered
}

pub fn read_apt_history_files(paths: &[PathBuf]) -> io::Result<String> {
    let mut chunks = Vec::new();

    for path in paths {
        let bytes = if path.extension().and_then(|value| value.to_str()) == Some("gz") {
            let output = Command::new("gzip").arg("-cd").arg(path).output()?;
            if !output.status.success() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "failed to decompress APT history log",
                ));
            }
            output.stdout
        } else {
            fs::read(path)?
        };

        chunks.push(String::from_utf8_lossy(&bytes).into_owned());
    }

    Ok(chunks.join("\n"))
}

fn rotated_number(name: &str) -> Option<u64> {
    let suffix = name.strip_prefix("history.log.")?;
    let number = suffix.strip_suffix(".gz").unwrap_or(suffix);
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    number.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn discovers_rotated_logs_oldest_to_newest() {
        let root = tempdir().unwrap();
        for name in [
            "history.log",
            "history.log.1.gz",
            "history.log.3.gz",
            "history.log.2.gz",
            "eipp.log.xz",
        ] {
            fs::write(root.path().join(name), "x").unwrap();
        }

        let paths = discover_apt_history_logs(root.path());
        let names = paths
            .iter()
            .filter_map(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .collect::<Vec<_>>();

        assert_eq!(
            names,
            vec![
                "history.log.3.gz",
                "history.log.2.gz",
                "history.log.1.gz",
                "history.log",
            ]
        );
    }

    #[test]
    fn reads_plain_logs_in_discovery_order() {
        let root = tempdir().unwrap();
        let older = root.path().join("history.log.2");
        let newer = root.path().join("history.log.1");
        let current = root.path().join("history.log");
        fs::write(&older, "old").unwrap();
        fs::write(&newer, "newer").unwrap();
        fs::write(&current, "current").unwrap();

        let paths = discover_apt_history_logs(root.path());
        assert_eq!(
            read_apt_history_files(&paths).unwrap(),
            "old\nnewer\ncurrent"
        );
    }
}
