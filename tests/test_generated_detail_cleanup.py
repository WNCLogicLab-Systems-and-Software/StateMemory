import tempfile
import unittest
from pathlib import Path

from statememory.generated_cleanup import prune_generated_detail_views
from statememory.renderers import render_generated_views


def _project(name: str) -> dict[str, object]:
    return {
        "name": name,
        "path": f"/home/test/Projects/{name}",
        "types": ["python"],
        "git": {
            "is_repo": False,
            "branch": None,
            "head": None,
            "last_commit_at": None,
            "remote": None,
            "dirty": False,
        },
    }


def _runtime(*, project: str | None = None) -> dict[str, object]:
    if project is None:
        return {
            "kind": "python",
            "name": "python3",
            "version": "Python 3.14.4",
            "manager": "system",
            "scope": "system",
            "source": "path",
            "install_root": "/usr",
            "executable_path": "/usr/bin/python3",
            "real_path": "/usr/bin/python3.14",
            "project": None,
            "active_on_path": True,
            "provenance_hint": "system-path",
        }
    return {
        "kind": "python",
        "name": "python3",
        "version": "Python 3.14.4",
        "manager": "venv",
        "scope": "project",
        "source": "project-venv",
        "install_root": f"/home/test/Projects/{project}/.venv",
        "executable_path": f"/home/test/Projects/{project}/.venv/bin/python",
        "real_path": "/usr/bin/python3.14",
        "project": project,
        "active_on_path": False,
        "provenance_hint": "project-venv",
    }


class GeneratedDetailCleanupTests(unittest.TestCase):
    def test_stale_project_and_runtime_detail_notes_are_pruned(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / "Generated"
            render_generated_views(
                root,
                observed_at="2026-08-18T23:00:00-04:00",
                projects=[_project("old-project")],
                runtimes=[_runtime()],
                daily_events=[],
            )
            old_project = root / "Projects" / "Details" / "old-project.md"
            old_runtime = root / "Systems" / "Runtimes" / "python3.md"
            self.assertTrue(old_project.exists())
            self.assertTrue(old_runtime.exists())

            current_projects = [_project("new-project")]
            current_runtimes = [_runtime(), _runtime(project="new-project")]
            render_generated_views(
                root,
                observed_at="2026-08-18T23:15:00-04:00",
                projects=current_projects,
                runtimes=current_runtimes,
                daily_events=[],
            )
            removed = prune_generated_detail_views(
                root,
                projects=current_projects,
                runtimes=current_runtimes,
            )

            runtime_notes = sorted((root / "Systems" / "Runtimes").glob("*.md"))
            project_notes = sorted((root / "Projects" / "Details").glob("*.md"))

            self.assertEqual(
                {path.name for path in removed},
                {"old-project.md", "python3.md"},
            )
            self.assertFalse(old_project.exists())
            self.assertFalse(old_runtime.exists())
            self.assertEqual([path.name for path in project_notes], ["new-project.md"])
            self.assertEqual(len(runtime_notes), 2)
            self.assertTrue(
                all(path.name.startswith("python3 —") for path in runtime_notes)
            )

    def test_incomplete_coverage_can_preserve_prior_detail_notes(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / "Generated"
            render_generated_views(
                root,
                observed_at="2026-08-18T23:00:00-04:00",
                projects=[_project("known-project")],
                runtimes=[_runtime()],
                daily_events=[],
            )
            project_note = root / "Projects" / "Details" / "known-project.md"
            runtime_note = root / "Systems" / "Runtimes" / "python3.md"

            removed = prune_generated_detail_views(
                root,
                projects=[],
                runtimes=[],
                prune_projects=False,
                prune_runtimes=False,
            )

            self.assertEqual(removed, ())
            self.assertTrue(project_note.exists())
            self.assertTrue(runtime_note.exists())


if __name__ == "__main__":
    unittest.main()
