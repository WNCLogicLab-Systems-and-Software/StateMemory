"""Rebuildable Obsidian presentation for curated BEAR provenance."""

from __future__ import annotations

from dataclasses import dataclass
import json
from pathlib import Path
import sqlite3
from typing import Any


@dataclass(frozen=True)
class BearPresentation:
    active_profile: str | None
    profile_activation: str | None
    overridden_resources: int | None
    service_health: dict[str, str]
    performance_baselines: list[dict[str, Any]]
    configuration_events: list[dict[str, Any]]
    recent_events: list[dict[str, Any]]


def build_bear_presentation(
    database_path: Path,
    *,
    recent_limit: int = 50,
) -> BearPresentation:
    """Reduce durable curated BEAR events into a bounded presentation model."""
    events = _bear_events(database_path, limit=max(recent_limit, 100))
    chronological = list(reversed(events))
    active_profile: str | None = None
    activation: str | None = None
    overridden_resources: int | None = None
    service_health: dict[str, str] = {}

    for event in chronological:
        details = event["details"]
        if event["event_type"] == "profile.activated":
            active_profile = _text(details.get("profile"))
            activation = _text(details.get("activation"))
        elif event["event_type"] == "resource.budget_approved":
            value = details.get("overridden_resources")
            overridden_resources = value if isinstance(value, int) and not isinstance(value, bool) else None
        elif event["event_type"] == "service.health_changed":
            service = _text(details.get("service"))
            status = _text(details.get("status"))
            if service and status:
                service_health[service] = status

    performance = [
        event["details"]
        for event in events
        if event["event_type"] == "performance.baseline_recorded"
    ][:20]
    configuration = [
        event
        for event in events
        if event["event_type"] == "configuration.migrated"
    ][:20]
    return BearPresentation(
        active_profile=active_profile,
        profile_activation=activation,
        overridden_resources=overridden_resources,
        service_health=dict(sorted(service_health.items())),
        performance_baselines=performance,
        configuration_events=configuration,
        recent_events=events[:recent_limit],
    )


def render_bear_views(
    generated_root: Path,
    database_path: Path,
    *,
    observed_at: str,
) -> tuple[Path, ...]:
    """Atomically regenerate all supported BEAR provenance views from SQLite."""
    root = Path(generated_root).expanduser().resolve(strict=False)
    presentation = build_bear_presentation(database_path)
    targets = {
        root / "Dashboard.md": _dashboard(presentation, observed_at),
        root / "Systems" / "BEAR Runtime.md": _bear_runtime(presentation, observed_at),
        root / "Systems" / "Resource Authority.md": _resource_authority(presentation, observed_at),
        root / "Systems" / "Performance Baselines.md": _performance(presentation, observed_at),
        root / "Provenance" / "Timeline.md": _timeline(presentation, observed_at),
        root / "Provenance" / "Recent Changes.md": _recent_changes(presentation, observed_at),
        root / "Provenance" / "BEAR Events.md": _bear_events_markdown(presentation, observed_at),
        root / "Provenance" / "Configuration Changes.md": _configuration(presentation, observed_at),
    }
    for path, content in targets.items():
        _write_generated(root, path, content)
    return tuple(sorted(targets, key=lambda path: path.as_posix()))


def render_bear_views_safely(
    generated_root: Path,
    database_path: Path,
    *,
    observed_at: str,
) -> tuple[Path, ...]:
    """Render without allowing presentation failure to interrupt StateMemory."""
    try:
        return render_bear_views(
            generated_root,
            database_path,
            observed_at=observed_at,
        )
    except (OSError, ValueError, sqlite3.Error):
        return ()


def _bear_events(database_path: Path, *, limit: int) -> list[dict[str, Any]]:
    connection = sqlite3.connect(Path(database_path))
    try:
        rows = connection.execute(
            """
            SELECT id, occurred_at, event_type, category, subject, details, source_event_id
            FROM events
            WHERE source = 'bear'
            ORDER BY occurred_at DESC, id DESC
            LIMIT ?
            """,
            (limit,),
        ).fetchall()
    finally:
        connection.close()
    result: list[dict[str, Any]] = []
    for row in rows:
        details = json.loads(row[5]) if row[5] else {}
        if not isinstance(details, dict):
            details = {}
        result.append(
            {
                "id": int(row[0]),
                "occurred_at": str(row[1]),
                "event_type": str(row[2]),
                "category": str(row[3]),
                "subject": str(row[4]),
                "details": details,
                "source_event_id": None if row[6] is None else str(row[6]),
            }
        )
    return result


def _dashboard(p: BearPresentation, observed_at: str) -> str:
    return _page(
        "# 🧠 LogicLab System Dashboard",
        observed_at,
        [
            "[[Generated/Systems/Kubuntu Workstation|Kubuntu Workstation]] · [[Generated/Systems/BEAR Runtime|BEAR Runtime]] · [[Generated/Systems/System Provenance|System Provenance]]",
            "",
            "## BEAR",
            f"- Active profile: **{_md(p.active_profile or 'unknown')}**",
            f"- Profile activation: {_md(p.profile_activation or 'unknown')}",
            f"- Services tracked: **{len(p.service_health)}**",
            f"- Recent curated events: **{len(p.recent_events)}**",
            "",
            "## Provenance",
            "- [[Generated/Provenance/Recent Changes|Recent Changes]]",
            "- [[Generated/Provenance/Timeline|Timeline]]",
            "- [[Generated/Provenance/BEAR Events|BEAR Events]]",
            "- [[Generated/Provenance/Configuration Changes|Configuration Changes]]",
        ],
    )


