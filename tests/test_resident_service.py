import tempfile
import threading
from pathlib import Path
from unittest.mock import MagicMock, patch

import pytest

from statememory.config import ObserverConfig
from statememory.provenance import ProvenanceConfig
from statememory.resident_service import run_resident_service


def _config(root: Path) -> ObserverConfig:
    return ObserverConfig(
        database_path=root / "state" / "statememory.db",
        projects_root=root / "Projects",
        generated_root=root / "Knowledge" / "Generated",
        provenance=ProvenanceConfig(
            nvm_enabled=False,
            uv_enabled=False,
            rustup_enabled=False,
            project_environments_enabled=False,
            project_descriptors=False,
        ),
    )


def test_resident_service_assembles_two_local_servers_and_observer():
    with tempfile.TemporaryDirectory() as temporary_directory:
        root = Path(temporary_directory)
        stop = threading.Event()
        stop.set()
        live = MagicMock()
        bear = MagicMock()
        observer = MagicMock()

        with (
            patch("statememory.resident_service.LiveEventServer", return_value=live) as live_type,
            patch("statememory.resident_service.BearProvenanceServer", return_value=bear) as bear_type,
            patch("statememory.resident_service.ResidentObserver", return_value=observer) as observer_type,
        ):
            run_resident_service(
                _config(root),
                stop_event=stop,
                runtime_dir=root / "runtime",
                render_poll_seconds=0.01,
            )

        live_type.assert_called_once_with(socket_path=root / "runtime" / "live.sock")
        bear_type.assert_called_once_with(
            database_path=root / "state" / "statememory.db",
            socket_path=root / "runtime" / "bear-provenance.sock",
        )
        observer_type.assert_called_once()
        assert observer_type.call_args.kwargs["event_publisher"] is live.publish
        live.start.assert_called_once_with()
        bear.start.assert_called_once_with()
        observer.run.assert_called_once_with(stop)
        bear.close.assert_called_once_with()
        live.close.assert_called_once_with()


def test_resident_service_closes_servers_when_observer_fails():
    with tempfile.TemporaryDirectory() as temporary_directory:
        root = Path(temporary_directory)
        live = MagicMock()
        bear = MagicMock()
        observer = MagicMock()
        observer.run.side_effect = RuntimeError("observer failed")

        with (
            patch("statememory.resident_service.LiveEventServer", return_value=live),
            patch("statememory.resident_service.BearProvenanceServer", return_value=bear),
            patch("statememory.resident_service.ResidentObserver", return_value=observer),
        ):
            with pytest.raises(RuntimeError, match="observer failed"):
                run_resident_service(
                    _config(root),
                    runtime_dir=root / "runtime",
                    render_poll_seconds=0.01,
                )

        bear.close.assert_called_once_with()
        live.close.assert_called_once_with()


def test_resident_service_reconciles_projects_before_startup_snapshot():
    import json

    with tempfile.TemporaryDirectory() as temporary_directory:
        root = Path(temporary_directory)
        project = root / "Projects" / "RestartGap"
        project.mkdir(parents=True)

        stop = threading.Event()
        stop.set()
        live = MagicMock()
        bear = MagicMock()
        observer = MagicMock()

        with (
            patch("statememory.resident_service.LiveEventServer", return_value=live),
            patch("statememory.resident_service.BearProvenanceServer", return_value=bear),
            patch("statememory.resident_service.ResidentObserver", return_value=observer),
        ):
            run_resident_service(
                _config(root),
                stop_event=stop,
                runtime_dir=root / "runtime",
                render_poll_seconds=0.01,
            )

        snapshot_path = root / "state" / "export" / "current-v1.json"
        snapshot = json.loads(snapshot_path.read_text(encoding="utf-8"))
        project_names = {
            item["state"]["name"]
            for item in snapshot["states"]["projects"]
        }

        assert "RestartGap" in project_names
