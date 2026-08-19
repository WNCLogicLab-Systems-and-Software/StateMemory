import tempfile
import unittest
from pathlib import Path

from statememory.database import get_observed_state, initialize_database
from statememory.history import list_events
from statememory.lifecycle import reconcile_removals
from statememory.observer import record_observation


class ProvenanceLifecycleTests(unittest.TestCase):
    def test_active_on_path_change_updates_current_state_without_history_event(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database = Path(temporary_directory) / "statememory.db"
            initialize_database(database)
            subject = "node [nvm] @ /home/test/.nvm/versions/node/v22.13.0"
            base = {
                "kind": "node",
                "manager": "nvm",
                "install_root": "/home/test/.nvm/versions/node/v22.13.0",
                "version": "v22.13.0",
                "active_on_path": False,
            }

            first = record_observation(
                database,
                state_type="runtime",
                subject=subject,
                state=base,
                observed_at="2026-08-18T23:00:00-04:00",
                category="software",
                first_event_type="runtime_discovered",
                changed_event_type="runtime_state_changed",
                ignored_fields=("active_on_path",),
            )
            second = record_observation(
                database,
                state_type="runtime",
                subject=subject,
                state={**base, "active_on_path": True},
                observed_at="2026-08-18T23:15:00-04:00",
                category="software",
                first_event_type="runtime_discovered",
                changed_event_type="runtime_state_changed",
                ignored_fields=("active_on_path",),
            )

            events = list_events(database, limit=10)
            current = get_observed_state(database, state_type="runtime", subject=subject)

        self.assertTrue(first.changed)
        self.assertFalse(second.changed)
        self.assertEqual(len(events), 1)
        self.assertTrue(current["active_on_path"])

    def test_incomplete_coverage_never_removes_runtime(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database = Path(temporary_directory) / "statememory.db"
            initialize_database(database)
            subject = "python [uv] @ /home/test/.local/share/uv/python/cpython-3.14"
            state = {
                "kind": "python",
                "manager": "uv",
                "source": "uv",
                "install_root": "/home/test/.local/share/uv/python/cpython-3.14",
                "active_on_path": False,
            }
            record_observation(
                database,
                state_type="runtime",
                subject=subject,
                state=state,
                observed_at="2026-08-18T23:00:00-04:00",
                category="software",
                first_event_type="runtime_discovered",
                changed_event_type="runtime_state_changed",
            )

            removed = reconcile_removals(
                database,
                state_type="runtime",
                current_subjects=set(),
                complete=False,
                observed_at="2026-08-18T23:15:00-04:00",
                category="software",
                removed_event_type="runtime_removed",
                state_filter=lambda _subject, current: current.get("source") == "uv",
            )

            current = get_observed_state(database, state_type="runtime", subject=subject)
            events = list_events(database, limit=10)

        self.assertEqual(removed, [])
        self.assertIsNotNone(current)
        self.assertEqual(len(events), 1)

    def test_complete_disappearance_records_one_removal_and_deletes_current_state(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            database = Path(temporary_directory) / "statememory.db"
            initialize_database(database)
            subject = "python [uv] @ /home/test/.local/share/uv/python/cpython-3.14"
            state = {
                "kind": "python",
                "manager": "uv",
                "source": "uv",
                "install_root": "/home/test/.local/share/uv/python/cpython-3.14",
                "active_on_path": False,
            }
            record_observation(
                database,
                state_type="runtime",
                subject=subject,
                state=state,
                observed_at="2026-08-18T23:00:00-04:00",
                category="software",
                first_event_type="runtime_discovered",
                changed_event_type="runtime_state_changed",
            )

            first = reconcile_removals(
                database,
                state_type="runtime",
                current_subjects=set(),
                complete=True,
                observed_at="2026-08-18T23:15:00-04:00",
                category="software",
                removed_event_type="runtime_removed",
                state_filter=lambda _subject, current: current.get("source") == "uv",
            )
            second = reconcile_removals(
                database,
                state_type="runtime",
                current_subjects=set(),
                complete=True,
                observed_at="2026-08-18T23:30:00-04:00",
                category="software",
                removed_event_type="runtime_removed",
                state_filter=lambda _subject, current: current.get("source") == "uv",
            )

            current = get_observed_state(database, state_type="runtime", subject=subject)
            events = list_events(database, limit=10)

        self.assertEqual(len(first), 1)
        self.assertTrue(first[0].changed)
        self.assertEqual(second, [])
        self.assertIsNone(current)
        self.assertEqual(len(events), 2)
        self.assertEqual(events[0]["event_type"], "runtime_removed")
        self.assertEqual(events[0]["before_state"], state)
        self.assertIsNone(events[0]["after_state"])

    def test_generic_removal_supports_project_and_project_environment_state(self):
        cases = (
            ("project", "demo", "project", "project_discovered", "project_state_changed", "project_removed"),
            (
                "project_environment",
                "demo",
                "project",
                "project_environment_discovered",
                "project_environment_changed",
                "project_environment_removed",
            ),
        )
        for state_type, subject, category, first_type, changed_type, removed_type in cases:
            with self.subTest(state_type=state_type):
                with tempfile.TemporaryDirectory() as temporary_directory:
                    database = Path(temporary_directory) / "statememory.db"
                    initialize_database(database)
                    state = {"project": "demo", "marker": state_type}
                    record_observation(
                        database,
                        state_type=state_type,
                        subject=subject,
                        state=state,
                        observed_at="2026-08-18T23:00:00-04:00",
                        category=category,
                        first_event_type=first_type,
                        changed_event_type=changed_type,
                    )
                    removed = reconcile_removals(
                        database,
                        state_type=state_type,
                        current_subjects=set(),
                        complete=True,
                        observed_at="2026-08-18T23:15:00-04:00",
                        category=category,
                        removed_event_type=removed_type,
                    )
                    events = list_events(database, limit=10)

                self.assertEqual(len(removed), 1)
                self.assertEqual(events[0]["event_type"], removed_type)


if __name__ == "__main__":
    unittest.main()
