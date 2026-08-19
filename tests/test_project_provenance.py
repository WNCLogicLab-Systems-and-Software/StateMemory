import hashlib
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from statememory.project_descriptors import (
    collect_project_descriptors,
    fingerprint_project_environment,
)
from statememory.project_environment_scan import collect_project_python_environments
from statememory.project_scan import collect_projects, scan_projects


def _project(path: Path) -> dict[str, object]:
    return {
        "name": path.name,
        "path": str(path),
        "types": [],
        "git": {
            "is_repo": False,
            "branch": None,
            "head": None,
            "last_commit_at": None,
            "remote": None,
            "dirty": False,
        },
    }


def _write_executable(path: Path, output: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        "#!/bin/sh\n"
        f"printf '%s\\n' {output!r}\n",
        encoding="utf-8",
    )
    path.chmod(0o755)


class ProjectProvenanceTests(unittest.TestCase):
    def test_missing_project_root_is_incomplete_not_authoritative_empty(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            missing = Path(temporary_directory) / "missing-projects"
            result = collect_projects(missing)

        self.assertFalse(result.complete)
        self.assertEqual(result.projects, ())
        self.assertEqual(result.status, "root-unavailable")
        self.assertEqual(scan_projects(missing), [])

    def test_project_local_venv_remains_distinct_from_base_interpreter(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            project = root / "Projects" / "demo"
            project.mkdir(parents=True)
            base_python = root / "base/bin/python3"
            _write_executable(base_python, "Python 3.14.4")
            environment = project / ".venv"
            (environment / "bin").mkdir(parents=True)
            (environment / "pyvenv.cfg").write_text(
                "home = /do/not/store/this/content\n",
                encoding="utf-8",
            )
            (environment / "bin/python").symlink_to(base_python)

            result = collect_project_python_environments([_project(project)])

        self.assertTrue(result.complete)
        self.assertEqual(len(result.states), 1)
        state = result.states[0]
        self.assertEqual(state["manager"], "venv")
        self.assertEqual(state["scope"], "project")
        self.assertEqual(state["project"], "demo")
        self.assertEqual(state["install_root"], str(environment))
        self.assertEqual(state["real_path"], str(base_python.resolve()))
        self.assertEqual(state["version"], "Python 3.14.4")
        self.assertNotIn("do/not/store", repr(state))

    def test_package_json_fingerprint_keeps_only_node_requirement(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            project = Path(temporary_directory) / "demo"
            project.mkdir()
            payload = {
                "engines": {"node": ">=22.13.0"},
                "scripts": {"secret": "do-not-store-this"},
                "privateField": "do-not-store-this-either",
            }
            content = json.dumps(payload, sort_keys=True)
            (project / "package.json").write_text(content, encoding="utf-8")

            state = fingerprint_project_environment(_project(project))

        self.assertIsNotNone(state)
        descriptor = state["descriptors"][0]
        self.assertEqual(descriptor["path"], "package.json")
        self.assertEqual(descriptor["size"], len(content.encode("utf-8")))
        self.assertEqual(
            descriptor["sha256"],
            hashlib.sha256(content.encode("utf-8")).hexdigest(),
        )
        self.assertEqual(descriptor["requirements"], {"node": ">=22.13.0"})
        stored = repr(state)
        self.assertNotIn("do-not-store-this", stored)
        self.assertNotIn("privateField", stored)
        self.assertNotIn("scripts", stored)

    def test_safe_selector_parsers_store_only_runtime_requirements(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            project = Path(temporary_directory) / "demo"
            project.mkdir()
            (project / ".nvmrc").write_text("22.13.0\n", encoding="utf-8")
            (project / ".node-version").write_text("22.13.0\n", encoding="utf-8")
            (project / ".python-version").write_text("3.14\n", encoding="utf-8")
            (project / "pyproject.toml").write_text(
                '[project]\nrequires-python = ">=3.11"\nname = "must-not-persist"\n',
                encoding="utf-8",
            )
            (project / "rust-toolchain").write_text("stable\n", encoding="utf-8")
            (project / "rust-toolchain.toml").write_text(
                '[toolchain]\nchannel = "1.90.0"\ncomponents = ["do-not-store"]\n',
                encoding="utf-8",
            )
            (project / "package-lock.json").write_text(
                '{"secret":"lockfile-content-must-not-persist"}',
                encoding="utf-8",
            )

            state = fingerprint_project_environment(_project(project))

        self.assertIsNotNone(state)
        descriptors = {item["path"]: item for item in state["descriptors"]}
        self.assertEqual(descriptors[".nvmrc"]["requirements"], {"node": "22.13.0"})
        self.assertEqual(descriptors[".node-version"]["requirements"], {"node": "22.13.0"})
        self.assertEqual(descriptors[".python-version"]["requirements"], {"python": "3.14"})
        self.assertEqual(descriptors["pyproject.toml"]["requirements"], {"python": ">=3.11"})
        self.assertEqual(descriptors["rust-toolchain"]["requirements"], {"rust": "stable"})
        self.assertEqual(descriptors["rust-toolchain.toml"]["requirements"], {"rust": "1.90.0"})
        self.assertNotIn("requirements", descriptors["package-lock.json"])
        stored = repr(state)
        self.assertNotIn("must-not-persist", stored)
        self.assertNotIn("do-not-store", stored)
        self.assertNotIn("lockfile-content", stored)

    def test_descriptor_collector_marks_read_failure_incomplete(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            project = Path(temporary_directory) / "demo"
            project.mkdir()
            (project / "package.json").write_text("{}", encoding="utf-8")

            with patch(
                "statememory.project_descriptors._fingerprint",
                side_effect=OSError("secret filesystem diagnostic"),
            ):
                result = collect_project_descriptors([_project(project)])

        self.assertFalse(result.complete)
        self.assertEqual(result.states, ())
        self.assertEqual(result.status, "descriptor-read-failed")
        self.assertNotIn("secret filesystem diagnostic", repr(result))

    def test_requirement_values_are_bounded_and_single_line(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            project = Path(temporary_directory) / "demo"
            project.mkdir()
            oversized = ">=" + ("9" * 600) + "\nignore-this-line"
            (project / "package.json").write_text(
                json.dumps({"engines": {"node": oversized}}),
                encoding="utf-8",
            )

            state = fingerprint_project_environment(_project(project))

        self.assertIsNotNone(state)
        value = state["descriptors"][0]["requirements"]["node"]
        self.assertLessEqual(len(value), 240)
        self.assertNotIn("\n", value)
        self.assertNotIn("ignore-this-line", value)


if __name__ == "__main__":
    unittest.main()
