"""Metadata-aware generated Obsidian project views."""

from __future__ import annotations

import re
from collections import Counter, defaultdict
from datetime import datetime
from pathlib import Path
from typing import Any

from statememory.obsidian import wikilink
from statememory.project_metadata import metadata_for_project
from statememory.provenance_views import project_provenance_lines


def render_project_metadata_views(
    generated_root: Path,
    *,
    observed_at: str,
    projects: list[dict[str, object]],
    metadata: dict[str, dict[str, str]],
    daily_events: list[dict[str, Any]],
    runtimes: list[dict[str, object]] | None = None,
    project_environment_states: list[dict[str, object]] | None = None,
) -> tuple[Path, ...]:
    """Render project organization without changing observed project state."""
    root = Path(generated_root).expanduser()
    dashboard_path = root / "Projects" / "Dashboard.md"
    runtime_list = runtimes or []
    duplicate_runtime_names = Counter(
        str(runtime.get("name") or runtime.get("kind") or "runtime")
        for runtime in runtime_list
    )
    descriptor_by_project = {
        str(state.get("project") or ""): state
        for state in (project_environment_states or [])
        if state.get("project")
    }

    grouped: dict[str, list[dict[str, object]]] = defaultdict(list)
    for project in projects:
        organization = metadata_for_project(str(project["name"]), metadata)
        grouped[organization["category"]].append(project)

    expected_category_paths = {
        _category_path(root, category)
        for category in grouped
    }
    expected_detail_paths = {
        root / "Projects" / "Details" / f"{project['name']}.md"
        for project in projects
    }
    _prune_stale_markdown(
        root / "Projects" / "Categories",
        expected_category_paths,
    )
    _prune_stale_markdown(
        root / "Projects" / "Details",
        expected_detail_paths,
    )

    generated: list[Path] = []
    _atomic_write(
        dashboard_path,
        _dashboard_markdown(observed_at, grouped, metadata),
    )
    generated.append(dashboard_path)

    for category in sorted(grouped, key=str.casefold):
        category_path = _category_path(root, category)
        _atomic_write(
            category_path,
            _category_markdown(
                observed_at,
                category,
                grouped[category],
                metadata,
            ),
        )
        generated.append(category_path)

    for project in projects:
        detail_path = root / "Projects" / "Details" / f"{project['name']}.md"
        name = str(project["name"])
        organization = metadata_for_project(name, metadata)
        _atomic_write(
            detail_path,
            _project_detail_markdown(
                observed_at,
                project,
                organization,
                daily_events,
                descriptor_state=descriptor_by_project.get(name),
                runtimes=runtime_list,
                duplicate_runtime_names=duplicate_runtime_names,
            ),
        )
        generated.append(detail_path)

    return tuple(generated)


def _dashboard_markdown(
    observed_at: str,
    grouped: dict[str, list[dict[str, object]]],
    metadata: dict[str, dict[str, str]],
) -> str:
    lines = [
        "# 🛠 Project Dashboard",
        "",
        "[[Generated/Daily/Today|Today]] · [[Generated/Systems/Kubuntu Workstation|Workstation]] · "
        "[[Generated/Systems/System Provenance|System Provenance]]",
        "",
        "> [!summary] Workspace",
        f"> Projects visible: **{sum(len(items) for items in grouped.values())}**",
        f"> Categories: **{len(grouped)}**",
        "",
        "> Categories and statuses come from your human-owned `projects.json`; Git/runtime state remains directly observed.",
        "",
    ]

    if not grouped:
        lines.extend(["No projects are currently visible.", ""])

    for category in sorted(grouped, key=str.casefold):
        projects = sorted(
            grouped[category],
            key=lambda project: str(project["name"]).casefold(),
        )
        lines.extend(
            [
                f"## {category}",
                "",
                wikilink(_category_link_target(category), f"Open {category} →"),
                "",
                "| Project | Status | Type | Branch | Commit | Worktree |",
                "|---|---|---|---|---|---|",
            ]
        )
        for project in projects:
            organization = metadata_for_project(str(project["name"]), metadata)
            lines.append(_project_table_row(project, organization["status"]))
        lines.append("")

    lines.extend([f"Last scan: `{observed_at}`", ""])
    return "\n".join(lines)


def _category_markdown(
    observed_at: str,
    category: str,
    projects: list[dict[str, object]],
    metadata: dict[str, dict[str, str]],
) -> str:
    lines = [
        f"# 🗂 {category}",
        "",
        "[[Generated/Projects/Dashboard|← Project Dashboard]] · [[Generated/Daily/Today|Today]] · "
        "[[Generated/Systems/System Provenance|System Provenance]]",
        "",
        "> [!summary] Category",
        f"> Projects: **{len(projects)}**",
        "",
        "| Project | Status | Type | Branch | Commit | Worktree |",
        "|---|---|---|---|---|---|",
    ]
    for project in sorted(projects, key=lambda item: str(item["name"]).casefold()):
        organization = metadata_for_project(str(project["name"]), metadata)
        lines.append(_project_table_row(project, organization["status"]))
    lines.extend(["", f"Last scan: `{observed_at}`", ""])
    return "\n".join(lines)


