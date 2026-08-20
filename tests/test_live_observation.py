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
            (project / "file.txt").write_text("two", encoding="utf-8")

            projects = scan_projects(root)

            self.assertEqual(len(projects), 1)
            state = projects[0]
            self.assertEqual(state["name"], "demo")
            self.assertEqual(state["types"], ["python"])
            self.assertTrue(state["git"]["is_repo"])
            self.assertTrue(state["git"]["dirty"])
            self.assertEqual(
                state["git"]["remote"],
                "https://example.com/acme/demo.git",
            )
            self.assertNotIn("file.txt", repr(state))


class RuntimeScannerTests(unittest.TestCase):
    def test_scan_runtimes_records_path_version_scope_and_real_path(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            bin_dir = Path(temporary_directory) / "bin"
            bin_dir.mkdir()
            executable = bin_dir / "demo-runtime"
            executable.write_text(
                "#!/bin/sh\necho 'Demo Runtime 1.2.3'\n",
                encoding="utf-8",
            )
            executable.chmod(0o755)

            runtimes = scan_runtimes(
                specs=(RuntimeSpec("demo", ("demo-runtime",), ("--version",)),),
                search_path=str(bin_dir),
            )

            self.assertEqual(len(runtimes), 1)
            state = runtimes[0]
            self.assertEqual(state["name"], "demo")
            self.assertEqual(state["version"], "Demo Runtime 1.2.3")
            self.assertEqual(state["executable_path"], str(executable))
            self.assertEqual(state["real_path"], str(executable.resolve()))
            self.assertEqual(state["scope"], "custom")

    def test_scan_runtimes_deduplicates_path_aliases_to_same_real_executable(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            first_bin = root / "first-bin"
            second_bin = root / "second-bin"
            first_bin.mkdir()
            second_bin.mkdir()
            executable = root / "demo-runtime-real"
            executable.write_text(
                "#!/bin/sh\necho 'Demo Runtime 1.2.3'\n",
                encoding="utf-8",
            )
            executable.chmod(0o755)
            (first_bin / "demo-runtime").symlink_to(executable)
            (second_bin / "demo-runtime").symlink_to(executable)

            runtimes = scan_runtimes(
                specs=(RuntimeSpec("demo", ("demo-runtime",), ("--version",)),),
                search_path=os.pathsep.join((str(first_bin), str(second_bin))),
            )

            self.assertEqual(len(runtimes), 1)
            self.assertEqual(
                runtimes[0]["executable_path"],
                str(first_bin / "demo-runtime"),
            )
            self.assertEqual(runtimes[0]["real_path"], str(executable.resolve()))


class ObservationTests(unittest.TestCase):
    def test_unchanged_observation_creates_no_history_noise(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"
            initialize_database(database_path)
            state = {"branch": "development", "head": "abc", "dirty": False}

            first = record_observation(
                database_path,
                state_type="project",
                subject="demo",
                state=state,
                observed_at="2026-08-18T19:00:00-04:00",
                category="project",
                first_event_type="project_discovered",
                changed_event_type="project_state_changed",
            )
            second = record_observation(
                database_path,
                state_type="project",
                subject="demo",
                state=state,
                observed_at="2026-08-18T19:15:00-04:00",
                category="project",
                first_event_type="project_discovered",
                changed_event_type="project_state_changed",
            )
            changed = record_observation(
                database_path,
                state_type="project",
                subject="demo",
                state={"branch": "development", "head": "def", "dirty": False},
                observed_at="2026-08-18T19:30:00-04:00",
                category="project",
                first_event_type="project_discovered",
                changed_event_type="project_state_changed",
            )

            events = list_events(database_path, limit=10)
            self.assertTrue(first.changed)
            self.assertFalse(second.changed)
            self.assertTrue(changed.changed)
            self.assertEqual(len(events), 2)
            self.assertEqual(events[0]["event_type"], "project_state_changed")
            self.assertEqual(events[0]["observation_type"], "observed")
            self.assertEqual(events[1]["event_type"], "project_discovered")


if __name__ == "__main__":
    unittest.main()
