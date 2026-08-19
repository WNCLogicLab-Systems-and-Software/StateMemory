from pathlib import Path

from statememory.bear_ingest import handle_bear_provenance_line
from statememory.bear_views import build_bear_presentation, render_bear_views
from statememory.database import initialize_database


def send(database_path, event_id, category, event_type, details, occurred_at):
    import json
    payload = {
        "protocol": "bear-provenance",
        "schema_version": 1,
        "event_id": event_id,
        "origin": "bear",
        "occurred_at": occurred_at,
        "category": category,
        "event_type": event_type,
        "subject": "BEAR",
        "details": details,
    }
    return handle_bear_provenance_line(
        database_path,
        (json.dumps(payload, separators=(",", ":")) + "\n").encode(),
        recorded_at=occurred_at,
    )


def seed(database_path):
    initialize_database(database_path)
    send(
        database_path,
        "bear-profile-1",
        "operating-profile",
        "profile.activated",
        {"previous_profile": "balanced", "profile": "performance", "activation": "manual"},
        "2026-08-19T19:00:00Z",
    )
    send(
        database_path,
        "bear-resource-1",
        "resource-authority",
        "resource.budget_approved",
        {"overridden_resources": 2},
        "2026-08-19T19:00:01Z",
    )
    send(
        database_path,
        "bear-health-1",
        "service-health",
        "service.health_changed",
        {"service": "StateManager", "previous_status": "degraded", "status": "healthy"},
        "2026-08-19T19:00:02Z",
    )
    send(
        database_path,
        "bear-config-1",
        "configuration",
        "configuration.migrated",
        {"component": "runtime", "from_version": 2, "to_version": 3},
        "2026-08-19T19:00:03Z",
    )
    send(
        database_path,
        "bear-perf-1",
        "performance",
        "performance.baseline_recorded",
        {"name": "idle", "cpu_millis": 125, "rss_kib": 42000, "duration_seconds": 300},
        "2026-08-19T19:00:04Z",
    )


def test_presentation_reduces_latest_bear_status_without_rewriting_history(tmp_path):
    database_path = tmp_path / "statememory.db"
    seed(database_path)

    presentation = build_bear_presentation(database_path)

    assert presentation.active_profile == "performance"
    assert presentation.profile_activation == "manual"
    assert presentation.overridden_resources == 2
    assert presentation.service_health == {"StateManager": "healthy"}
    assert presentation.performance_baselines[0]["name"] == "idle"
    assert len(presentation.recent_events) == 5


def test_rendered_views_are_rebuildable_and_confined_to_generated_root(tmp_path):
    database_path = tmp_path / "statememory.db"
    seed(database_path)
    generated_root = tmp_path / "Vault" / "Generated"

    paths = render_bear_views(
        generated_root,
        database_path,
        observed_at="2026-08-19T19:05:00Z",
    )

    expected = {
        generated_root / "Dashboard.md",
        generated_root / "Systems" / "BEAR Runtime.md",
        generated_root / "Systems" / "Resource Authority.md",
        generated_root / "Systems" / "Performance Baselines.md",
        generated_root / "Provenance" / "Timeline.md",
        generated_root / "Provenance" / "Recent Changes.md",
        generated_root / "Provenance" / "BEAR Events.md",
        generated_root / "Provenance" / "Configuration Changes.md",
    }
    assert set(paths) == expected
    assert all(path.is_file() for path in expected)
    assert "performance" in (generated_root / "Systems" / "BEAR Runtime.md").read_text()

    for path in expected:
        path.unlink()
    rebuilt = render_bear_views(
        generated_root,
        database_path,
        observed_at="2026-08-19T19:06:00Z",
    )
    assert set(rebuilt) == expected
    assert all(path.is_file() for path in expected)
    assert not (tmp_path / "Vault" / "Home.md").exists()


def test_rendering_does_not_emit_raw_json_or_forbidden_payload_classes(tmp_path):
    database_path = tmp_path / "statememory.db"
    seed(database_path)
    generated_root = tmp_path / "Generated"
    render_bear_views(generated_root, database_path, observed_at="2026-08-19T19:05:00Z")

    combined = "\n".join(path.read_text() for path in generated_root.rglob("*.md"))
    assert '"details"' not in combined
    assert "prompt" not in combined.lower()
    assert "api_key" not in combined.lower()
    assert "stdout" not in combined.lower()


def test_safe_renderer_failure_does_not_damage_durable_bear_history(tmp_path, monkeypatch):
    import statememory.bear_views as views

    database_path = tmp_path / "statememory.db"
    seed(database_path)
    before = build_bear_presentation(database_path)

    monkeypatch.setattr(views, "_write_generated", lambda *args, **kwargs: (_ for _ in ()).throw(OSError("disk-full")))
    assert views.render_bear_views_safely(
        tmp_path / "Generated",
        database_path,
        observed_at="2026-08-19T19:05:00Z",
    ) == ()

    after = build_bear_presentation(database_path)
    assert after.recent_events == before.recent_events
    assert after.active_profile == "performance"
