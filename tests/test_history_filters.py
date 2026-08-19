import tempfile
import unittest
from pathlib import Path

from statememory.database import initialize_database, record_event
from statememory.history import list_events_by_types


class HistoryFilterTests(unittest.TestCase):
    def test_list_events_by_types_returns_only_requested_types_newest_first(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"
            initialize_database(database_path)

            record_event(
                database_path,
                occurred_at="2026-08-18T10:00:00-04:00",
                recorded_at="2026-08-18T10:00:00-04:00",
                event_type="software_installed",
                category="software",
                subject="one",
                source="apt-history",
                observation_type="reconstructed",
                confidence="high",
            )
            record_event(
                database_path,
                occurred_at="2026-08-18T11:00:00-04:00",
                recorded_at="2026-08-18T11:00:00-04:00",
                event_type="project_state_changed",
                category="project",
                subject="demo",
                source="statememory-scan",
                observation_type="observed",
                confidence="direct",
            )
            record_event(
                database_path,
                occurred_at="2026-08-18T12:00:00-04:00",
                recorded_at="2026-08-18T12:00:00-04:00",
                event_type="software_upgraded",
                category="software",
                subject="two",
                source="apt-history",
                observation_type="reconstructed",
                confidence="high",
            )

            events = list_events_by_types(
                database_path,
                event_types=("software_installed", "software_upgraded"),
                limit=10,
            )

            self.assertEqual([event["subject"] for event in events], ["two", "one"])
            self.assertTrue(
                all(event["event_type"].startswith("software_") for event in events)
            )


if __name__ == "__main__":
    unittest.main()
