import tempfile
import unittest
from pathlib import Path

from statememory.renderers import render_generated_views


class DailyDisplayCleanupTests(unittest.TestCase):
    def test_today_collapses_runtime_alias_duplicates_and_labels_detail_links(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            generated_root = Path(temporary_directory) / "Generated"
            project = {
                "name": "demo-project",
                "path": "/home/test/Projects/demo-project",
                "types": ["python"],
                "git": {
                    "is_repo": True,
                    "branch": "development",
                    "head": "abcdef1234567890",
                    "last_commit_at": "2026-08-18T20:00:00-04:00",
                    "remote": "https://github.com/example/demo-project.git",
                    "dirty": False,
                },
            }
            runtime = {
                "name": "python3",
                "version": "Python 3.14.4",
                "executable_path": "/usr/bin/python3",
                "real_path": "/usr/bin/python3.14",
                "scope": "system",
                "provenance_hint": "system-path",
            }
            alias_runtime = dict(runtime)
            alias_runtime["executable_path"] = "/bin/python3"

            daily_events = [
                {
                    "id": 1,
                    "occurred_at": "2026-08-18T20:00:00-04:00",
                    "event_type": "project_state_changed",
                    "category": "project",
                    "subject": "demo-project",
                    "observation_type": "observed",
                    "after_state": project,
                },
                {
                    "id": 2,
                    "occurred_at": "2026-08-18T20:02:00-04:00",
                    "event_type": "runtime_discovered",
                    "category": "software",
                    "subject": "python3 @ /bin/python3",
                    "observation_type": "observed",
                    "after_state": alias_runtime,
                },
                {
                    "id": 3,
                    "occurred_at": "2026-08-18T20:02:00-04:00",
                    "event_type": "runtime_discovered",
                    "category": "software",
                    "subject": "python3 @ /usr/bin/python3",
                    "observation_type": "observed",
                    "after_state": runtime,
                },
            ]

            render_generated_views(
                generated_root,
                observed_at="2026-08-18T21:00:00-04:00",
                projects=[project],
                runtimes=[runtime],
                daily_events=daily_events,
            )

            today_text = (generated_root / "Daily" / "Today.md").read_text(
                encoding="utf-8"
            )
            runtime_text = (
                generated_root / "Systems" / "Runtimes" / "python3.md"
            ).read_text(encoding="utf-8")

            self.assertIn("Live changes observed: **2**", today_text)
            self.assertEqual(today_text.count("**Runtime discovered**"), 1)
            self.assertIn(
                "[[Generated/Projects/Details/demo-project|demo-project details]]",
                today_text,
            )
            self.assertIn(
                "[[Generated/Systems/Runtimes/python3|python3 runtime details]]",
                today_text,
            )
            self.assertEqual(runtime_text.count("**Runtime discovered**"), 1)


if __name__ == "__main__":
    unittest.main()
