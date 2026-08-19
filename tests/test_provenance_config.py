import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from statememory.config import load_provenance_config
from statememory.provenance import CollectorResult, provenance_config_from_mapping


class ProvenanceConfigTests(unittest.TestCase):
    def test_defaults_enable_bounded_collectors(self):
        config = provenance_config_from_mapping({})

        self.assertTrue(config.nvm_enabled)
        self.assertTrue(config.uv_enabled)
        self.assertTrue(config.rustup_enabled)
        self.assertIsNone(config.nvm_root)
        self.assertIsNone(config.uv_root)
        self.assertIsNone(config.rustup_root)
        self.assertTrue(config.project_environments_enabled)
        self.assertEqual(config.project_environment_names, (".venv", "venv"))
        self.assertTrue(config.project_descriptors)

    def test_explicit_manager_root_expands_home(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            with patch.dict(os.environ, {"HOME": temporary_directory}, clear=False):
                config = provenance_config_from_mapping(
                    {
                        "provenance": {
                            "runtime_managers": {
                                "nvm": {"enabled": True, "root": "~/.custom-nvm"}
                            }
                        }
                    }
                )

        self.assertEqual(
            config.nvm_root,
            Path(temporary_directory) / ".custom-nvm",
        )

    def test_overrides_can_disable_collectors_and_choose_project_env_names(self):
        config = provenance_config_from_mapping(
            {
                "provenance": {
                    "runtime_managers": {
                        "nvm": {"enabled": False},
                        "uv": {"enabled": False},
                        "rustup": {"enabled": False},
                    },
                    "project_environments": {
                        "enabled": False,
                        "names": [".python-env"],
                    },
                    "project_descriptors": False,
                }
            }
        )

        self.assertFalse(config.nvm_enabled)
        self.assertFalse(config.uv_enabled)
        self.assertFalse(config.rustup_enabled)
        self.assertFalse(config.project_environments_enabled)
        self.assertEqual(config.project_environment_names, (".python-env",))
        self.assertFalse(config.project_descriptors)

    def test_invalid_or_blank_root_is_rejected(self):
        for root in ("", "   ", 42):
            with self.subTest(root=root):
                with self.assertRaises(ValueError):
                    provenance_config_from_mapping(
                        {
                            "provenance": {
                                "runtime_managers": {
                                    "nvm": {"root": root}
                                }
                            }
                        }
                    )

    def test_collector_result_is_immutable(self):
        result = CollectorResult(
            collector_id="path",
            complete=True,
            states=({"kind": "git"},),
        )
        self.assertEqual(result.collector_id, "path")
        with self.assertRaises(AttributeError):
            result.complete = False

    def test_main_config_loader_returns_provenance_config(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            path = Path(temporary_directory) / "config.json"
            path.write_text(
                json.dumps(
                    {
                        "schema_version": 1,
                        "projects_root": "~/Projects",
                        "provenance": {
                            "runtime_managers": {
                                "nvm": {"enabled": False}
                            }
                        },
                    }
                ),
                encoding="utf-8",
            )

            provenance = load_provenance_config(path)

        self.assertFalse(provenance.nvm_enabled)
        self.assertTrue(provenance.uv_enabled)
        self.assertTrue(provenance.rustup_enabled)


if __name__ == "__main__":
    unittest.main()