def _bear_runtime(p: BearPresentation, observed_at: str) -> str:
    lines = [
        "[[Generated/Dashboard|← Dashboard]] · [[Generated/Systems/Resource Authority|Resource Authority]]",
        "",
        "## Current runtime presentation",
        f"- Active profile: **{_md(p.active_profile or 'unknown')}**",
        f"- Activation: {_md(p.profile_activation or 'unknown')}",
        "",
        "## Service health",
    ]
    if p.service_health:
        lines.extend(f"- **{_md(name)}**: {_md(status)}" for name, status in p.service_health.items())
    else:
        lines.append("- No curated service-health transition recorded.")
    lines.extend(["", "## Recent curated runtime events"])
    lines.extend(_event_line(event) for event in p.recent_events[:15])
    return _page("# 🐻 BEAR Runtime", observed_at, lines)


def _resource_authority(p: BearPresentation, observed_at: str) -> str:
    value = "unknown" if p.overridden_resources is None else str(p.overridden_resources)
    events = [event for event in p.recent_events if event["category"] == "resource-authority"][:20]
    lines = [
        "[[Generated/Dashboard|← Dashboard]] · [[Generated/Systems/BEAR Runtime|BEAR Runtime]]",
        "",
        f"Latest approved overridden-resource count: **{value}**",
        "",
        "## Recent resource-authority provenance",
    ]
    lines.extend(_event_line(event) for event in events) if events else lines.append("- No curated resource-authority event recorded.")
    return _page("# ⚖️ Resource Authority", observed_at, lines)


def _performance(p: BearPresentation, observed_at: str) -> str:
    lines = ["[[Generated/Dashboard|← Dashboard]]", "", "| Baseline | CPU millis | RSS KiB | Duration s |", "|---|---:|---:|---:|"]
    for details in p.performance_baselines:
        lines.append(
            f"| {_table(details.get('name', 'baseline'))} | {_integer(details.get('cpu_millis'))} | {_integer(details.get('rss_kib'))} | {_integer(details.get('duration_seconds'))} |"
        )
    if not p.performance_baselines:
        lines.append("| — | — | — | — |")
    return _page("# 📈 Performance Baselines", observed_at, lines)


def _timeline(p: BearPresentation, observed_at: str) -> str:
    lines = ["[[Generated/Dashboard|← Dashboard]]", "", "## Curated timeline"]
    lines.extend(_event_line(event) for event in reversed(p.recent_events)) if p.recent_events else lines.append("- No curated BEAR events recorded.")
    return _page("# 🕰 Provenance Timeline", observed_at, lines)


def _recent_changes(p: BearPresentation, observed_at: str) -> str:
    lines = ["[[Generated/Dashboard|← Dashboard]]", "", "## Recent meaningful changes"]
    lines.extend(_event_line(event) for event in p.recent_events[:20]) if p.recent_events else lines.append("- No curated BEAR changes recorded.")
    return _page("# 🔄 Recent Changes", observed_at, lines)


def _bear_events_markdown(p: BearPresentation, observed_at: str) -> str:
    lines = ["[[Generated/Dashboard|← Dashboard]]", "", "| Time | Event | Subject | Event ID |", "|---|---|---|---|"]
    for event in p.recent_events:
        lines.append(
            f"| {_table(event['occurred_at'])} | {_table(event['event_type'])} | {_table(event['subject'])} | `{_code(event.get('source_event_id') or '—')}` |"
        )
    if not p.recent_events:
        lines.append("| — | — | — | — |")
    return _page("# 🐻 BEAR Events", observed_at, lines)


def _configuration(p: BearPresentation, observed_at: str) -> str:
    lines = ["[[Generated/Dashboard|← Dashboard]]", "", "| Time | Component | From | To |", "|---|---|---:|---:|"]
    for event in p.configuration_events:
        details = event["details"]
        lines.append(
            f"| {_table(event['occurred_at'])} | {_table(details.get('component', 'unknown'))} | {_integer(details.get('from_version'))} | {_integer(details.get('to_version'))} |"
        )
    if not p.configuration_events:
        lines.append("| — | — | — | — |")
    return _page("# ⚙️ Configuration Changes", observed_at, lines)


def _page(title: str, observed_at: str, lines: list[str]) -> str:
    return "\n".join(
        [
            title,
            "",
            "> Generated by LogicLab StateMemory from durable provenance. Do not edit by hand.",
            "",
            *lines,
            "",
            f"Generated: `{_code(observed_at)}`",
            "",
        ]
    )


def _event_line(event: dict[str, Any]) -> str:
    return f"- `{_code(event['occurred_at'])}` **{_md(event['event_type'])}** — {_md(event['subject'])}"


def _write_generated(root: Path, path: Path, content: str) -> None:
    resolved = path.resolve(strict=False)
    try:
        resolved.relative_to(root)
    except ValueError as error:
        raise ValueError("generated_path_escape") from error
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(path.name + ".tmp")
    temporary.write_text(content, encoding="utf-8")
    temporary.replace(path)


def _text(value: object) -> str | None:
    return value if isinstance(value, str) and value else None


def _md(value: object) -> str:
    return str(value).replace("\r", " ").replace("\n", " ").replace("|", "\\|").replace("`", "'")


def _table(value: object) -> str:
    return _md(value)


def _code(value: object) -> str:
    return str(value).replace("`", "'").replace("\r", " ").replace("\n", " ").replace("|", "\\|")


def _integer(value: object) -> str:
    return str(value) if isinstance(value, int) and not isinstance(value, bool) else "—"
