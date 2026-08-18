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

            self.assertEqual(schema_version, (1,))
            self.assertTrue(
                {
                    "schema_version",
                    "events",
                    "software_instances",
                    "projects",
                    "snapshots",
                }.issubset(tables)
            )


if __name__ == "__main__":
    unittest.main()
