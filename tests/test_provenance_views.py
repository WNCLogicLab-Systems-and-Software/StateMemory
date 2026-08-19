import tempfile
import unittest
from pathlib import Path

from statememory.provenance_views import render_system_provenance


class SystemProvenanceViewTests(unittest.TestCase):
    def test_system_provenance_renders_coverage_multiple_runtimes_and_projects(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / "Generated"
            runtimes = [
                {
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
                },
                {
                    "kind": "node",
                    "name": "node",
                    "version": "v22.13.0",
                    "manager": "nvm",
                    "scope": "user",
                    "source": "nvm",
                    "install_root": "/home/test/.nvm/versions/node/v22.13.0",
                    "executable_path": "/home/test/.nvm/versions/node/v22.13.0/bin/node",
                    "real_path": "/home/test/.nvm/versions/node/v22.13.0/bin/node",
                    "project": None,
                    "active_on_path": True,
                    "provenance_hint": "nvm",
                },
                {
                    "kind": "node",
                    "name": "node",
                    "version": "v24.1.0",
                    "manager": "nvm",
                    "scope": "user",
                    "source": "nvm",
                    "install_root": "/home/test/.nvm/versions/node/v24.1.0",
                    "executable_path": "/home/test/.nvm/versions/node/v24.1.0/bin/node",
                    "real_path": "/home/test/.nvm/versions/node/v24.1.0/bin/node",
                    "project": None,
                    "active_on_path": False,
                    "provenance_hint": "nvm",
                },
                {
                    "kind": "python",
                    "name": "python3",
                    "version": "Python 3.14.4",
                    "manager": "venv",
                    "scope": "project",
                    "source": "project-venv",
                    "install_root": "/home/test/Projects/demo/.venv",
                    "executable_path": "/home/test/Projects/demo/.venv/bin/python",
                    "real_path": "/usr/bin/python3.14",
                    "project": "demo",
                    "active_on_path": False,
                    "provenance_hint": "project-venv",
                },
            ]
            projects = [{"name": "demo", "path": "/home/test/Projects/demo"}]
            descriptors = [
                {
                    "project": "demo",
                    "project_path": "/home/test/Projects/demo",
                    "descriptors": [
                        {
                            "path": "package.json",
                            "size": 42,
                            "sha256": "a" * 64,
                            "requirements": {"node": ">=22.13.0"},
                        }
                    ],
                }
            ]
            coverage = {
                "projects": {"complete": True, "status": None},
                "path": {"complete": True, "status": None},
                "nvm": {"complete": True, "status": None},
                "uv": {"complete": True, "status": "not-installed"},
                "rustup": {"complete": True, "status": "not-installed"},
            }

            paths = render_system_provenance(
                root,
                observed_at="2026-08-18T23:30:00-04:00",
                runtimes=runtimes,
                projects=projects,
                project_environment_states=descriptors,
                coverage=coverage,
                recent_events=[],
            )

            page = root / "Systems" / "System Provenance.md"
            text = page.read_text(encoding="utf-8")

        self.assertEqual(paths, (page,))
        self.assertIn("# 🧬 System Provenance", text)
        self.assertIn("Setup History", text)
        self.assertIn("nvm", text)
        self.assertIn("not-installed", text)
        self.assertIn("v22.13.0", text)
        self.assertIn("v24.1.0", text)
        self.assertIn("/home/test/.nvm/versions/node/v22.13.0", text)
        self.assertIn("package.json", text)
        self.assertIn(">=22.13.0", text)
        self.assertIn("[[Generated/Projects/Details/demo\\|demo]]", text)
        node_links = [line for line in text.splitlines() if "v22.13.0" in line or "v24.1.0" in line]
        self.assertEqual(len(node_links), 2)
        self.assertNotEqual(node_links[0].split("|")[1], node_links[1].split("|")[1])


if __name__ == "__main__":
    unittest.main()
