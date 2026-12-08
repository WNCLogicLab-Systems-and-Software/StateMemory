import json
import tempfile
import unittest
from pathlib import Path

from statememory.project_metadata import load_project_metadata


class ProjectMetadataTests(unittest.TestCase):
    def test_loads_category_and_status_without_guessing_missing_projects(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            path = Path(temporary_directory) / "projects.json"
            path.write_text(
                json.dumps(
                    {
                        "schema_version": 1,
                        "projects": {
                            "example-project": {
                                "category": "Core / Systems",
                                "status": "active",
                            },
                            "example-business": {
                                "category": "Business",
                                "status": "active",
                            },
                        },
                    }
                ),
                encoding="utf-8",
            )

            metadata = load_project_metadata(path)

            self.assertEqual(
                metadata["example-project"],
                {"category": "Core / Systems", "status": "active"},
            )
            self.assertNotIn("unknown-project", metadata)

    def test_missing_file_is_empty_and_invalid_status_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            self.assertEqual(load_project_metadata(root / "missing.json"), {})

            path = root / "projects.json"
            path.write_text(
                json.dumps(
                    {
                        "schema_version": 1,
                        "projects": {
                            "demo": {
                                "category": "Tools",
                                "status": "whatever",
                            }
                        },
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaises(ValueError):
                load_project_metadata(path)


if __name__ == "__main__":
    unittest.main()
