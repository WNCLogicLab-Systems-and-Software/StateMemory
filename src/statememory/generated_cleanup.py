"""Prune only obsolete StateMemory-owned generated detail notes."""

from __future__ import annotations

from collections import Counter
from pathlib import Path

from statememory.runtime_identity import runtime_detail_filename


def prune_generated_detail_views(
    generated_root: Path,
    *,
    projects: list[dict[str, object]],
    runtimes: list[dict[str, object]],
    prune_projects: bool = True,
    prune_runtimes: bool = True,
) -> tuple[Path, ...]:
    """Remove stale generated details only for authoritative namespaces."""
    root = Path(generated_root).expanduser()
    duplicate_names = Counter(
        str(runtime.get("name") or runtime.get("kind") or "runtime")
        for runtime in runtimes
    )
    expected_projects = {
        root / "Projects" / "Details" / f"{project['name']}.md"
        for project in projects
    }
    expected_runtimes = {
        root
        / "Systems"
        / "Runtimes"
        / (
            runtime_detail_filename(
                runtime,
                duplicate_name_count=duplicate_names[
                    str(runtime.get("name") or runtime.get("kind") or "runtime")
                ],
            )
            + ".md"
        )
        for runtime in runtimes
    }

    removed: list[Path] = []
    if prune_projects:
        removed.extend(
            _prune_markdown(root / "Projects" / "Details", expected_projects)
        )
    if prune_runtimes:
        removed.extend(
            _prune_markdown(root / "Systems" / "Runtimes", expected_runtimes)
        )
    return tuple(removed)


def _prune_markdown(directory: Path, expected_paths: set[Path]) -> list[Path]:
    if not directory.exists():
        return []
    expected = {path.resolve() for path in expected_paths}
    removed: list[Path] = []
    for path in directory.glob("*.md"):
        if path.resolve() in expected:
            continue
        path.unlink()
        removed.append(path)
    return removed
