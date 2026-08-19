import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from statememory.nvm_scan import collect_nvm
from statememory.provenance import ProvenanceConfig
from statememory.rustup_scan import collect_rustup_toolchains
from statememory.uv_scan import collect_uv_pythons
from statememory.version_probe import probe_version


def _write_executable(path: Path, output: str, *, exit_code: int = 0) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        "#!/bin/sh\n"
        f"printf '%s\\n' {output!r}\n"
        f"exit {exit_code}\n",
        encoding="utf-8",
    )
    path.chmod(0o755)


class ManagedRuntimeCollectorTests(unittest.TestCase):
    def test_nvm_discovers_multiple_node_versions_without_path_activation(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / ".nvm"
            _write_executable(
                root / "versions/node/v22.13.0/bin/node",
                "v22.13.0",
            )
            _write_executable(
                root / "versions/node/v24.1.0/bin/node",
                "v24.1.0",
            )

            result = collect_nvm(ProvenanceConfig(nvm_root=root))

        self.assertTrue(result.complete)
        self.assertEqual(len(result.states), 2)
        self.assertEqual(
            {state["version"] for state in result.states},
            {"v22.13.0", "v24.1.0"},
        )
        self.assertTrue(all(state["manager"] == "nvm" for state in result.states))
        self.assertTrue(all(not state["active_on_path"] for state in result.states))

    def test_nvm_uses_nvm_dir_without_sourcing_shell_files(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / "configured-nvm"
            _write_executable(root / "versions/node/v20.20.1/bin/node", "v20.20.1")
            with patch.dict(os.environ, {"NVM_DIR": str(root)}, clear=False):
                result = collect_nvm(ProvenanceConfig())

        self.assertEqual(len(result.states), 1)
        self.assertEqual(result.states[0]["install_root"], str(root / "versions/node/v20.20.1"))

    def test_uv_discovers_multiple_managed_pythons_without_uv_on_path(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / "uv-python"
            _write_executable(
                root / "cpython-3.13.7-linux-x86_64-gnu/bin/python3",
                "Python 3.13.7",
            )
            _write_executable(
                root / "cpython-3.14.4-linux-x86_64-gnu/bin/python3",
                "Python 3.14.4",
            )

            result = collect_uv_pythons(ProvenanceConfig(uv_root=root))

        self.assertTrue(result.complete)
        self.assertEqual(len(result.states), 2)
        self.assertEqual(
            {state["version"] for state in result.states},
            {"Python 3.13.7", "Python 3.14.4"},
        )
        self.assertTrue(all(state["manager"] == "uv" for state in result.states))

    def test_rustup_discovers_toolchains_not_cargo_bin_proxy(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            base = Path(temporary_directory)
            root = base / ".rustup"
            proxy = base / ".cargo/bin/rustc"
            _write_executable(proxy, "rustc proxy")
            for toolchain, rustc_version, cargo_version in (
                ("stable-x86_64-unknown-linux-gnu", "rustc 1.90.0", "cargo 1.90.0"),
                ("nightly-x86_64-unknown-linux-gnu", "rustc 1.92.0-nightly", "cargo 1.92.0-nightly"),
            ):
                toolchain_root = root / "toolchains" / toolchain
                _write_executable(toolchain_root / "bin/rustc", rustc_version)
                _write_executable(toolchain_root / "bin/cargo", cargo_version)

            result = collect_rustup_toolchains(ProvenanceConfig(rustup_root=root))

        self.assertTrue(result.complete)
        self.assertEqual(len(result.states), 2)
        self.assertTrue(all(state["manager"] == "rustup" for state in result.states))
        self.assertTrue(all("/.rustup/toolchains/" in state["install_root"] for state in result.states))
        self.assertTrue(all(state["real_path"] != str(proxy) for state in result.states))
        self.assertEqual(
            {state["cargo_version"] for state in result.states},
            {"cargo 1.90.0", "cargo 1.92.0-nightly"},
        )

    def test_missing_manager_root_is_complete_with_zero_states(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            missing = Path(temporary_directory) / "not-installed"
            result = collect_uv_pythons(ProvenanceConfig(uv_root=missing))

        self.assertTrue(result.complete)
        self.assertEqual(result.states, ())
        self.assertEqual(result.status, "not-installed")

    def test_failed_version_probe_keeps_installation_with_bounded_status(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / "uv-python"
            executable = root / "cpython-broken/bin/python3"
            _write_executable(executable, "secret diagnostic output", exit_code=1)

            result = collect_uv_pythons(ProvenanceConfig(uv_root=root))

        self.assertEqual(len(result.states), 1)
        self.assertIsNone(result.states[0]["version"])
        self.assertEqual(result.states[0]["probe_status"], "probe-failed")
        self.assertNotIn("secret diagnostic output", repr(result.states[0]))

    def test_probe_version_returns_only_first_bounded_line(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            executable = Path(temporary_directory) / "tool"
            executable.write_text(
                "#!/bin/sh\nprintf 'Tool 1.2.3\\nsecond line that must not persist\\n'\n",
                encoding="utf-8",
            )
            executable.chmod(0o755)

            version, status = probe_version(executable)

        self.assertEqual(version, "Tool 1.2.3")
        self.assertIsNone(status)


if __name__ == "__main__":
    unittest.main()
