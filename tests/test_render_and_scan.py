import tempfile
import unittest
from pathlib import Path

from statememory.database import initialize_database, record_event
from statememory.scanner import run_scan


class ScanOrchestrationTests(unittest.TestCase):
    def test_scan_writes_only_generated_views_and_is_quiet_when_unchanged(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects_root = root / "Projects"
            generated_root = root / "Knowledge" / "LogicLab" / "Generated"
            database_path = root / "state" / "statememory.db"
            projects_root.mkdir(parents=True)
            (projects_root / "plain-project").mkdir()
            (projects_root / "plain-project" / "package.json").write_text(
                "{}",
                encoding="utf-8",
            )

            initialize_database(database_path)
            record_event(
                database_path,
                occurred_at="2026-08-17T12:00:00-04:00",
                recorded_at="2026-08-18T18:00:00-04:00",
                event_type="software_installed",
                category="software",
                subject="old-package",
                source="apt-history",
                observation_type="reconstructed",
                confidence="high",
            )
            record_event(
                database_path,
                occurred_at="2026-08-18T12:00:00-04:00",
                recorded_at="2026-08-18T18:00:00-04:00",
                event_type="software_installed",
                category="software",
                subject="today-package",
                source="apt-history",
                observation_type="reconstructed",
                confidence="high",
            )

            runtime_bin = root / "bin"
            runtime_bin.mkdir()
            runtime = runtime_bin / "demo-runtime"
            runtime.write_text(
                "#!/bin/sh\necho 'Demo 9.0'\n",
                encoding="utf-8",
            )
            runtime.chmod(0o755)

            runtime_specs = (("demo", ("demo-runtime",), ("--version",)),)
            first = run_scan(
                database_path=database_path,
                projects_root=projects_root,
                generated_root=generated_root,
                observed_at="2026-08-18T19:00:00-04:00",
                runtime_search_path=str(runtime_bin),
                runtime_specs=runtime_specs,
            )
            second = run_scan(
                database_path=database_path,
                projects_root=projects_root,
                generated_root=generated_root,
                observed_at="2026-08-18T19:15:00-04:00",
                runtime_search_path=str(runtime_bin),
                runtime_specs=runtime_specs,
            )

            dashboard = generated_root / "Projects" / "Dashboard.md"
            workstation = generated_root / "Systems" / "Kubuntu Workstation.md"
            today = generated_root / "Daily" / "Today.md"
            dated = generated_root / "Daily" / "2026-08-18.md"
            self.assertEqual(first.changes, 2)
            self.assertEqual(second.changes, 0)
            self.assertEqual(first.generated_files, 4)
            self.assertEqual(second.generated_files, 4)
            self.assertTrue(dashboard.exists())
            self.assertTrue(workstation.exists())
            self.assertTrue(today.exists())
            self.assertTrue(dated.exists())
            self.assertIn("plain-project", dashboard.read_text(encoding="utf-8"))
            self.assertIn("Demo 9.0", workstation.read_text(encoding="utf-8"))

            today_text = today.read_text(encoding="utf-8")
            self.assertIn("Tuesday, August 18, 2026", today_text)
            self.assertIn("Projects visible: **1**", today_text)
            self.assertIn("Development runtimes: **1**", today_text)
            self.assertIn("Meaningful events today: **3**", today_text)
            self.assertIn("Directly observed: **2**", today_text)
            self.assertIn("Reconstructed: **1**", today_text)
            self.assertIn("Software installed: **1**", today_text)
            self.assertIn("plain-project", today_text)
            self.assertIn("Demo 9.0", today_text)
            self.assertIn("today-package", today_text)
            self.assertNotIn("old-package", today_text)
            self.assertEqual(dated.read_text(encoding="utf-8"), today_text)
            self.assertFalse(
                (root / "Knowledge" / "LogicLab" / "Home.md").exists()
            )

    def test_dry_run_does_not_create_database_or_generated_files(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects_root = root / "Projects"
            generated_root = root / "Generated"
            database_path = root / "state" / "statememory.db"
            projects_root.mkdir()

            result = run_scan(
                database_path=database_path,
                projects_root=projects_root,
                generated_root=generated_root,
                observed_at="2026-08-18T19:00:00-04:00",
                dry_run=True,
                runtime_specs=(),
            )

            self.assertTrue(result.dry_run)
            self.assertFalse(database_path.exists())
            self.assertFalse(generated_root.exists())


if __name__ == "__main__":
    unittest.main()
