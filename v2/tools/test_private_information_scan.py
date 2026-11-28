"""Scanner contract tests use synthetic private values, never workstation identifiers."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name('private_information_scan.py')


class ScannerContract(unittest.TestCase):
    def run_scan(self, root, *args):
        return subprocess.run([sys.executable, str(SCRIPT), '--root', str(root), *args],
                              capture_output=True, text=True, check=False)

    def test_exact_and_heuristic_findings_never_echo_sensitive_text_or_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            secret = 'private-' + 'specimen-user'
            (root / secret).mkdir()
            (root / secret / 'evidence.txt').write_text(
                secret + '\n/home/private-specimen/projects\n' +
                'api_' + 'key="' + 'sk-' + 'q' * 40 + '"\n' +
                'machine_' + 'id=0123456789abcdef0123456789abcdef\n')
            values = root.parent / (root.name + '-values.json')
            try:
                values.write_text(json.dumps([secret]))
                result = self.run_scan(root, '--known-private-values', str(values))
            finally:
                values.unlink()
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertNotIn(secret, result.stdout + result.stderr)
            self.assertNotIn('/home/private-specimen', result.stdout + result.stderr)
            self.assertNotIn('q' * 40, result.stdout + result.stderr)
            report = json.loads(result.stdout)
            self.assertGreater(report['exact_findings'], 0)
            self.assertGreater(report['heuristic_findings'], 0)
            self.assertTrue(all('artifact_id' in f and 'rule' in f for f in report['findings']))

    def test_synthetic_examples_are_clean_and_no_collection_is_performed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'fixture.json').write_text(json.dumps({'hostname': 'synthetic-host',
                'username': 'example-user', 'path': '/home/example/Projects/demo',
                'token': '<redacted>', 'boot_id': 'synthetic-boot'}))
            result = self.run_scan(root)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout)['status'], 'PASS')

    def test_allowlist_is_bound_to_exact_line_rule_and_reason(self):
        import hashlib
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            line = 'Engineering destination: /home/private-specimen/Projects/dev'
            (root / 'instructions.md').write_text(line + '\n')
            first = self.run_scan(root)
            report = json.loads(first.stdout)
            finding = report['findings'][0]
            allow = root.parent / (root.name + '-allow.json')
            try:
                allow.write_text(json.dumps({'version': 1, 'entries': [{
                    'artifact_id': finding['artifact_id'], 'line_sha256': hashlib.sha256(line.encode()).hexdigest(),
                    'rule': finding['rule'], 'reason': 'Explicit engineering destination, not observed evidence'}]}))
                clean = self.run_scan(root, '--allowlist', str(allow))
                self.assertEqual(clean.returncode, 0, clean.stdout)
                self.assertEqual(json.loads(clean.stdout)['allowlisted_findings'], 1)
                (root / 'instructions.md').write_text(line + ' changed\n')
                self.assertEqual(self.run_scan(root, '--allowlist', str(allow)).returncode, 1)
            finally:
                allow.unlink()

    def test_symlinks_and_unreadable_or_oversized_artifacts_fail_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'link').symlink_to('/etc/passwd')
            result = self.run_scan(root)
            self.assertEqual(result.returncode, 1)
            self.assertNotIn('/etc/passwd', result.stdout + result.stderr)
            self.assertGreater(json.loads(result.stdout)['unscanned_artifacts'], 0)

    def test_empty_unmatched_and_private_filenames_fail_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.assertEqual(self.run_scan(root).returncode, 1)
            (root / 'clean.txt').write_text('synthetic example')
            self.assertEqual(self.run_scan(root, '--include', 'does-not-exist').returncode, 1)
            private = 'private-' + 'specimen-user'
            (root / private).write_text('synthetic example')
            values = root.parent / (root.name + '-values.json')
            try:
                values.write_text(json.dumps([private]))
                result = self.run_scan(root, '--known-private-values', str(values))
                self.assertEqual(result.returncode, 1)
                self.assertNotIn(private, result.stdout + result.stderr)
                self.assertTrue(any(f.get('location') == 'artifact_name' for f in json.loads(result.stdout)['findings']))
            finally:
                values.unlink()

    def test_oversize_and_traversal_failure_are_not_a_clean_scan(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            large = root / 'oversize.txt'
            with large.open('wb') as handle:
                handle.truncate(8 * 1024 * 1024 + 1)
            self.assertEqual(self.run_scan(root).returncode, 1)
            large.unlink()
            (root / 'clean.txt').write_text('synthetic example')
            private = root / 'blocked'
            private.mkdir()
            (private / 'evidence.txt').write_text('synthetic example')
            private.chmod(0)
            try:
                result = self.run_scan(root)
                self.assertEqual(result.returncode, 1)
                self.assertGreater(json.loads(result.stdout)['unscanned_artifacts'], 0)
            finally:
                private.chmod(0o700)

    def test_malformed_policy_reports_no_raw_error_content(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            policy = root / 'bad.json'
            policy.write_text('{ "private-value-' + 'not-to-echo": broken')
            result = self.run_scan(root, '--allowlist', str(policy))
            self.assertEqual(result.returncode, 2)
            self.assertNotIn('not-to-echo', result.stdout + result.stderr)


if __name__ == '__main__':
    unittest.main()
