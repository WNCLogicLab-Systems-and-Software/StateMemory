import os
import sqlite3
import stat
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from statememory.database import initialize_database


class DatabaseInitializationTests(unittest.TestCase):
    def test_initialize_database_creates_versioned_core_schema(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"

            initialize_database(database_path)

            connection = sqlite3.connect(database_path)
            try:
                schema_version = connection.execute(
                    "SELECT version FROM schema_version"
                ).fetchone()
                tables = {
                    row[0]
                    for row in connection.execute(
                        "SELECT name FROM sqlite_master WHERE type = 'table'"
                    )
                }
            finally:
                connection.close()

            self.assertEqual(schema_version, (3,))
            self.assertTrue(
                {
                    "schema_version",
                    "events",
                    "software_instances",
                    "projects",
                    "snapshots",
                    "observed_states",
                    "collector_coverage",
                }.issubset(tables)
            )

    def test_initialize_database_enforces_private_persistent_permissions(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            state_dir = Path(temporary_directory) / "state"
            database_path = state_dir / "statememory.db"

            previous_umask = os.umask(0)
            try:
                initialize_database(database_path)
            finally:
                os.umask(previous_umask)

            self.assertEqual(stat.S_IMODE(state_dir.stat().st_mode), 0o700)
            self.assertEqual(stat.S_IMODE(database_path.stat().st_mode), 0o600)

    def test_initialize_database_rejects_existing_database_symlink(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            target_path = root / "elsewhere.db"
            database_path = root / "statememory.db"

            sqlite3.connect(target_path).close()
            database_path.symlink_to(target_path)

            with self.assertRaisesRegex(RuntimeError, "symlink"):
                initialize_database(database_path)

    def test_initialize_database_rejects_symlinked_state_directory(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            real_state_dir = root / "real-state"
            state_dir = root / "state"
            database_path = state_dir / "statememory.db"

            real_state_dir.mkdir()
            state_dir.symlink_to(real_state_dir, target_is_directory=True)

            with self.assertRaisesRegex(RuntimeError, "symlink"):
                initialize_database(database_path)

            self.assertFalse((real_state_dir / "statememory.db").exists())

    def test_initialize_database_rejects_state_directory_owned_by_other_user(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            state_dir = Path(temporary_directory) / "state"
            database_path = state_dir / "statememory.db"
            state_dir.mkdir()

            foreign_uid = os.geteuid() + 1

            with patch(
                "statememory.database.os.geteuid",
                return_value=foreign_uid,
            ):
                with self.assertRaisesRegex(RuntimeError, "owned"):
                    initialize_database(database_path)

            self.assertFalse(database_path.exists())

    def test_initialize_database_rejects_database_owned_by_other_user(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            state_dir = Path(temporary_directory) / "state"
            database_path = state_dir / "statememory.db"

            state_dir.mkdir()
            sqlite3.connect(database_path).close()

            foreign_uid = os.geteuid() + 1
            real_stat = Path.stat

            def fake_stat(path, *args, **kwargs):
                result = real_stat(path, *args, **kwargs)
                if Path(path) == database_path:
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
                with self.assertRaisesRegex(RuntimeError, "owned"):
                    initialize_database(database_path)

    def test_events_table_contains_history_and_provenance_fields(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"

            initialize_database(database_path)

            connection = sqlite3.connect(database_path)
            try:
                columns = {
                    row[1]
                    for row in connection.execute("PRAGMA table_info(events)")
                }
            finally:
                connection.close()

            self.assertTrue(
                {
                    "id",
                    "occurred_at",
                    "recorded_at",
                    "event_type",
                    "category",
                    "subject",
                    "source",
                    "observation_type",
                    "confidence",
                    "before_state",
                    "after_state",
                    "details",
                    "event_key",
                    "source_event_id",
                }.issubset(columns)
            )


if __name__ == "__main__":
    unittest.main()
