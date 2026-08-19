import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

from statememory.cli import main


class ScanCliTests(unittest.TestCase):
    def test_scan_dry_run_uses_configured_roots_without_writes(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects = root / "Projects"
            generated = root / "Generated"
            database = root / "state" / "statememory.db"
            projects.mkdir()
            (projects / "demo").mkdir()
            config = root / "config.json"
            config.write_text(
                json.dumps(
                    {
                        "projects_root": str(projects),
                        "generated_root": str(generated),
                        "provenance": {
                            "runtime_managers": {
                                "nvm": {"enabled": False},
                                "uv": {"enabled": False},
                                "rustup": {"enabled": False}
                            },
                            "project_environments": {"enabled": False},
                            "project_descriptors": False
                        }
                    }
                ),
                encoding="utf-8",
            )
            output = io.StringIO()

            with redirect_stdout(output):
                exit_code = main(
                    [
                        "scan",
                        "--config",
                        str(config),
                        "--database",
                        str(database),
                        "--observed-at",
                        "2026-08-18T19:00:00-04:00",
                        "--dry-run",
                    ]
                )

            payload = json.loads(output.getvalue())
            self.assertEqual(exit_code, 0)
            self.assertTrue(payload["dry_run"])
            self.assertEqual(payload["projects"], 1)
            self.assertIn("runtimes", payload)
            self.assertIn("changes", payload)
            self.assertIn("generated_files", payload)
            self.assertEqual(payload["project_environments"], 0)
            self.assertEqual(payload["project_descriptors"], 0)
            self.assertIn("coverage", payload)
            self.assertFalse(payload["coverage"]["nvm"]["complete"] is False)
            self.assertEqual(payload["coverage"]["nvm"]["status"], "disabled")
            self.assertFalse(database.exists())
            self.assertFalse(generated.exists())


if __name__ == "__main__":
    unittest.main()
