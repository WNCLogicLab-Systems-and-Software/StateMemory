import os
import stat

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
