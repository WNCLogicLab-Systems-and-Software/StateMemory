import sqlite3
import tempfile
import unittest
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
                        """
                        SELECT name
                        FROM sqlite_master
                        WHERE type = 'table'
                        """
                    )
                }
            finally:
                connection.close()

            self.assertEqual(schema_version, (2,))
            self.assertTrue(
                {
                    "schema_version",
                    "events",
                    "software_instances",
                    "projects",
                    "snapshots",
                    "observed_states",
                }.issubset(tables)
            )

    def test_events_table_contains_history_and_provenance_fields(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"

            initialize_database(database_path)

            connection = sqlite3.connect(database_path)
            try:
                columns = {
                    row[1]
                    for row in connection.execute(
                        "PRAGMA table_info(events)"
                    )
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
                }.issubset(columns)
            )


if __name__ == "__main__":
    unittest.main()
