import sqlite3
import tempfile
import unittest
from pathlib import Path

from statememory.database import initialize_database, put_observed_state
from statememory.runtime_scan import RuntimeSpec
from statememory.scanner import run_scan


class RuntimeReconciliationTests(unittest.TestCase):
    def test_scan_migrates_legacy_alias_state_to_stable_subject_without_event(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects_root = root / "projects"
            generated_root = root / "generated"
            bin_dir = root / "bin"
            projects_root.mkdir()
            bin_dir.mkdir()

            real_executable = root / "demo-runtime-real"
            real_executable.write_text(
                "#!/bin/sh\necho 'Demo Runtime 1.2.3'\n",
                encoding="utf-8",
            )
            real_executable.chmod(0o755)
            alias = bin_dir / "demo-runtime"
            alias.symlink_to(real_executable)

            database_path = root / "statememory.db"
            initialize_database(database_path)
            put_observed_state(
                database_path,
                state_type="runtime",
                subject="demo @ /old/path/demo-runtime",
                observed_at="2026-08-18T20:00:00-04:00",
                state={
                    "name": "demo",
                    "executable_path": "/old/path/demo-runtime",
                    "real_path": str(real_executable.resolve()),
                    "version": "Demo Runtime 1.2.3",
                    "scope": "custom",
                    "provenance_hint": "path",
                },
            )

            run_scan(
                database_path=database_path,
                projects_root=projects_root,
                generated_root=generated_root,
                observed_at="2026-08-18T20:15:00-04:00",
                runtime_search_path=str(bin_dir),
                runtime_specs=(
                    RuntimeSpec("demo", ("demo-runtime",), ("--version",)),
                ),
            )

            connection = sqlite3.connect(database_path)
            try:
                subjects = [
                    row[0]
                    for row in connection.execute(
                        "SELECT subject FROM observed_states "
                        "WHERE state_type='runtime' ORDER BY subject"
                    )
                ]
                event_count = connection.execute("SELECT COUNT(*) FROM events").fetchone()[0]
            finally:
                connection.close()

            self.assertEqual(
                subjects,
                [f"demo [path] @ {real_executable.resolve()}"],
            )
            self.assertEqual(event_count, 0)


if __name__ == "__main__":
    unittest.main()
