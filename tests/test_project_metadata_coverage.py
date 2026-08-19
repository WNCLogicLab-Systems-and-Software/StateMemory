import tempfile
import unittest
from pathlib import Path

from statememory.provenance import ProvenanceConfig
from statememory.scanner import run_scan


class ProjectMetadataCoverageTests(unittest.TestCase):
    def test_unavailable_projects_root_preserves_prior_organized_detail_notes(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            projects = root / "Projects"
            project = projects / "demo"
            project.mkdir(parents=True)
            generated = root / "Generated"
            database = root / "state/statememory.db"
            metadata = {"demo": {"category": "Tools", "status": "active"}}
            config = ProvenanceConfig(
                nvm_enabled=False,
                uv_enabled=False,
                rustup_enabled=False,
            )

            run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:00:00-04:00",
                runtime_specs=(),
                project_metadata=metadata,
                provenance_config=config,
            )
            detail = generated / "Projects" / "Details" / "demo.md"
            category = generated / "Projects" / "Categories" / "Tools.md"
            self.assertTrue(detail.exists())
            self.assertTrue(category.exists())

            projects.rename(root / "Projects-offline")
            result = run_scan(
                database_path=database,
                projects_root=projects,
                generated_root=generated,
                observed_at="2026-08-18T23:15:00-04:00",
                runtime_specs=(),
                project_metadata=metadata,
                provenance_config=config,
            )

            self.assertFalse(result.coverage["projects"]["complete"])
            self.assertTrue(detail.exists())
            self.assertTrue(category.exists())


if __name__ == "__main__":
    unittest.main()
