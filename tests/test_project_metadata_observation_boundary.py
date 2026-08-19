import tempfile
import unittest
from pathlib import Path

from statememory.scanner import run_scan


class ProjectMetadataObservationBoundaryTests(unittest.TestCase):
    def test_metadata_changes_reorganize_views_without_creating_history_events(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects_root = root / "Projects"
            generated_root = root / "Generated"
            database_path = root / "state" / "statememory.db"
            project = projects_root / "demo"
            project.mkdir(parents=True)

            first = run_scan(
                database_path=database_path,
                projects_root=projects_root,
                generated_root=generated_root,
                observed_at="2026-08-18T22:00:00-04:00",
                runtime_specs=(),
                project_metadata={
                    "demo": {"category": "Tools", "status": "active"}
                },
            )
            tools_category = (
                generated_root / "Projects" / "Categories" / "Tools.md"
            )
            self.assertTrue(tools_category.exists())

            second = run_scan(
                database_path=database_path,
                projects_root=projects_root,
                generated_root=generated_root,
                observed_at="2026-08-18T22:15:00-04:00",
                runtime_specs=(),
                project_metadata={
                    "demo": {"category": "Business", "status": "paused"}
                },
            )

            dashboard = generated_root / "Projects" / "Dashboard.md"
            text = dashboard.read_text(encoding="utf-8")

            self.assertEqual(first.changes, 1)
            self.assertEqual(second.changes, 0)
            self.assertIn("## Business", text)
            self.assertIn("paused", text)
            self.assertNotIn("## Tools", text)
            self.assertFalse(tools_category.exists())


if __name__ == "__main__":
    unittest.main()
