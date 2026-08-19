"""Generated Obsidian views for StateMemory System Provenance."""

from __future__ import annotations

from collections import Counter
from datetime import datetime
from pathlib import Path
from typing import Any

from statememory.generated_cleanup import prune_generated_detail_views
from statememory.obsidian import wikilink
from statememory.runtime_identity import runtime_detail_filename


def render_system_provenance(
    generated_root: Path,
    *,
    observed_at: str,
    runtimes: list[dict[str, object]],
    projects: list[dict[str, object]],
    project_environment_states: list[dict[str, object]],
    coverage: dict[str, dict[str, object]],
    recent_events: list[dict[str, Any]],
) -> tuple[Path, ...]:
    """Render the bounded current provenance inventory and collector coverage."""
    root = Path(generated_root).expanduser()
    path = root / "Systems" / "System Provenance.md"
    duplicate_names = Counter(str(runtime.get("name") or runtime.get("kind") or "runtime") for runtime in runtimes)

    lines = [
        "# 🧬 System Provenance",
        "",
        "[[Generated/Systems/Kubuntu Workstation|← Workstation]] · "
        "[[Generated/Systems/Setup History|Setup History]] · "
        "[[Generated/Daily/Today|Today]]",
        "",
        "> [!summary] Provenance ledger",
        "> Direct discoveries mean **first observed by StateMemory**, not an unsupported historical install time.",
        f"> Current runtimes/environments: **{len(runtimes)}** · Projects: **{len(projects)}**",
        "",
        "## Collector coverage",
        "",
        "| Collector | Complete | Status |",
        "|---|---|---|",
    ]
    for collector_id in sorted(coverage, key=str.casefold):
        state = coverage[collector_id]
        lines.append(
            f"| {_table_text(collector_id)} | {'yes' if state.get('complete') else 'no'} | "
            f"{_table_text(str(state.get('status') or 'ok'))} |"
        )

    lines.extend(
        [
            "",
            "## Runtime installations",
            "",
            "| Runtime | Version | Manager | Scope | PATH | Install root |",
            "|---|---|---|---|---|---|",
        ]
    )
    for runtime in runtimes:
        name = str(runtime.get("name") or runtime.get("kind") or "runtime")
        filename = runtime_detail_filename(
            runtime,
            duplicate_name_count=duplicate_names[name],
        )
        version = str(runtime.get("version") or "—")
        label = f"{name} · {runtime.get('manager') or 'path'} · {version}"
        link = wikilink(f"Generated/Systems/Runtimes/{filename}", label, table=True)
        lines.append(
            "| {link} | {version} | {manager} | {scope} | {active} | `{root}` |".format(
                link=link,
                version=_table_text(version),
                manager=_table_text(str(runtime.get("manager") or "—")),
                scope=_table_text(str(runtime.get("scope") or "—")),
                active="yes" if runtime.get("active_on_path") else "no",
                root=_code_text(str(runtime.get("install_root") or "—")),
            )
        )
    if not runtimes:
        lines.append("| — | — | — | — | — | — |")

    lines.extend(["", "## Project environment definitions", ""])
    descriptor_by_project = {
        str(state.get("project") or ""): state
        for state in project_environment_states
        if state.get("project")
    }
    if projects:
        lines.extend(
            [
                "| Project | Descriptors | Requirements |",
                "|---|---|---|",
            ]
        )
        for project in sorted(projects, key=lambda item: str(item["name"]).casefold()):
            name = str(project["name"])
            state = descriptor_by_project.get(name)
            descriptors = state.get("descriptors", []) if isinstance(state, dict) else []
            descriptor_names = ", ".join(
                f"`{_code_text(str(item.get('path') or ''))}`"
                for item in descriptors
                if isinstance(item, dict)
            ) or "—"
            requirements = _requirements_summary(descriptors)
            project_link = wikilink(
                f"Generated/Projects/Details/{name}",
                name,
                table=True,
            )
            lines.append(
                f"| {project_link} | {descriptor_names} | {_table_text(requirements)} |"
            )
    else:
        lines.append("No projects were successfully observed in this scan.")

    lines.extend(["", "## Recent provenance lifecycle", ""])
    if recent_events:
        for event in recent_events[:20]:
            lines.append(_event_line(event))
    else:
        lines.append("- No recent provenance lifecycle events.")

    lines.extend(
        [
            "",
            "## Package provenance",
            "",
            "APT install/upgrade/remove/purge reconstruction remains in "
            "[[Generated/Systems/Setup History|Setup History]].",
            "",
            f"Last scan: `{observed_at}`",
        ]
    )
    _atomic_write(path, "\n".join(lines) + "\n")
    prune_generated_detail_views(
        root,
        projects=projects,
        runtimes=runtimes,
        prune_projects=_collector_authoritative(coverage, "projects"),
        prune_runtimes=_runtime_cleanup_authoritative(coverage),
    )
    return (path,)


