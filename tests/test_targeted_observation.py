from pathlib import Path
from types import SimpleNamespace

from statememory.config import ObserverConfig
from statememory.database import get_observed_state, initialize_database, list_collector_coverage
from statememory.provenance import CollectorResult, ProvenanceConfig
import statememory.targeted_observation as targeted


def make_config(tmp_path: Path) -> ObserverConfig:
    projects_root = tmp_path / "Projects"
    projects_root.mkdir()
    return ObserverConfig(
        database_path=tmp_path / "state" / "statememory.db",
        projects_root=projects_root,
        generated_root=tmp_path / "Generated",
        provenance=ProvenanceConfig(
            nvm_root=tmp_path / "nvm",
            uv_root=tmp_path / "uv",
            rustup_root=tmp_path / "rustup",
        ),
    )


def no_snapshot(*args, **kwargs):
    return None


def test_targeted_project_observation_records_only_meaningful_change(tmp_path, monkeypatch):
    config = make_config(tmp_path)
    initialize_database(config.database_path)
    project = {
        "name": "example-project",
        "path": str(config.projects_root / "example-project"),
        "types": ["rust"],
        "git": {
            "is_repo": True,
            "branch": "main",
            "head": "a" * 40,
            "last_commit_at": "2026-08-19T19:00:00Z",
            "remote": "https://github.com/example/example-project",
            "dirty": False,
        },
    }
    monkeypatch.setattr(
        targeted,
        "_collect_projects",
        lambda root: SimpleNamespace(complete=True, projects=(project,), status=None),
    )
    monkeypatch.setattr(targeted, "publish_current_snapshot", no_snapshot)

    first = targeted.run_targeted_observation(
        config.database_path, "projects", config, "2026-08-19T19:00:01Z"
    )
    second = targeted.run_targeted_observation(
        config.database_path, "projects", config, "2026-08-19T19:00:02Z"
    )

    assert len(first) == 1
    assert second == []
    assert get_observed_state(
        config.database_path, state_type="project", subject="example-project"
    )["git"]["branch"] == "main"
    coverage = {item.collector_id: item for item in list_collector_coverage(config.database_path)}
    assert coverage["projects"].delivery_mode == "live_watched"
    assert coverage["projects"].coverage_status == "healthy"


def test_targeted_descriptor_observation_records_bounded_environment_state(tmp_path, monkeypatch):
    config = make_config(tmp_path)
    initialize_database(config.database_path)
    projects = ({"name": "example-project", "path": str(config.projects_root / "example-project")},)
    monkeypatch.setattr(
        targeted,
        "_collect_projects",
        lambda root: SimpleNamespace(complete=True, projects=projects, status=None),
    )
    monkeypatch.setattr(
        targeted,
        "_collect_project_descriptors",
        lambda values: CollectorResult(
            "project-descriptors",
            True,
            ({
                "project": "example-project",
                "project_path": str(config.projects_root / "example-project"),
                "descriptors": [{"path": "Cargo.toml", "size": 3, "sha256": "b" * 64}],
            },),
        ),
    )
    monkeypatch.setattr(targeted, "publish_current_snapshot", no_snapshot)

    event_ids = targeted.run_targeted_observation(
        config.database_path,
        "project-descriptors",
        config,
        "2026-08-19T19:00:01Z",
    )

    assert len(event_ids) == 1
    assert get_observed_state(
        config.database_path, state_type="project_environment", subject="example-project"
    )["descriptors"][0]["path"] == "Cargo.toml"


def test_targeted_project_environment_records_runtime(tmp_path, monkeypatch):
    config = make_config(tmp_path)
    initialize_database(config.database_path)
    projects = ({"name": "example-project", "path": str(config.projects_root / "example-project")},)
    monkeypatch.setattr(
        targeted,
        "_collect_projects",
        lambda root: SimpleNamespace(complete=True, projects=projects, status=None),
    )
    state = {
        "kind": "python",
        "name": "python3",
        "version": "3.13.7",
        "manager": "venv",
        "scope": "project",
        "source": "project-venv",
        "install_root": str(config.projects_root / "example-project" / ".venv"),
        "executable_path": "/tmp/python",
        "real_path": "/tmp/python",
        "project": "example-project",
        "active_on_path": False,
        "provenance_hint": "project-venv",
        "probe_status": None,
    }
    monkeypatch.setattr(
        targeted,
        "_collect_project_python_environments",
        lambda values, names: CollectorResult("project-python-environments", True, (state,)),
    )
    monkeypatch.setattr(targeted, "_runtime_subject", lambda value: "python3 [venv] @ test")
    monkeypatch.setattr(targeted, "publish_current_snapshot", no_snapshot)

    event_ids = targeted.run_targeted_observation(
        config.database_path,
        "project-python-environments",
        config,
        "2026-08-19T19:00:01Z",
    )

    assert len(event_ids) == 1
    assert get_observed_state(
        config.database_path, state_type="runtime", subject="python3 [venv] @ test"
    )["source"] == "project-venv"


def test_targeted_managed_runtime_collector_records_only_its_source(tmp_path, monkeypatch):
    config = make_config(tmp_path)
    initialize_database(config.database_path)
    state = {
        "kind": "node",
        "name": "node",
        "version": "22.24.0",
        "manager": "nvm",
        "scope": "user",
        "source": "nvm",
        "install_root": str(config.provenance.nvm_root / "v22.24.0"),
        "executable_path": "/tmp/node",
        "real_path": "/tmp/node",
        "project": None,
        "active_on_path": False,
        "provenance_hint": "nvm",
        "probe_status": None,
    }
    monkeypatch.setattr(
        targeted,
        "_collect_nvm",
        lambda provenance: CollectorResult("nvm", True, (state,)),
    )
    monkeypatch.setattr(targeted, "_runtime_subject", lambda value: "node [nvm] @ test")
    monkeypatch.setattr(targeted, "publish_current_snapshot", no_snapshot)

    event_ids = targeted.run_targeted_observation(
        config.database_path, "nvm", config, "2026-08-19T19:00:01Z"
    )

    assert len(event_ids) == 1
    assert get_observed_state(
        config.database_path, state_type="runtime", subject="node [nvm] @ test"
    )["source"] == "nvm"
