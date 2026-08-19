import unittest
from pathlib import Path

from statememory.systemd_install import render_user_units


class RepoManagedSystemdUnitTests(unittest.TestCase):
    def test_repo_units_match_approved_default_rendering(self):
        repo_root = Path('/home/dad/Projects/logiclab-statememory')
        expected = render_user_units(repo_root=repo_root, interval_minutes=15)
        fixture_root = Path(__file__).resolve().parents[1] / 'systemd' / 'user'
        actual_names = {path.name for path in fixture_root.iterdir() if path.is_file()}

        self.assertEqual(actual_names, set(expected))
        for name, content in expected.items():
            self.assertEqual((fixture_root / name).read_text(encoding='utf-8'), content)
            self.assertNotIn('sudo', content)
            self.assertNotIn('systemctl', content)


if __name__ == '__main__':
    unittest.main()
