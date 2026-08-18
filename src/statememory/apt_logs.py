"""Read explicitly supplied APT history files without modifying them."""

from __future__ import annotations

import gzip
from collections.abc import Iterable
from pathlib import Path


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
