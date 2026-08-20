import os
import sqlite3
import subprocess
import tempfile
import unittest
from pathlib import Path

from statememory.database import initialize_database
from statememory.history import list_events
from statememory.observer import record_observation
from statememory.project_scan import scan_projects
from statememory.runtime_scan import RuntimeSpec, scan_runtimes


class SchemaMigrationTests(unittest.TestCase):
    def test_initialize_database_upgrades_v1_without_losing_events(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"
            connection = sqlite3.connect(database_path)
            try:
                connection.executescript(
                    """
                    CREATE TABLE schema_version (version INTEGER NOT NULL);
                    INSERT INTO schema_version (version) VALUES (1);
                    CREATE TABLE events (
                        id INTEGER PRIMARY KEY,
                        occurred_at TEXT NOT NULL,
                        recorded_at TEXT NOT NULL,
                        event_type TEXT NOT NULL,
                        category TEXT NOT NULL,
                        subject TEXT NOT NULL,
                        source TEXT NOT NULL,
                        observation_type TEXT NOT NULL,
                        confidence TEXT NOT NULL,
                        before_state TEXT,
                        after_state TEXT,
                        details TEXT,
                        event_key TEXT NOT NULL UNIQUE
                    );
                    CREATE TABLE software_instances (id INTEGER PRIMARY KEY);
                    CREATE TABLE projects (id INTEGER PRIMARY KEY);
                    CREATE TABLE snapshots (id INTEGER PRIMARY KEY);
                    """
                )
                connection.execute(
                    """
                    INSERT INTO events (
                        occurred_at, recorded_at, event_type, category, subject,
                        source, observation_type, confidence, event_key
                    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
                    """,
                    (
                        "2026-08-18T10:00:00-04:00",
                        "2026-08-18T19:00:00-04:00",
                        "software_installed",
                        "software",
                        "example",
                        "apt-history",
                        "reconstructed",
                        "high",
                        "legacy-event",
                    ),
                )
                connection.commit()
            finally:
                connection.close()

            initialize_database(database_path)

            connection = sqlite3.connect(database_path)
            try:
                version = connection.execute(
                    "SELECT version FROM schema_version"
                ).fetchone()[0]
                event_count = connection.execute(
                    "SELECT COUNT(*) FROM events"
                ).fetchone()[0]
                state_table = connection.execute(
                    """
                    SELECT name FROM sqlite_master
                    WHERE type='table' AND name='observed_states'
                    """
                ).fetchone()
            finally:
                connection.close()

            self.assertEqual(version, 3)
            self.assertEqual(event_count, 1)
            self.assertEqual(state_table, ("observed_states",))


class ProjectScannerTests(unittest.TestCase):
    def test_scan_projects_reads_git_metadata_without_storing_file_names(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            project = root / "demo"
            project.mkdir()
            subprocess.run(["git", "init", "-q", str(project)], check=True)
            subprocess.run(
                ["git", "-C", str(project), "config", "user.name", "Test"],
                check=True,
            )
            subprocess.run(
                [
                    "git",
                    "-C",
                    str(project),
                    "config",
                    "user.email",
                    "test@example.com",
                ],
                check=True,
            )
            (project / "pyproject.toml").write_text("", encoding="utf-8")
            (project / "file.txt").write_text("one", encoding="utf-8")
            subprocess.run(["git", "-C", str(project), "add", "."], check=True)
            subprocess.run(
                ["git", "-C", str(project), "commit", "-qm", "initial"],
                check=True,
            )
            subprocess.run(
                [
                    "git",
                    "-C",
                    str(project),
                    "remote",
                    "add",
                    "origin",
                    "https://secret@example.com/acme/demo.git",
                ],
                check=True,
            )

            events = scan_projects(root, observed_at="2026-08-18T12:00:00-04:00")

            project_events = [
                event for event in events if event.event_type == "project_discovered"
            ]
            git_events = [
                event for event in events if event.event_type == "git_state_observed"
            ]
            self.assertEqual(len(project_events), 1)
            self.assertEqual(len(git_events), 1)
            self.assertNotIn("file.txt", str(project_events[0].after_state))
            self.assertNotIn("secret@example.com", str(git_events[0].after_state))


class RuntimeScannerTests(unittest.TestCase):
    def test_scan_runtimes_records_only_allowlisted_version_output(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            fake_runtime = root / "fake-runtime"
            fake_runtime.write_text("#!/bin/sh\necho 'fake 1.2.3'\n", encoding="utf-8")
            fake_runtime.chmod(0o755)

            events = scan_runtimes(
                [RuntimeSpec("fake", str(fake_runtime), ["--version"])],
                observed_at="2026-08-18T12:00:00-04:00",
            )

            self.assertEqual(len(events), 1)
            self.assertEqual(events[0].event_type, "runtime_observed")
            self.assertEqual(events[0].after_state["version"], "fake 1.2.3")


class ObservationPersistenceTests(unittest.TestCase):
    def test_record_observation_deduplicates_unchanged_state(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"
            initialize_database(database_path)

            first = record_observation(
                database_path,
                state_type="runtime",
                subject="python",
                state={"version": "Python 3.13.7"},
                observed_at="2026-08-18T12:00:00-04:00",
                source="runtime-scan",
                confidence="high",
            )
            second = record_observation(
                database_path,
                state_type="runtime",
                subject="python",
                state={"version": "Python 3.13.7"},
                observed_at="2026-08-18T12:10:00-04:00",
                source="runtime-scan",
                confidence="high",
            )

            self.assertIsNotNone(first)
            self.assertIsNone(second)
            events = list_events(database_path, limit=10)
            self.assertEqual(len(events), 1)


if __name__ == "__main__":
    unittest.main()
