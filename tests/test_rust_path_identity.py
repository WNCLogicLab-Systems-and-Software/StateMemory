import tempfile
import unittest
from pathlib import Path

from statememory.runtime_identity import runtime_identity_key
from statememory.runtime_scan import RuntimeSpec, scan_runtimes


def _write_executable(path: Path, output: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        "#!/bin/sh\n"
        f"printf '%s\\n' {output!r}\n",
        encoding="utf-8",
    )
    path.chmod(0o755)


class RustPathIdentityTests(unittest.TestCase):
    def test_rustc_and_cargo_proxies_are_distinct_path_tools(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            bin_dir = Path(temporary_directory) / ".cargo" / "bin"
            _write_executable(bin_dir / "rustc", "rustc 1.90.0")
            _write_executable(bin_dir / "cargo", "cargo 1.90.0")

            states = scan_runtimes(
                specs=(
                    RuntimeSpec("rustc", ("rustc",)),
                    RuntimeSpec("cargo", ("cargo",)),
                ),
                search_path=str(bin_dir),
            )

        self.assertEqual(len(states), 2)
        self.assertEqual({state["kind"] for state in states}, {"rustc", "cargo"})
        self.assertEqual(len({runtime_identity_key(state) for state in states}), 2)


if __name__ == "__main__":
    unittest.main()
