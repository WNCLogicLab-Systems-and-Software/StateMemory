from pathlib import Path

from statememory.config import ObserverConfig
from statememory.provenance import ProvenanceConfig
from statememory.resident_observer import DebouncedCollectorQueue, classify_changed_path


def make_config(tmp_path: Path) -> ObserverConfig:
    return ObserverConfig(
        database_path=tmp_path / "state" / "statememory.db",
        projects_root=tmp_path / "Projects",
        generated_root=tmp_path / "Knowledge" / "LogicLab" / "Generated",
        provenance=ProvenanceConfig(
            nvm_root=tmp_path / "nvm",
            uv_root=tmp_path / "uv",
            rustup_root=tmp_path / "rustup",
        ),
    )


def test_debounce_collapses_many_events_for_one_collector():
    queue = DebouncedCollectorQueue(delay_ms=250)
    for index in range(20):
        queue.note("projects", now=index / 1000)

    assert queue.ready(now=0.20) == []
    assert queue.ready(now=0.30) == ["projects"]
    assert queue.ready(now=1.0) == []


def test_classifier_ignores_statememory_generated_and_export_writes(tmp_path):
    config = make_config(tmp_path)

    assert classify_changed_path(
        config.generated_root / "Systems" / "BEAR Runtime.md", config
    ) == set()
    assert classify_changed_path(
        config.export_root / "current-v1.json", config
    ) == set()


def test_classifier_routes_only_approved_project_and_manager_paths(tmp_path):
    config = make_config(tmp_path)
    project = config.projects_root / "example-project"

    assert classify_changed_path(project / ".git" / "HEAD", config) == {"projects"}
    assert classify_changed_path(project / "Cargo.toml", config) == {"project-descriptors"}
    assert classify_changed_path(project / ".venv" / "pyvenv.cfg", config) == {
        "project-python-environments"
    }
    assert classify_changed_path(config.provenance.nvm_root / "versions" / "node", config) == {"nvm"}
    assert classify_changed_path(project / "src" / "main.rs", config) == set()


def test_approved_watch_paths_are_bounded_and_skip_source_tree(tmp_path):
    from statememory.resident_observer import approved_watch_paths

    config = make_config(tmp_path)
    project = config.projects_root / "example-project"
    (project / ".git" / "refs" / "heads").mkdir(parents=True)
    (project / "src").mkdir()
    (project / ".venv").mkdir()
    config.provenance.nvm_root.mkdir(parents=True)

    watched = set(approved_watch_paths(config))

    assert config.projects_root in watched
    assert project in watched
    assert project / ".git" in watched
    assert project / ".git" / "refs" / "heads" in watched
    assert project / ".venv" in watched
    assert project / "src" not in watched
    assert config.generated_root not in watched
    assert config.export_root not in watched


def test_resident_observer_publishes_durable_event_after_targeted_refresh(tmp_path, monkeypatch):
    import statememory.resident_observer as resident
    from statememory.database import initialize_database, record_event

    config = make_config(tmp_path)
    initialize_database(config.database_path)
    event_id = record_event(
        config.database_path,
        occurred_at="2026-08-19T19:00:01Z",
        recorded_at="2026-08-19T19:00:01Z",
        event_type="project_discovered",
        category="project",
        subject="example-project",
        source="statememory-live",
        observation_type="observed",
        confidence="direct",
        after_state={
            "name": "example-project",
            "path": str(config.projects_root / "example-project"),
            "types": ["rust"],
            "git": {
                "is_repo": True,
                "branch": "main",
                "head": "a" * 40,
                "last_commit_at": "2026-08-19T19:00:01Z",
                "remote": "https://github.com/example/example-project",
                "dirty": False,
            },
        },
    )
    order = []

    def targeted(*args, **kwargs):
        order.append("targeted-and-snapshot-complete")
        return [event_id]

    monkeypatch.setattr(resident, "run_targeted_observation", targeted)
    observer = resident.ResidentObserver(
        config,
        event_publisher=lambda event: order.append(f"published:{event['event_id']}"),
    )

    assert observer._process_collector("projects", "2026-08-19T19:00:01Z") == [event_id]
    assert order == ["targeted-and-snapshot-complete", f"published:sm-{event_id}"]
