"""Discover and read APT history files without modifying them."""

from __future__ import annotations

import gzip
import re
from collections.abc import Iterable
from pathlib import Path


_ROTATED_RE = re.compile(r"^history\.log\.(?P<number>\d+)(?:\.gz)?$")


def discover_apt_history_logs(apt_directory: Path = Path("/var/log/apt")) -> list[Path]:
    """Return available APT history logs oldest-to-newest."""
    directory = Path(apt_directory)
    if not directory.is_dir():
        return []

    rotated: list[tuple[int, Path]] = []
    current: Path | None = None

    for path in directory.iterdir():
        if not path.is_file():
            continue
        if path.name == "history.log":
            current = path
            continue
        match = _ROTATED_RE.match(path.name)
        if match is not None:
            rotated.append((int(match.group("number")), path))

    ordered = [path for _, path in sorted(rotated, key=lambda item: item[0], reverse=True)]
    if current is not None:
        ordered.append(current)
    return ordered


def read_apt_history_files(paths: Iterable[Path]) -> str:
    """Return concatenated APT history text from plain or gzip files."""
    chunks: list[str] = []

    for raw_path in paths:
        path = Path(raw_path)
        if path.suffix == ".gz":
            with gzip.open(path, "rt", encoding="utf-8", errors="replace") as stream:
                chunks.append(stream.read())
        else:
            chunks.append(path.read_text(encoding="utf-8", errors="replace"))

    return "\n".join(chunks)
