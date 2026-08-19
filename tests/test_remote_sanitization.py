import unittest

from statememory.project_scan import _sanitize_remote


class RemoteSanitizationTests(unittest.TestCase):
    def test_https_remote_drops_userinfo_query_and_fragment(self):
        remote = _sanitize_remote(
            "https://secret@example.com/acme/demo.git?token=do-not-store#credential-fragment"
        )

        self.assertEqual(remote, "https://example.com/acme/demo.git")
        self.assertNotIn("secret", remote)
        self.assertNotIn("token", remote)
        self.assertNotIn("credential-fragment", remote)


if __name__ == "__main__":
    unittest.main()
