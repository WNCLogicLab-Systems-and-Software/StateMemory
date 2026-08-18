import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

from statememory.cli import main
from statememory.database import initialize_database, record_event


APT_LOG = """\
Start-Date: 2026-08-18  18:33:00
Commandline: apt install obsidian
Install: obsidian:amd64 (1.13.7)
End-Date: 2026-08-18  18:33:04
"""


class OperationalCliTests(unittest.TestCase):
    def test_reconstruct_apt_uses_config_and_discovers_logs(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            apt_dir = root / "apt"
            apt_dir.mkdir()
            (apt_dir / "history.log").write_text(APT_LOG, encoding="utf-8")
            config_path = root / "config.json"
            config_path.write_text(
                json.dumps({"history_start": "2026-08-17T00:00:00-04:00"}),
                encoding="utf-8",
            )
            database_path = root / "state" / "statememory.db"
            output = io.StringIO()

            with redirect_stdout(output):
                exit_code = main(
                    [
                        "reconstruct-apt",
                        "--config",
                        str(config_path),
                        "--database",
                        str(database_path),
                        "--apt-dir",
                        str(apt_dir),
                        "--dry-run",
                    ]
                )

            payload = json.loads(output.getvalue())
            self.assertEqual(exit_code, 0)
            self.assertEqual(payload["eligible"], 1)
            self.assertEqual(payload["logs"], 1)
            self.assertFalse(database_path.exists())

    def test_history_summary_is_human_readable(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"
            initialize_database(database_path)
            record_event(
                database_path,
                occurred_at="2026-08-18T18:33:00-04:00",
                recorded_at="2026-08-18T19:00:00-04:00",
                event_type="software_installed",
                category="software",
                subject="obsidian",
                source="apt-history",
                observation_type="reconstructed",
                confidence="high",
                after_state={"version": "1.13.7"},
            )
            output = io.StringIO()

            with redirect_stdout(output):
                exit_code = main(
                    ["history", "--summary", "--database", str(database_path)]
                )

            text = output.getvalue()
            self.assertEqual(exit_code, 0)
            self.assertIn("StateMemory history summary", text)
            self.assertIn("Total events: 1", text)
            self.assertIn("reconstructed: 1", text)
            self.assertIn("software_installed: 1", text)


if __name__ == "__main__":
    unittest.main()
