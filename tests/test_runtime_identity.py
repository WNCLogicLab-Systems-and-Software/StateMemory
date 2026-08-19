import unittest

from statememory.provenance import CollectorResult
from statememory.runtime_identity import (
    reconcile_runtime_evidence,
    runtime_identity_key,
    runtime_subject,
)
from statememory.runtime_scan import DEFAULT_RUNTIME_SPECS


class RuntimeIdentityTests(unittest.TestCase):
    def test_default_path_specs_include_uv_and_rustup(self):
        names = {spec.name for spec in DEFAULT_RUNTIME_SPECS}
        self.assertTrue({"uv", "rustup"}.issubset(names))

    def test_project_venv_identity_does_not_collapse_to_base_python(self):
        system = {
            "kind": "python",
            "manager": "system",
            "scope": "system",
            "source": "path",
            "install_root": "/usr",
            "executable_path": "/usr/bin/python3",
            "real_path": "/usr/bin/python3.14",
            "project": None,
        }
        venv = {
            "kind": "python",
            "manager": "venv",
            "scope": "project",
            "source": "project-venv",
            "install_root": "/home/test/Projects/demo/.venv",
            "executable_path": "/home/test/Projects/demo/.venv/bin/python",
            "real_path": "/usr/bin/python3.14",
            "project": "demo",
        }

        self.assertNotEqual(runtime_identity_key(system), runtime_identity_key(venv))
        self.assertNotEqual(runtime_subject(system), runtime_subject(venv))

    def test_reconcile_merges_path_and_manager_evidence_for_same_nvm_node(self):
        path_state = {
            "kind": "node",
            "name": "node",
            "version": "v22.13.0",
            "manager": "nvm",
            "scope": "user",
            "source": "path",
            "install_root": "/home/test/.nvm/versions/node/v22.13.0",
            "executable_path": "/home/test/.nvm/versions/node/v22.13.0/bin/node",
            "real_path": "/home/test/.nvm/versions/node/v22.13.0/bin/node",
            "project": None,
            "provenance_hint": "nvm",
            "active_on_path": True,
        }
        managed_state = {
            **path_state,
            "source": "nvm",
            "active_on_path": False,
        }
        managed = CollectorResult(
            collector_id="nvm",
            complete=True,
            states=(managed_state,),
        )

        reconciled = reconcile_runtime_evidence([path_state], [managed])

        self.assertEqual(len(reconciled), 1)
        self.assertEqual(reconciled[0]["source"], "nvm")
        self.assertTrue(reconciled[0]["active_on_path"])

    def test_runtime_subject_is_stable_for_one_installation(self):
        first = {
            "kind": "python",
            "manager": "uv",
            "install_root": "/home/test/.local/share/uv/python/cpython-3.14",
            "real_path": "/home/test/.local/share/uv/python/cpython-3.14/bin/python3",
            "project": None,
        }
        second = {
            **first,
            "executable_path": "/home/test/.local/bin/python3",
            "active_on_path": True,
        }

        self.assertEqual(runtime_identity_key(first), runtime_identity_key(second))
        self.assertEqual(runtime_subject(first), runtime_subject(second))


if __name__ == "__main__":
    unittest.main()
