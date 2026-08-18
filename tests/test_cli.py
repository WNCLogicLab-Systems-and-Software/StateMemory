import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

from statememory.cli import main
from statememory.history import list_events


APT_LOG = """\
Start-Date: 2026-08-18  18:33:00
Commandline: apt install obsidian
Install: obsidian:amd64 (1.13.7)
End-Date: 2026-08-18  18:33:04
"""


class ReconstructionCliTests(unittest.TestCase):
    def test_dry_run_does_not_create_database(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            log_path = root / "history.log"
            database_path = root / "statememory.db"
            log_path.write_text(APT_LOG, encoding="utf-8")
            output = io.StringIO()

            with redirect_stdout(output):
                exit_code = main(
                    [
                        "reconstruct-apt",
                        "--database",
                        str(database_path),
                        "--apt-log",
                        str(log_path),
                        "--utc-offset",
                        "+00:00",
                        "--history-start",
                        "2026-08-17T00:00:00+00:00",
                        "--dry-run",
                    ]
                )

            payload = json.loads(output.getvalue())
            self.assertEqual(exit_code, 0)
            self.assertFalse(database_path.exists())
            self.assertTrue(payload["dry_run"])
            self.assertEqual(payload["candidates"], 1)
            self.assertEqual(payload["eligible"], 1)

    def test_import_mode_creates_idempotent_history(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            log_path = root / "history.log"
            database_path = root / "statememory.db"
            log_path.write_text(APT_LOG, encoding="utf-8")
            arguments = [
                "reconstruct-apt",
                "--database",
                str(database_path),
                "--apt-log",
                str(log_path),
                "--utc-offset",
                "+00:00",
                "--history-start",
                "2026-08-17T00:00:00+00:00",
                "--recorded-at",
                "2026-08-18T20:00:00+00:00",
            ]

            first_output = io.StringIO()
            with redirect_stdout(first_output):
                self.assertEqual(main(arguments), 0)

            second_output = io.StringIO()
            with redirect_stdout(second_output):
                self.assertEqual(main(arguments), 0)

            first = json.loads(first_output.getvalue())
            second = json.loads(second_output.getvalue())
            events = list_events(database_path)

            self.assertEqual(first["imported"], 1)
            self.assertEqual(first["duplicates"], 0)
            self.assertEqual(second["imported"], 0)
            self.assertEqual(second["duplicates"], 1)
            self.assertEqual(len(events), 1)
            self.assertEqual(events[0]["subject"], "obsidian")


if __name__ == "__main__":
    unittest.main()
