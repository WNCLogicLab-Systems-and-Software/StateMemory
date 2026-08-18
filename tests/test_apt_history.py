import unittest

from statememory.apt_history import parse_apt_history


class AptHistoryParserTests(unittest.TestCase):
    def test_parse_install_transaction_returns_reconstructed_event(self):
        log_text = """\
Start-Date: 2026-08-18  18:33:00
Commandline: apt install /home/dad/Downloads/obsidian_1.13.7_amd64.deb
Requested-By: dad (1000)
Install: obsidian:amd64 (1.13.7)
End-Date: 2026-08-18  18:33:04
"""

        events = parse_apt_history(
            log_text,
            utc_offset="-04:00",
        )

        self.assertEqual(len(events), 1)

        event = events[0]

        self.assertEqual(
            event["occurred_at"],
            "2026-08-18T18:33:00-04:00",
        )
        self.assertEqual(event["event_type"], "software_installed")
        self.assertEqual(event["category"], "software")
        self.assertEqual(event["subject"], "obsidian")
        self.assertEqual(event["source"], "apt-history")
        self.assertEqual(event["observation_type"], "reconstructed")
        self.assertEqual(event["confidence"], "high")
        self.assertIsNone(event["before_state"])
        self.assertEqual(
            event["after_state"],
            {
                "architecture": "amd64",
                "version": "1.13.7",
            },
        )
        self.assertEqual(
            event["details"],
            {
                "commandline": (
                    "apt install "
                    "/home/dad/Downloads/obsidian_1.13.7_amd64.deb"
                )
            },
        )


if __name__ == "__main__":
    unittest.main()
