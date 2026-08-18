"""Configuration loading and stable StateMemory path defaults."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any


DEFAULT_CONFIG_PATH = Path("~/.config/logiclab/statememory/config.json").expanduser()
DEFAULT_DATABASE_PATH = Path(
    "~/.local/state/logiclab/statememory/statememory.db"
).expanduser()


def load_config(path: Path | None = None) -> dict[str, Any]:
    """Load StateMemory JSON configuration when present."""
    resolved = Path(path).expanduser() if path is not None else DEFAULT_CONFIG_PATH
    if not resolved.exists():
        return {}
    return json.loads(resolved.read_text(encoding="utf-8"))
