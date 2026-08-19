import tempfile
import unittest
from pathlib import Path

from statememory.renderers import render_generated_views


class ObsidianNavigationTests(unittest.TestCase):
    def test_generated_views_create_clickable_detail_graph(self):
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
            daily_events = [
                {
                    "occurred_at": "2026-08-18T12:00:00-04:00",
                    "event_type": "software_installed",
                    "category": "software",
                    "subject": "obsidian",
                    "observation_type": "reconstructed",
                    "after_state": None,
                },
                {
                    "occurred_at": "2026-08-18T20:00:00-04:00",
                    "event_type": "project_discovered",
                    "category": "project",
                    "subject": "demo-project",
                    "observation_type": "observed",
                    "after_state": project,
                },
                {
                    "occurred_at": "2026-08-18T20:01:00-04:00",
                    "event_type": "runtime_discovered",
                    "category": "software",
                    "subject": "python3 @ /usr/bin/python3.14",
                    "observation_type": "observed",
                    "after_state": runtime,
                },
            ]

            generated = render_generated_views(
                generated_root,
                observed_at="2026-08-18T21:00:00-04:00",
                projects=[project],
                runtimes=[runtime],
                daily_events=daily_events,
            )

            dashboard = generated_root / "Projects" / "Dashboard.md"
            project_detail = generated_root / "Projects" / "Details" / "demo-project.md"
            workstation = generated_root / "Systems" / "Kubuntu Workstation.md"
            runtime_detail = generated_root / "Systems" / "Runtimes" / "python3.md"
            setup_history = generated_root / "Systems" / "Setup History.md"
            today = generated_root / "Daily" / "Today.md"

            self.assertEqual(len(generated), 7)
            self.assertTrue(project_detail.exists())
            self.assertTrue(runtime_detail.exists())
            self.assertTrue(setup_history.exists())

            dashboard_text = dashboard.read_text(encoding="utf-8")
            workstation_text = workstation.read_text(encoding="utf-8")
            today_text = today.read_text(encoding="utf-8")
            setup_text = setup_history.read_text(encoding="utf-8")

            self.assertIn(
                "[[Generated/Projects/Details/demo-project\\|demo-project]]",
                dashboard_text,
            )
            self.assertNotIn(
                "[[Generated/Projects/Details/demo-project|demo-project]]",
                dashboard_text,
            )
            self.assertIn(
                "[[Generated/Systems/Runtimes/python3\\|python3]]",
                workstation_text,
            )
            self.assertNotIn(
                "[[Generated/Systems/Runtimes/python3|python3]]",
                workstation_text,
            )
            self.assertIn("Live changes observed: **2**", today_text)
            self.assertIn(
                "[[Generated/Projects/Details/demo-project|demo-project details]]",
                today_text,
            )
            self.assertIn(
                "[[Generated/Systems/Runtimes/python3|python3 runtime details]]",
                today_text,
            )
            self.assertIn(
                "[[Generated/Systems/Setup History|Open full setup history →]]",
                today_text,
            )
            self.assertNotIn("Development runtimes\n", today_text)
            self.assertIn("Reconstructed events: **1**", setup_text)
            self.assertIn("Installed: **1**", setup_text)
            self.assertIn(
                "[[Generated/Daily/Today|Today]]",
                project_detail.read_text(encoding="utf-8"),
            )
            self.assertIn(
                "[[Generated/Systems/Kubuntu Workstation|Workstation]]",
                runtime_detail.read_text(encoding="utf-8"),
            )


if __name__ == "__main__":
    unittest.main()
