import tempfile
import unittest
from pathlib import Path

from statememory.project_metadata_views import render_project_metadata_views


class ProjectMetadataViewTests(unittest.TestCase):
    def test_dashboard_groups_projects_and_creates_category_hubs(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / "Generated"
            projects = [
                {
                    "name": "example-project",
                    "path": "/home/test/Projects/example-project",
                    "types": ["rust"],
                    "git": {
                        "is_repo": True,
                        "branch": "master",
                        "head": "abcdef1234567890",
                        "last_commit_at": "2026-08-18T20:00:00-04:00",
                        "remote": "https://github.com/example/example-project.git",
                        "dirty": False,
                    },
                },
                {
                    "name": "example-business",
                    "path": "/home/test/Projects/example-business",
                    "types": ["node"],
                    "git": {
                        "is_repo": True,
                        "branch": "master",
                        "head": "1234567890abcdef",
                        "last_commit_at": "2026-08-18T20:05:00-04:00",
                        "remote": "https://github.com/example/example-business.git",
                        "dirty": False,
                    },
                },
            ]
            metadata = {
                "example-project": {"category": "Core / Systems", "status": "active"},
                "example-business": {"category": "Business", "status": "maintenance"},
            }

            paths = render_project_metadata_views(
                root,
                observed_at="2026-08-18T22:00:00-04:00",
                projects=projects,
                metadata=metadata,
                daily_events=[],
            )

            dashboard = root / "Projects" / "Dashboard.md"
            core = root / "Projects" / "Categories" / "Core - Systems.md"
            business = root / "Projects" / "Categories" / "Business.md"
            workbench = root / "Projects" / "Details" / "example-project.md"

            self.assertTrue(dashboard.exists())
            self.assertTrue(core.exists())
            self.assertTrue(business.exists())
            dashboard_text = dashboard.read_text(encoding="utf-8")
            self.assertIn("## Core / Systems", dashboard_text)
            self.assertIn("## Business", dashboard_text)
            self.assertIn("active", dashboard_text)
            self.assertIn("maintenance", dashboard_text)
            self.assertIn(
                "[[Generated/Projects/Details/example-project\\|example-project]]",
                dashboard_text,
            )
            self.assertNotIn(
                "[[Generated/Projects/Details/example-project|example-project]]",
                dashboard_text,
            )
            self.assertIn("Category: **Core / Systems**", workbench.read_text(encoding="utf-8"))
            self.assertIn("Status: **active**", workbench.read_text(encoding="utf-8"))
            self.assertIn("example-project", core.read_text(encoding="utf-8"))
            self.assertGreaterEqual(len(paths), 5)


if __name__ == "__main__":
    unittest.main()
