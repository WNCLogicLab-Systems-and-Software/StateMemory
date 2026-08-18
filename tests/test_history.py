import tempfile
import unittest
from pathlib import Path

from statememory.database import initialize_database, record_event
from statememory.history import list_events


class HistoryQueryTests(unittest.TestCase):
    def test_list_events_returns_newest_first_with_decoded_state(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"

            initialize_database(database_path)

            record_event(
                database_path,
                occurred_at="2026-08-18T18:33:00-04:00",
                recorded_at="2026-08-18T19:00:00-04:00",
                event_type="software_installed",
                category="software",
                subject="Obsidian",
                source="dpkg",
                observation_type="reconstructed",
                confidence="high",
                after_state={
                    "present": True,
                    "version": "1.13.7",
                },
            )

            record_event(
                database_path,
                occurred_at="2026-08-18T19:05:00-04:00",
                recorded_at="2026-08-18T19:05:05-04:00",
                event_type="project_commit",
                category="project",
                subject="logiclab-statememory",
                source="git",
                observation_type="observed",
                confidence="direct",
                after_state={
                    "commit": "687292f",
                    "branch": "development",
                },
            )

            events = list_events(database_path, limit=10)

            self.assertEqual(len(events), 2)

            self.assertEqual(
                events[0]["subject"],
                "logiclab-statememory",
            )
            self.assertEqual(
                events[0]["observation_type"],
                "observed",
            )
            self.assertEqual(
                events[0]["after_state"],
                {
                    "commit": "687292f",
                    "branch": "development",
                },
            )

            self.assertEqual(
                events[1]["subject"],
                "Obsidian",
            )
            self.assertEqual(
                events[1]["after_state"],
                {
                    "present": True,
                    "version": "1.13.7",
                },
            )


if __name__ == "__main__":
    unittest.main()
