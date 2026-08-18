import tempfile
import unittest
from pathlib import Path

from statememory.apt_logs import discover_apt_history_logs


class AptLogDiscoveryTests(unittest.TestCase):
    def test_discovers_rotated_logs_oldest_to_newest(self):
        with tempfile.TemporaryDirectory() as temporary_directory:
            root = Path(temporary_directory)
            for name in [
                "history.log",
                "history.log.1.gz",
                "history.log.3.gz",
                "history.log.2.gz",
                "eipp.log.xz",
            ]:
                (root / name).write_text("x", encoding="utf-8")

            paths = discover_apt_history_logs(root)

            self.assertEqual(
                [path.name for path in paths],
                [
                    "history.log.3.gz",
                    "history.log.2.gz",
                    "history.log.1.gz",
                    "history.log",
                ],
            )


if __name__ == "__main__":
    unittest.main()
