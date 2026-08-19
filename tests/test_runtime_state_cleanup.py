import json
import sqlite3
import tempfile
import unittest
from pathlib import Path

from statememory.database import (
    initialize_database,
    prune_runtime_alias_states,
    put_observed_state,
    record_event,
)


class RuntimeStateCleanupTests(unittest.TestCase):
    def test_prunes_only_duplicate_runtime_alias_state_and_preserves_history(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"
            initialize_database(database_path)

            record_event(
                database_path,
                occurred_at="2026-08-18T20:00:00-04:00",
                recorded_at="2026-08-18T20:00:00-04:00",
                event_type="runtime_discovered",
                category="software",
                subject="git @ /usr/bin/git",
                source="statememory-scan",
                observation_type="observed",
                confidence="direct",
                after_state={"name": "git", "real_path": "/usr/bin/git"},
            )

            alias_state = {
                "name": "git",
                "executable_path": "/bin/git",
                "real_path": "/usr/bin/git",
                "version": "git version 2.53.0",
                "scope": "system",
                "provenance_hint": "system-path",
            }
            canonical_state = dict(alias_state, executable_path="/usr/bin/git")
            unrelated_state = {
                "name": "node",
                "executable_path": "/opt/node/bin/node",
                "real_path": "/opt/node/bin/node",
                "version": "v24.0.0",
                "scope": "custom",
                "provenance_hint": "path",
            }

            put_observed_state(
                database_path,
                state_type="runtime",
                subject="git @ /bin/git",
                observed_at="2026-08-18T20:00:00-04:00",
                state=alias_state,
            )
            put_observed_state(
                database_path,
                state_type="runtime",
                subject="git @ /usr/bin/git",
                observed_at="2026-08-18T20:00:00-04:00",
                state=canonical_state,
            )
            put_observed_state(
                database_path,
                state_type="runtime",
                subject="node @ /opt/node/bin/node",
                observed_at="2026-08-18T20:00:00-04:00",
                state=unrelated_state,
            )

            removed = prune_runtime_alias_states(
                database_path,
                canonical_subjects={
                    ("git", "/usr/bin/git"): "git @ /usr/bin/git",
                },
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
                event_count = connection.execute(
                    "SELECT COUNT(*) FROM events"
                ).fetchone()[0]
                canonical_json = connection.execute(
                    "SELECT state_json FROM observed_states "
                    "WHERE state_type='runtime' AND subject=?",
                    ("git @ /usr/bin/git",),
                ).fetchone()[0]
            finally:
                connection.close()

            self.assertEqual(removed, 1)
            self.assertEqual(
                subjects,
                ["git @ /usr/bin/git", "node @ /opt/node/bin/node"],
            )
            self.assertEqual(event_count, 1)
            self.assertEqual(json.loads(canonical_json), canonical_state)


if __name__ == "__main__":
    unittest.main()
