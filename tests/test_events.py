import json
import sqlite3
import tempfile
import unittest
from pathlib import Path

from statememory.database import initialize_database, record_event


class EventPersistenceTests(unittest.TestCase):
    def test_record_event_persists_reconstructed_event_and_provenance(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"

            initialize_database(database_path)

            event_id = record_event(
                database_path,
                occurred_at="2026-08-18T18:33:00-04:00",
                recorded_at="2026-08-18T18:57:00-04:00",
                event_type="software_installed",
                category="software",
                subject="Obsidian",
                source="dpkg",
                observation_type="reconstructed",
                confidence="high",
                before_state={"present": False},
                after_state={
                    "present": True,
                    "version": "1.13.7",
                },
                details={
                    "package": "obsidian",
                    "manager": "apt",
                },
            )

            connection = sqlite3.connect(database_path)
            try:
                row = connection.execute(
                    """
                    SELECT
                        occurred_at,
                        recorded_at,
                        event_type,
                        category,
                        subject,
                        source,
                        observation_type,
                        confidence,
                        before_state,
                        after_state,
                        details
                    FROM events
                    WHERE id = ?
                    """,
                    (event_id,),
                ).fetchone()
            finally:
                connection.close()

            self.assertIsNotNone(row)

            (
                occurred_at,
                recorded_at,
                event_type,
                category,
                subject,
                source,
                observation_type,
                confidence,
                before_state,
                after_state,
                details,
            ) = row

            self.assertEqual(occurred_at, "2026-08-18T18:33:00-04:00")
            self.assertEqual(recorded_at, "2026-08-18T18:57:00-04:00")
            self.assertEqual(event_type, "software_installed")
            self.assertEqual(category, "software")
            self.assertEqual(subject, "Obsidian")
            self.assertEqual(source, "dpkg")
            self.assertEqual(observation_type, "reconstructed")
            self.assertEqual(confidence, "high")

            self.assertEqual(json.loads(before_state), {"present": False})
            self.assertEqual(
                json.loads(after_state),
                {"present": True, "version": "1.13.7"},
            )
            self.assertEqual(
                json.loads(details),
                {"package": "obsidian", "manager": "apt"},
            )


class EventIdempotencyTests(unittest.TestCase):
    def test_record_event_returns_existing_id_for_duplicate_event(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database_path = Path(temporary_directory) / "statememory.db"
            initialize_database(database_path)

            arguments = {
                "occurred_at": "2026-08-18T18:33:00-04:00",
                "recorded_at": "2026-08-18T19:00:00-04:00",
                "event_type": "software_installed",
                "category": "software",
                "subject": "obsidian",
                "source": "apt-history",
                "observation_type": "reconstructed",
                "confidence": "high",
                "after_state": {"architecture": "amd64", "version": "1.13.7"},
                "details": {"commandline": "apt install obsidian"},
            }

            first_id = record_event(database_path, **arguments)
            second_id = record_event(database_path, **arguments)

            connection = sqlite3.connect(database_path)
            try:
                count = connection.execute("SELECT COUNT(*) FROM events").fetchone()[0]
            finally:
                connection.close()

            self.assertEqual(first_id, second_id)
            self.assertEqual(count, 1)


if __name__ == "__main__":
    unittest.main()
