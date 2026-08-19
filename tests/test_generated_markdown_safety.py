import unittest

from statememory.obsidian import wikilink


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


if __name__ == "__main__":
    unittest.main()