def project_provenance_lines(
    project_name: str,
    *,
    descriptor_state: dict[str, object] | None,
    runtimes: list[dict[str, object]],
    duplicate_names: Counter[str],
) -> list[str]:
    """Render a bounded Environment / Provenance section for a project detail note."""
    lines = [
        "## Environment / Provenance",
        "",
        "[[Generated/Systems/System Provenance|System Provenance]]",
        "",
    ]
    descriptors = descriptor_state.get("descriptors", []) if descriptor_state else []
    if descriptors:
        lines.append("**Environment descriptors**")
        for descriptor in descriptors:
            if not isinstance(descriptor, dict):
                continue
            path = str(descriptor.get("path") or "unknown")
            digest = str(descriptor.get("sha256") or "")[:12]
            requirements = _requirements_summary([descriptor])
            suffix = f" · {requirements}" if requirements != "—" else ""
            lines.append(f"- `{path}` · SHA-256 `{digest}`{suffix}")
    else:
        lines.append("- No approved environment descriptors observed.")

    owned = [runtime for runtime in runtimes if str(runtime.get("project") or "") == project_name]
    lines.extend(["", "**Project-owned runtimes**"])
    if owned:
        for runtime in owned:
            name = str(runtime.get("name") or runtime.get("kind") or "runtime")
            filename = runtime_detail_filename(
                runtime,
                duplicate_name_count=duplicate_names[name],
            )
            label = f"{name} · {runtime.get('manager') or 'path'}"
            lines.append(
                f"- {wikilink(f'Generated/Systems/Runtimes/{filename}', label)} · "
                f"{runtime.get('version') or 'version unavailable'}"
            )
    else:
        lines.append("- No project-owned runtime environment observed.")
    return lines


def _collector_authoritative(
    coverage: dict[str, dict[str, object]],
    collector_id: str,
) -> bool:
    state = coverage.get(collector_id)
    return bool(
        isinstance(state, dict)
        and state.get("complete") is True
        and state.get("status") != "disabled"
    )


def _runtime_cleanup_authoritative(
    coverage: dict[str, dict[str, object]],
) -> bool:
    required = (
        "path",
        "nvm",
        "uv",
        "rustup",
        "project-python-environments",
    )
    return all(_collector_authoritative(coverage, collector_id) for collector_id in required)


def _requirements_summary(descriptors: object) -> str:
    values: list[str] = []
    if isinstance(descriptors, list):
        for descriptor in descriptors:
            if not isinstance(descriptor, dict):
                continue
            requirements = descriptor.get("requirements")
            if not isinstance(requirements, dict):
                continue
            for kind, value in sorted(requirements.items()):
                values.append(f"{kind} {value}")
    return ", ".join(values) or "—"


def _event_line(event: dict[str, Any]) -> str:
    occurred_at = str(event.get("occurred_at") or "")
    try:
        stamp = datetime.fromisoformat(occurred_at).strftime("%Y-%m-%d %H:%M")
    except ValueError:
        stamp = occurred_at
    event_type = str(event.get("event_type") or "event").replace("_", " ").title()
    return f"- `{stamp}` **{event_type}** — {event.get('subject') or 'unknown'}"


def _table_text(value: str) -> str:
    return value.replace("|", "\\|").replace("\n", " ").replace("\r", " ")


def _code_text(value: str) -> str:
    return value.replace("`", "'").replace("|", "\\|").replace("\n", " ").replace("\r", " ")


def _atomic_write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(path.name + ".tmp")
    temporary.write_text(content, encoding="utf-8")
    temporary.replace(path)
