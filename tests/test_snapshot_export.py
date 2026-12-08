import json
from pathlib import Path

import pytest

from statememory.coverage import CoverageRecord
from statememory.database import (
    initialize_database,
    put_collector_coverage,
    put_observed_state,
    record_event,
)
from statememory.snapshot_export import (
    build_current_snapshot,
    canonical_json_bytes,
    persist_periodic_scan_coverage,
    publish_current_snapshot,
)


def seed_database(database_path: Path) -> int:
    initialize_database(database_path)
    put_collector_coverage(
        database_path,
        CoverageRecord("projects", "live_watched", "healthy", "2026-08-19T19:00:00Z"),
    )
    put_collector_coverage(
        database_path,
        CoverageRecord("nvm", "periodic", "healthy", "2026-08-19T18:55:00Z"),
    )
    put_collector_coverage(
        database_path,
        CoverageRecord("project-descriptors", "live_watched", "healthy", "2026-08-19T19:00:00Z"),
    )
    put_observed_state(
        database_path,
        state_type="project",
        subject="example-project",
        observed_at="2026-08-19T19:00:00Z",
        state={
            "name": "example-project",
            "path": "/home/tester/Projects/example-project",
            "types": ["rust"],
            "git": {
                "is_repo": True,
                "branch": "feature/statememory-bear-provenance-v1",
                "head": "89abcdef0123456789abcdef0123456789abcdef",
                "last_commit_at": "2026-08-19T19:00:00Z",
                "remote": "https://github.com/example/example-project",
                "dirty": False,
            },
        },
    )
    put_observed_state(
        database_path,
        state_type="runtime",
        subject="node@nvm:/home/tester/.nvm/versions/node/v22.24.0/bin/node",
        observed_at="2026-08-19T18:55:00Z",
        state={
            "name": "node",
            "version": "22.24.0",
            "executable_path": "/home/tester/.nvm/versions/node/v22.24.0/bin/node",
            "real_path": "/home/tester/.nvm/versions/node/v22.24.0/bin/node",
            "manager": "nvm",
            "source": "nvm",
            "scope": "user",
            "project": None,
            "active_on_path": True,
            "unrestricted_extra": "must-not-cross-wire",
        },
    )
    put_observed_state(
        database_path,
        state_type="project_environment",
        subject="example-project",
        observed_at="2026-08-19T19:00:00Z",
        state={
            "project": "example-project",
            "project_path": "/home/tester/Projects/example-project",
            "descriptors": [
                {
                    "path": "Cargo.toml",
                    "size": 123,
                    "sha256": "a" * 64,
                    "requirements": {"rust": "1.89"},
                }
            ],
        },
    )
    return record_event(
        database_path,
        occurred_at="2026-08-19T19:00:00Z",
        recorded_at="2026-08-19T19:00:00Z",
        event_type="project_state_changed",
        category="project",
        subject="example-project",
        source="statememory-scan",
        observation_type="observed",
        confidence="direct",
        after_state={"name": "example-project"},
    )


def test_snapshot_is_deterministic_bounded_projection_with_revision(tmp_path):
    database_path = tmp_path / "statememory.db"
    revision = seed_database(database_path)

    first = build_current_snapshot(database_path, generated_at="2026-08-19T19:00:10Z")
    second = build_current_snapshot(database_path, generated_at="2026-08-19T19:00:10Z")

    assert first["revision"] == revision
    assert first["snapshot_id"] == f"snap-{revision}"
    assert canonical_json_bytes(first) == canonical_json_bytes(second)
    assert first["states"]["projects"][0]["state"] == {
        "name": "example-project",
        "path": "/home/tester/Projects/example-project",
        "types": ["rust"],
    }
    assert first["states"]["git"][0]["state"]["branch"] == "feature/statememory-bear-provenance-v1"
    assert "git" not in first["states"]["projects"][0]["state"]
    assert "unrestricted_extra" not in first["states"]["runtimes"][0]["state"]
    assert first["states"]["environments"][0]["state"]["descriptor_path"] == "Cargo.toml"
    assert first["coverage"]["projects"]["delivery_mode"] == "live_watched"
    assert first["coverage"]["projects"]["coverage_status"] == "healthy"


def test_atomic_publication_replaces_only_with_valid_snapshot(tmp_path, monkeypatch):
    database_path = tmp_path / "statememory.db"
    seed_database(database_path)
    export_path = tmp_path / "export" / "current-v1.json"

    published = publish_current_snapshot(
        database_path,
        export_path,
        generated_at="2026-08-19T19:00:10Z",
    )
    original = published.read_bytes()
    assert json.loads(original)["protocol"] == "logiclab-statememory"

    import statememory.snapshot_export as module

    monkeypatch.setattr(module, "MAX_SNAPSHOT_BYTES", 32)
    with pytest.raises(module.ProtocolValidationError):
        publish_current_snapshot(
            database_path,
            export_path,
            generated_at="2026-08-19T19:00:11Z",
        )

    assert export_path.read_bytes() == original
    assert list(export_path.parent.glob(".current-v1.json.*.tmp")) == []


def test_periodic_scan_coverage_preserves_live_mode_and_last_success(tmp_path):
    from statememory.database import list_collector_coverage

    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)
    put_collector_coverage(
        database_path,
        CoverageRecord("projects", "live_watched", "healthy", "2026-08-19T18:45:00Z"),
    )

    persist_periodic_scan_coverage(
        database_path,
        {
            "projects": {"complete": False, "status": "root-unavailable"},
            "path": {"complete": True, "status": None},
            "project-descriptors": {"complete": True, "status": "disabled"},
        },
        observed_at="2026-08-19T19:00:00Z",
    )

    by_id = {item.collector_id: item for item in list_collector_coverage(database_path)}
    assert by_id["projects"].delivery_mode == "live_watched"
    assert by_id["projects"].coverage_status == "unavailable"
    assert by_id["projects"].last_success_at == "2026-08-19T18:45:00Z"
    assert by_id["path"].delivery_mode == "periodic"
    assert by_id["path"].coverage_status == "healthy"
    assert by_id["path"].last_success_at == "2026-08-19T19:00:00Z"
    assert by_id["project-descriptors"].coverage_status == "unavailable"
    assert by_id["project-descriptors"].reason_code == "disabled"


def test_not_readable_periodic_collector_is_unavailable(tmp_path):
    from statememory.database import list_collector_coverage

    database_path = tmp_path / "statememory.db"
    initialize_database(database_path)
    persist_periodic_scan_coverage(
        database_path,
        {"nvm": {"complete": False, "status": "not-readable"}},
        observed_at="2026-08-19T19:00:00Z",
    )
    record = list_collector_coverage(database_path)[0]
    assert record.coverage_status == "unavailable"
