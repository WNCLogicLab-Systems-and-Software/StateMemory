import tempfile
import unittest
from pathlib import Path

from statememory.obsidian import wikilink
from statememory.provenance_views import render_system_provenance
from statememory.renderers import render_generated_views


def _assert_table_aliases_are_escaped(testcase: unittest.TestCase, text: str) -> None:
    for line in text.splitlines():
        if not line.startswith("|"):
            continue
        start = 0
        while True:
            open_index = line.find("[[", start)
            if open_index < 0:
                break
            close_index = line.find("]]", open_index + 2)
            if close_index < 0:
                break
            inner = line[open_index + 2 : close_index]
            for index, character in enumerate(inner):
                if character == "|" and (index == 0 or inner[index - 1] != "\\"):
                    testcase.fail(f"unescaped Obsidian alias in table row: {line}")
            start = close_index + 2


class GeneratedMarkdownSafetyTests(unittest.TestCase):
    def test_wikilink_escapes_alias_separator_only_in_tables(self):
        self.assertEqual(
            wikilink("Generated/Daily/Today", "Today"),
            "[[Generated/Daily/Today|Today]]",
        )
        self.assertEqual(
            wikilink("Generated/Daily/Today", "Today", table=True),
            "[[Generated/Daily/Today\\|Today]]",
        )

    def test_generated_runtime_and_provenance_tables_have_safe_aliases(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory) / "Generated"
            runtime = {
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
            project = {
                "name": "demo",
                "path": "/home/test/Projects/demo",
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
            render_generated_views(
                root,
                observed_at="2026-08-18T23:30:00-04:00",
                projects=[project],
                runtimes=[runtime],
                daily_events=[],
            )
            render_system_provenance(
                root,
                observed_at="2026-08-18T23:30:00-04:00",
                runtimes=[runtime],
                projects=[project],
                project_environment_states=[],
                coverage={"path": {"complete": True, "status": None}},
                recent_events=[],
            )

            for path in root.rglob("*.md"):
                _assert_table_aliases_are_escaped(
                    self,
                    path.read_text(encoding="utf-8"),
                )


if __name__ == "__main__":
    unittest.main()
