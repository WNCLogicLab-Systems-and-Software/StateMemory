import os
from pathlib import Path
import stat
from unittest.mock import patch

from statememory.database import initialize_database
from statememory.snapshot_export import publish_current_snapshot


def test_snapshot_publication_enforces_private_export_permissions(tmp_path):
    database_path = tmp_path / "state" / "statememory.db"
    export_path = tmp_path / "export" / "current-v1.json"
    initialize_database(database_path)

    previous_umask = os.umask(0)
    try:
        publish_current_snapshot(
            database_path,
            export_path,
            generated_at="2026-08-20T06:30:00Z",
        )
    finally:
        os.umask(previous_umask)

    assert stat.S_IMODE(export_path.parent.stat().st_mode) == 0o700
    assert stat.S_IMODE(export_path.stat().st_mode) == 0o600


def test_snapshot_publication_rejects_symlinked_export_directory(tmp_path):
    database_path = tmp_path / "state" / "statememory.db"
    real_export_dir = tmp_path / "real-export"
    export_dir = tmp_path / "export"
    export_path = export_dir / "current-v1.json"

    initialize_database(database_path)
    real_export_dir.mkdir()
    export_dir.symlink_to(real_export_dir, target_is_directory=True)

    try:
        publish_current_snapshot(
            database_path,
            export_path,
            generated_at="2026-08-20T06:30:00Z",
        )
    except RuntimeError as exc:
        assert "symlink" in str(exc)
    else:
        raise AssertionError("RuntimeError not raised")

    assert not (real_export_dir / "current-v1.json").exists()


def test_snapshot_publication_rejects_export_directory_owned_by_other_user(tmp_path):
    database_path = tmp_path / "state" / "statememory.db"
    export_dir = tmp_path / "export"
    export_path = export_dir / "current-v1.json"

    initialize_database(database_path)
    export_dir.mkdir()

    foreign_uid = os.geteuid() + 1
    real_stat = Path.stat

    def fake_stat(path, *args, **kwargs):
        result = real_stat(path, *args, **kwargs)
        if Path(path) == export_dir:
            values = list(result)
            values[4] = foreign_uid
            return os.stat_result(values)
        return result

    with patch.object(
        Path,
        "stat",
        autospec=True,
        side_effect=fake_stat,
    ):
        try:
            publish_current_snapshot(
                database_path,
                export_path,
                generated_at="2026-08-20T06:30:00Z",
            )
        except RuntimeError as exc:
            assert "owned" in str(exc)
        else:
            raise AssertionError("RuntimeError not raised")

    assert not export_path.exists()
