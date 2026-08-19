"""Bounded fixed-argument version probing for known runtime executables."""

from __future__ import annotations

import subprocess
from pathlib import Path


def probe_version(
    executable: Path,
    args: tuple[str, ...] = ("--version",),
    *,
    timeout_seconds: float = 4.0,
) -> tuple[str | None, str | None]:
    """Return one bounded version line and a sanitized status when unavailable."""
    path = Path(executable)
    if not path.is_file():
        return None, "probe-missing"

    try:
        completed = subprocess.run(
            [str(path), *args],
            capture_output=True,
            text=True,
            timeout=timeout_seconds,
            check=False,
            shell=False,
        )
    except subprocess.TimeoutExpired:
        return None, "probe-timeout"
    except PermissionError:
        return None, "probe-permission"
    except OSError:
        return None, "probe-error"

    if completed.returncode != 0:
        return None, "probe-failed"

    output = completed.stdout.strip() or completed.stderr.strip()
    if not output:
        return None, "probe-empty"

    first_line = output.splitlines()[0].strip()
    bounded = "".join(character for character in first_line if character.isprintable())[:240]
    if not bounded:
        return None, "probe-empty"
    return bounded, None
