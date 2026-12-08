import unittest

from statememory.apt_history import parse_apt_history


class AptHistoryParserTests(unittest.TestCase):
    def test_parse_install_transaction_returns_reconstructed_event(self):
        log_text = """\
Start-Date: 2026-08-18  18:33:00
Commandline: apt install /home/tester/Downloads/obsidian_1.13.7_amd64.deb
Requested-By: tester (1000)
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
                    "/home/tester/Downloads/obsidian_1.13.7_amd64.deb"
                )
            },
        )


class AptHistoryAdditionalParserTests(unittest.TestCase):
    def test_parse_upgrade_transaction_returns_one_event_per_package(self):
        log_text = """\
Start-Date: 2026-08-18  12:00:00
Commandline: apt upgrade
Upgrade: alpha:amd64 (1.0, 1.1), beta:all (2.0, 2.1)
End-Date: 2026-08-18  12:00:05
"""

        events = parse_apt_history(log_text, utc_offset="-04:00")

        self.assertEqual([event["subject"] for event in events], ["alpha", "beta"])
        self.assertEqual(events[0]["event_type"], "software_upgraded")
        self.assertEqual(
            events[0]["before_state"],
            {"architecture": "amd64", "version": "1.0"},
        )
        self.assertEqual(
            events[0]["after_state"],
            {"architecture": "amd64", "version": "1.1"},
        )
        self.assertEqual(
            events[1]["before_state"],
            {"architecture": "all", "version": "2.0"},
        )
        self.assertEqual(
            events[1]["after_state"],
            {"architecture": "all", "version": "2.1"},
        )

    def test_parse_remove_and_purge_actions(self):
        log_text = """\
Start-Date: 2026-08-18  13:00:00
Commandline: apt remove alpha
Remove: alpha:amd64 (1.1)
End-Date: 2026-08-18  13:00:02

Start-Date: 2026-08-18  14:00:00
Commandline: apt purge beta
Purge: beta:all (2.1)
End-Date: 2026-08-18  14:00:02
"""

        events = parse_apt_history(log_text, utc_offset="-04:00")

        self.assertEqual(len(events), 2)
        self.assertEqual(events[0]["event_type"], "software_removed")
        self.assertEqual(
            events[0]["before_state"],
            {"architecture": "amd64", "version": "1.1"},
        )
        self.assertIsNone(events[0]["after_state"])
        self.assertEqual(events[1]["event_type"], "software_purged")
        self.assertEqual(
            events[1]["before_state"],
            {"architecture": "all", "version": "2.1"},
        )
        self.assertIsNone(events[1]["after_state"])

    def test_install_ignores_automatic_marker_when_reading_version(self):
        log_text = """\
Start-Date: 2026-08-18  15:00:00
Commandline: apt install alpha
Install: alpha:amd64 (1.2.3, automatic)
End-Date: 2026-08-18  15:00:01
"""

        events = parse_apt_history(log_text, utc_offset="-04:00")

        self.assertEqual(events[0]["after_state"]["version"], "1.2.3")


if __name__ == "__main__":
    unittest.main()
