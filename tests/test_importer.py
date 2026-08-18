import gzip
import sqlite3
import tempfile
import unittest
from pathlib import Path

from statememory.apt_history import parse_apt_history
from statememory.apt_logs import read_apt_history_files
from statememory.database import initialize_database
from statememory.importer import import_event_candidates


class AptLogReaderTests(unittest.TestCase):
    def test_reads_plain_and_gzip_logs_in_supplied_order(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            plain_path = root / "history.log"
            gzip_path = root / "history.log.1.gz"
            plain_path.write_text("plain transaction\n", encoding="utf-8")
            with gzip.open(gzip_path, "wt", encoding="utf-8") as stream:
                stream.write("compressed transaction\n")

            content = read_apt_history_files([gzip_path, plain_path])

            self.assertEqual(
                content,
                "compressed transaction\n\nplain transaction\n",
            )


class EventImporterTests(unittest.TestCase):
    def test_filters_history_start_and_is_idempotent(self):
        log_text = """\
Start-Date: 2026-08-16  10:00:00
Commandline: apt install oldpkg
Install: oldpkg:amd64 (1.0)
End-Date: 2026-08-16  10:00:01

Start-Date: 2026-08-18  10:00:00
Commandline: apt install newpkg
Install: newpkg:amd64 (2.0)
End-Date: 2026-08-18  10:00:01
"""
        candidates = parse_apt_history(log_text, utc_offset="-04:00")

        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"
            initialize_database(database_path)

            first = import_event_candidates(
                database_path,
                candidates,
                recorded_at="2026-08-18T19:30:00-04:00",
                history_start="2026-08-17T00:00:00-04:00",
            )
            second = import_event_candidates(
                database_path,
                candidates,
                recorded_at="2026-08-18T19:31:00-04:00",
                history_start="2026-08-17T00:00:00-04:00",
            )

            connection = sqlite3.connect(database_path)
            try:
                rows = connection.execute(
                    "SELECT subject, recorded_at FROM events ORDER BY id"
                ).fetchall()
            finally:
                connection.close()

            self.assertEqual(first.considered, 2)
            self.assertEqual(first.filtered, 1)
            self.assertEqual(first.imported, 1)
            self.assertEqual(first.duplicates, 0)
            self.assertEqual(second.imported, 0)
            self.assertEqual(second.duplicates, 1)
            self.assertEqual(rows, [("newpkg", "2026-08-18T19:30:00-04:00")])


if __name__ == "__main__":
    unittest.main()
