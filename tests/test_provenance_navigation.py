import tempfile
import unittest
from pathlib import Path

from statememory.renderers import render_generated_views


class ProvenanceNavigationTests(unittest.TestCase):
    def test_workstation_setup_and_project_details_cross_link_provenance(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / "Generated"
            projects = [
                {
                    "name": "one",
                    "path": "/home/test/Projects/one",
                    "types": ["python"],
                    "git": {"is_repo": False, "branch": None, "head": None, "last_commit_at": None, "remote": None, "dirty": False},
                },
                {
                    "name": "two",
                    "path": "/home/test/Projects/two",
                    "types": ["python"],
                    "git": {"is_repo": False, "branch": None, "head": None, "last_commit_at": None, "remote": None, "dirty": False},
                },
            ]
            runtimes = []
            for project_name in ("one", "two"):
                runtimes.append(
                    {
                        "kind": "python",
                        "name": "python3",
                        "version": "Python 3.14.4",
                        "manager": "venv",
                        "scope": "project",
                        "source": "project-venv",
                        "install_root": f"/home/test/Projects/{project_name}/.venv",
                        "executable_path": f"/home/test/Projects/{project_name}/.venv/bin/python",
                        "real_path": "/usr/bin/python3.14",
                        "project": project_name,
                        "active_on_path": False,
                        "provenance_hint": "project-venv",
                    }
                )
            descriptors = [
                {
                    "project": "one",
                    "project_path": "/home/test/Projects/one",
                    "descriptors": [
                        {"path": "pyproject.toml", "size": 10, "sha256": "a" * 64, "requirements": {"python": ">=3.11"}}
                    ],
                }
            ]

            render_generated_views(
                root,
                observed_at="2026-08-18T23:30:00-04:00",
                projects=projects,
                runtimes=runtimes,
                daily_events=[],
                project_environment_states=descriptors,
            )

            runtime_notes = list((root / "Systems" / "Runtimes").glob("python3*.md"))
            workstation = (root / "Systems" / "Kubuntu Workstation.md").read_text(encoding="utf-8")
            setup = (root / "Systems" / "Setup History.md").read_text(encoding="utf-8")
            one = (root / "Projects" / "Details" / "one.md").read_text(encoding="utf-8")

        self.assertEqual(len(runtime_notes), 2)
        self.assertNotEqual(runtime_notes[0].name, runtime_notes[1].name)
        self.assertIn("[[Generated/Systems/System Provenance|System Provenance]]", workstation)
        self.assertIn("[[Generated/Systems/System Provenance|System Provenance]]", setup)
        self.assertIn("## Environment / Provenance", one)
        self.assertIn("pyproject.toml", one)
        self.assertIn(">=3.11", one)
        self.assertIn("[[Generated/Systems/System Provenance|System Provenance]]", one)


if __name__ == "__main__":
    unittest.main()
