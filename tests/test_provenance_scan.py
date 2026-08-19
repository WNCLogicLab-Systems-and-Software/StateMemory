import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from statememory.database import get_observed_state, list_observed_states
from statememory.history import list_events
from statememory.provenance import CollectorResult, ProvenanceConfig
from statememory.runtime_identity import runtime_subject
from statememory.runtime_scan import RuntimeSpec
from statememory.scanner import run_scan


def _write_executable(path: Path, output: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        "#!/bin/sh\n"
        f"printf '%s\\n' {output!r}\n",
        encoding="utf-8",
    )
    path.chmod(0o755)


class ProvenanceScanTests(unittest.TestCase):
    def _workspace(self, root: Path):
        projects = root / "Projects"
        project = projects / "demo"
        project.mkdir(parents=True)
        (project / "package.json").write_text(
            json.dumps({"engines": {"node": ">=22.13.0"}}),
            encoding="utf-8",
        )
        base_python = root / "base/bin/python3"
        _write_executable(base_python, "Python 3.14.4")
        environment = project / ".venv"
        (environment / "bin").mkdir(parents=True)
        (environment / "pyvenv.cfg").write_text("home = ignored\n", encoding="utf-8")
        (environment / "bin/python").symlink_to(base_python)
        nvm_root = root / ".nvm"
        _write_executable(nvm_root / "versions/node/v22.13.0/bin/node", "v22.13.0")
        return projects, project, nvm_root

    def test_first_scan_records_provenance_and_second_unchanged_scan_is_quiet(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects, _project, nvm_root = self._workspace(root)
            database = root / "state/statememory.db"
            generated = root / "Generated"
            config = ProvenanceConfig(
                nvm_root=nvm_root,
                uv_enabled=False,
                rustup_enabled=False,
            )

            first = run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:00:00-04:00",
                runtime_specs=(),
                provenance_config=config,
            )
            second = run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:15:00-04:00",
                runtime_specs=(),
                provenance_config=config,
            )
            events = list_events(database, limit=20)

        self.assertEqual(first.projects, 1)
        self.assertEqual(first.runtimes, 2)
        self.assertEqual(first.project_environments, 1)
        self.assertEqual(first.project_descriptors, 1)
        self.assertEqual(first.changes, 4)
        self.assertEqual(second.changes, 0)
        self.assertEqual(len(events), 4)
        self.assertTrue(first.coverage["nvm"]["complete"])
        self.assertTrue(first.coverage["projects"]["complete"])
        self.assertTrue(first.coverage["project-descriptors"]["complete"])

    def test_incomplete_nvm_collection_does_not_remove_prior_runtime(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects, _project, nvm_root = self._workspace(root)
            database = root / "state/statememory.db"
            generated = root / "Generated"
            config = ProvenanceConfig(
                nvm_root=nvm_root,
                uv_enabled=False,
                rustup_enabled=False,
            )
            run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:00:00-04:00",
                runtime_specs=(),
                provenance_config=config,
            )
            nvm_states = [
                state
                for _subject, state in list_observed_states(database, state_type="runtime")
                if state.get("source") == "nvm"
            ]
            subject = runtime_subject(nvm_states[0])

            with patch(
                "statememory.scanner.collect_nvm",
                return_value=CollectorResult("nvm", False, (), "not-readable"),
            ):
                result = run_scan(
                    database_path=database,
                    projects_root=projects,
                    generated_root=generated,
                    observed_at="2026-08-18T23:15:00-04:00",
                    runtime_specs=(),
                    provenance_config=config,
                )

            current = get_observed_state(database, state_type="runtime", subject=subject)
            events = list_events(database, limit=20)

        self.assertIsNotNone(current)
        self.assertFalse(result.coverage["nvm"]["complete"])
        self.assertNotIn("runtime_removed", {event["event_type"] for event in events})

    def test_incomplete_descriptor_collection_does_not_remove_prior_environment_state(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects, _project, nvm_root = self._workspace(root)
            database = root / "state/statememory.db"
            generated = root / "Generated"
            config = ProvenanceConfig(
                nvm_root=nvm_root,
                uv_enabled=False,
                rustup_enabled=False,
            )
            run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:00:00-04:00",
                runtime_specs=(),
                provenance_config=config,
            )

            with patch(
                "statememory.scanner.collect_project_descriptors",
                return_value=CollectorResult(
                    "project-descriptors",
                    False,
                    (),
                    "descriptor-read-failed",
                ),
            ):
                result = run_scan(
                    database_path=database,
                    projects_root=projects,
                    generated_root=generated,
                    observed_at="2026-08-18T23:15:00-04:00",
                    runtime_specs=(),
                    provenance_config=config,
                )

            current = get_observed_state(
                database,
                state_type="project_environment",
                subject="demo",
            )
            events = list_events(database, limit=20)

        self.assertIsNotNone(current)
        self.assertFalse(result.coverage["project-descriptors"]["complete"])
        self.assertEqual(
            result.coverage["project-descriptors"]["status"],
            "descriptor-read-failed",
        )
        self.assertNotIn(
            "project_environment_removed",
            {event["event_type"] for event in events},
        )

    def test_unavailable_projects_root_does_not_mass_remove_project_state(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects, _project, nvm_root = self._workspace(root)
            database = root / "state/statememory.db"
            generated = root / "Generated"
            config = ProvenanceConfig(
                nvm_root=nvm_root,
                uv_enabled=False,
                rustup_enabled=False,
            )
            run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:00:00-04:00",
                runtime_specs=(),
                provenance_config=config,
            )
            hidden = root / "Projects-offline"
            projects.rename(hidden)

            result = run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:15:00-04:00",
                runtime_specs=(),
                provenance_config=config,
            )

            project_state = get_observed_state(database, state_type="project", subject="demo")
            environment_state = get_observed_state(
                database,
                state_type="project_environment",
                subject="demo",
            )
            events = list_events(database, limit=20)

        self.assertFalse(result.coverage["projects"]["complete"])
        self.assertIsNotNone(project_state)
        self.assertIsNotNone(environment_state)
        event_types = {event["event_type"] for event in events}
        self.assertNotIn("project_removed", event_types)
        self.assertNotIn("project_environment_removed", event_types)

    def test_path_deactivation_is_not_runtime_removal_until_executable_disappears(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects = root / "Projects"
            projects.mkdir()
            bin_dir = root / "bin"
            executable = bin_dir / "demo-runtime"
            _write_executable(executable, "Demo Runtime 1.2.3")
            database = root / "state/statememory.db"
            generated = root / "Generated"
            specs = (RuntimeSpec("demo", ("demo-runtime",), ("--version",)),)

            run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:00:00-04:00",
                runtime_search_path=str(bin_dir),
                runtime_specs=specs,
            )
            stored = list_observed_states(database, state_type="runtime")
            self.assertEqual(len(stored), 1)
            subject = stored[0][0]

            deactivated = run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:15:00-04:00",
                runtime_search_path="",
                runtime_specs=specs,
            )
            inactive = get_observed_state(database, state_type="runtime", subject=subject)
            events_after_deactivation = list_events(database, limit=10)

            executable.unlink()
            removed = run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:30:00-04:00",
                runtime_search_path="",
                runtime_specs=specs,
            )
            current = get_observed_state(database, state_type="runtime", subject=subject)
            events_after_removal = list_events(database, limit=10)

        self.assertEqual(deactivated.changes, 0)
        self.assertIsNotNone(inactive)
        self.assertFalse(inactive["active_on_path"])
        self.assertEqual(
            [event["event_type"] for event in events_after_deactivation],
            ["runtime_discovered"],
        )
        self.assertEqual(removed.changes, 1)
        self.assertIsNone(current)
        self.assertEqual(events_after_removal[0]["event_type"], "runtime_removed")

    def test_dry_run_reports_provenance_without_writing(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects, _project, nvm_root = self._workspace(root)
            database = root / "state/statememory.db"
            generated = root / "Generated"

            result = run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:00:00-04:00",
                dry_run=True,
                runtime_specs=(),
                provenance_config=ProvenanceConfig(
                    nvm_root=nvm_root,
                    uv_enabled=False,
                    rustup_enabled=False,
                ),
            )

        self.assertTrue(result.dry_run)
        self.assertEqual(result.runtimes, 2)
        self.assertEqual(result.project_environments, 1)
        self.assertFalse(database.exists())
        self.assertFalse(generated.exists())


if __name__ == "__main__":
    unittest.main()
