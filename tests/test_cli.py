import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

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


class ScanRegenerationCliTests(unittest.TestCase):
    def test_real_scan_regenerates_bear_views_as_backstop(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            config_path = root / "config.json"
            config_path.write_text("{}", encoding="utf-8")
            database_path = root / "state" / "statememory.db"
            projects_root = root / "Projects"
            generated_root = root / "Generated"
            result = SimpleNamespace(
                changes=0,
                coverage={},
                dry_run=False,
                generated_files=5,
                project_descriptors=0,
                project_environments=0,
                projects=0,
                runtimes=0,
            )

            output = io.StringIO()
            with (
                patch("statememory.cli.run_scan", return_value=result),
                patch(
                    "statememory.cli.render_bear_views_safely",
                    return_value=tuple(generated_root / f"bear-{index}.md" for index in range(8)),
                ) as render_bear,
                redirect_stdout(output),
            ):
                exit_code = main(
                    [
                        "scan",
                        "--config",
                        str(config_path),
                        "--database",
                        str(database_path),
                        "--projects-root",
                        str(projects_root),
                        "--generated-root",
                        str(generated_root),
                        "--observed-at",
                        "2026-08-19T19:00:00Z",
                    ]
                )

            self.assertEqual(exit_code, 0)
            render_bear.assert_called_once_with(
                generated_root,
                database_path,
                observed_at="2026-08-19T19:00:00Z",
            )
            payload = json.loads(output.getvalue())
            self.assertEqual(payload["generated_files"], 13)


class ResidentObserverCliTests(unittest.TestCase):
    def test_observe_dispatches_resident_service_with_bounded_path_overrides(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            database_path = root / "state" / "statememory.db"
            projects_root = root / "Projects"
            generated_root = root / "Knowledge" / "Generated"
            config_path = root / "config.json"
            config_path.write_text("{}", encoding="utf-8")

            with patch("statememory.cli.run_resident_service") as run_service:
                exit_code = main(
                    [
                        "observe",
                        "--config",
                        str(config_path),
                        "--database",
                        str(database_path),
                        "--projects-root",
                        str(projects_root),
                        "--generated-root",
                        str(generated_root),
                    ]
                )

            self.assertEqual(exit_code, 0)
            run_service.assert_called_once()
            observer_config = run_service.call_args.args[0]
            stop_event = run_service.call_args.kwargs["stop_event"]
            self.assertEqual(observer_config.database_path, database_path)
            self.assertEqual(observer_config.projects_root, projects_root)
            self.assertEqual(observer_config.generated_root, generated_root)
            self.assertFalse(stop_event.is_set())

    def test_keyboard_interrupt_requests_clean_shutdown(self):
        with patch(
            "statememory.cli.run_resident_service",
            side_effect=KeyboardInterrupt,
        ) as run_service:
            self.assertEqual(main(["observe"]), 0)

        stop_event = run_service.call_args.kwargs["stop_event"]
        self.assertTrue(stop_event.is_set())


if __name__ == "__main__":
    unittest.main()