def _project_detail_markdown(
    observed_at: str,
    project: dict[str, object],
    organization: dict[str, str],
    daily_events: list[dict[str, Any]],
    *,
    descriptor_state: dict[str, object] | None = None,
    runtimes: list[dict[str, object]] | None = None,
    duplicate_runtime_names: Counter[str] | None = None,
) -> str:
    name = str(project["name"])
    git = project["git"]
    assert isinstance(git, dict)
    types = _types(project)
    branch = str(git.get("branch") or "—")
    commit = str(git.get("head") or "—")
    short_commit = commit[:10] if commit != "—" else commit
    worktree = "dirty" if git.get("dirty") else "clean"
    category = organization["category"]
    status = organization["status"]
    runtime_list = runtimes or []
    duplicate_names = duplicate_runtime_names or Counter(
        str(runtime.get("name") or runtime.get("kind") or "runtime")
        for runtime in runtime_list
    )

    lines = [
        f"# 🛠 {name}",
        "",
        "[[Generated/Projects/Dashboard|← Projects]] · "
        + wikilink(_category_link_target(category), category)
        + " · [[Generated/Daily/Today|Today]] · "
        "[[Generated/Systems/System Provenance|System Provenance]]",
        "",
        "> [!summary] Project",
        f"> Category: **{category}**",
        f"> Status: **{status}**",
        f"> Type: **{types}**",
        f"> Git: `{branch}` @ `{short_commit}` · **{worktree}**",
        "",
        "## Location",
        "",
        f"`{project['path']}`",
        "",
        "## Git",
        "",
        f"- Repository: **{'yes' if git.get('is_repo') else 'no'}**",
        f"- Branch: `{branch}`",
        f"- Commit: `{commit}`",
        f"- Last commit: `{git.get('last_commit_at') or '—'}`",
        f"- Worktree: **{worktree}**",
        f"- Remote: `{git.get('remote') or '—'}`",
        "",
    ]
    lines.extend(
        project_provenance_lines(
            name,
            descriptor_state=descriptor_state,
            runtimes=runtime_list,
            duplicate_names=duplicate_names,
        )
    )
    lines.extend(["", "## Activity today", ""])

    project_events = [
        event
        for event in daily_events
        if event.get("observation_type") == "observed"
        and event.get("category") == "project"
        and str(event.get("subject") or "") == name
    ]
    if project_events:
        for event in reversed(project_events[-10:]):
            lines.append(_project_event_summary(event))
    else:
        lines.append("- No project-state changes recorded today.")

    lines.extend(["", f"Last scan: `{observed_at}`", ""])
    return "\n".join(lines)


def _project_table_row(project: dict[str, object], status: str) -> str:
    git = project["git"]
    assert isinstance(git, dict)
    branch = str(git.get("branch") or "—")
    commit = str(git.get("head") or "—")
    if commit != "—":
        commit = commit[:10]
    worktree = "dirty" if git.get("dirty") else "clean"
    name = str(project["name"])
    link = wikilink(f"Generated/Projects/Details/{name}", name, table=True)
    return (
        f"| {link} | {status} | {_types(project)} | {branch} | "
        f"{commit} | {worktree} |"
    )


def _types(project: dict[str, object]) -> str:
    raw_types = project.get("types")
    if isinstance(raw_types, list) and raw_types:
        return ", ".join(str(item) for item in raw_types)
    return "unclassified"


def _project_event_summary(event: dict[str, Any]) -> str:
    event_type = str(event.get("event_type") or "project event")
    label = {
        "project_discovered": "Project discovered",
        "project_state_changed": "Project changed",
        "project_removed": "Project removed",
        "project_environment_discovered": "Project environment discovered",
        "project_environment_changed": "Project environment changed",
        "project_environment_removed": "Project environment removed",
    }.get(event_type, event_type.replace("_", " ").title())
    occurred_at = str(event.get("occurred_at") or "")
    try:
        stamp = datetime.fromisoformat(occurred_at).strftime("%H:%M")
    except ValueError:
        stamp = occurred_at[11:16] if len(occurred_at) >= 16 else "--:--"

    state = event.get("after_state") or event.get("before_state")
    detail = ""
    if isinstance(state, dict):
        git = state.get("git")
        if isinstance(git, dict) and git.get("is_repo"):
            branch = str(git.get("branch") or "detached")
            commit = str(git.get("head") or "—")
            if commit != "—":
                commit = commit[:10]
            worktree = "dirty" if git.get("dirty") else "clean"
            detail = f" — `{branch}` @ `{commit}`, {worktree}"
    return f"- `{stamp}` **{label}**{detail}"


def _category_path(root: Path, category: str) -> Path:
    return root / "Projects" / "Categories" / f"{_category_filename(category)}.md"


def _category_link_target(category: str) -> str:
    return f"Generated/Projects/Categories/{_category_filename(category)}"


def _category_filename(category: str) -> str:
    value = category.replace("/", " - ").replace("\\", " - ")
    value = re.sub(r"[<>:\"|?*]", "-", value)
    value = re.sub(r"\s+", " ", value).strip().strip(".")
    return value or "Uncategorized"


def _prune_stale_markdown(directory: Path, expected_paths: set[Path]) -> None:
    """Remove only obsolete StateMemory-owned markdown files in a generated folder."""
    if not directory.exists():
        return
    expected = {path.resolve() for path in expected_paths}
    for path in directory.glob("*.md"):
        if path.resolve() not in expected:
            path.unlink()


def _atomic_write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(path.name + ".tmp")
    temporary.write_text(content, encoding="utf-8")
    temporary.replace(path)
