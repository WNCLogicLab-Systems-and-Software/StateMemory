import json
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path

from statememory.systemd_install import install_user_units, main, render_user_units


class SystemdInstallTests(unittest.TestCase):
    def test_render_user_units_matches_approved_schedule(self):
        repo = Path('/home/tester/Projects/logiclab-statememory')
        units = render_user_units(repo_root=repo, interval_minutes=15)

        observer = units['logiclab-statememory-observer.service']
        service = units['logiclab-statememory-scan.service']
        timer = units['logiclab-statememory-scan.timer']

        self.assertIn('WorkingDirectory=/home/tester/Projects/logiclab-statememory', observer)
        self.assertIn('Environment=PYTHONPATH=/home/tester/Projects/logiclab-statememory/src', observer)
        self.assertIn('ExecStart=/usr/bin/python3 -m statememory.cli observe', observer)
        self.assertIn('Type=simple', observer)
        self.assertIn('Restart=on-failure', observer)
        self.assertIn('RestartSec=5', observer)
        self.assertIn('UMask=0077', observer)
        self.assertIn('StartLimitIntervalSec=60', observer)
        self.assertIn('StartLimitBurst=5', observer)
        self.assertIn('WantedBy=default.target', observer)

        self.assertIn('WorkingDirectory=/home/tester/Projects/logiclab-statememory', service)
        self.assertIn('Environment=PYTHONPATH=/home/tester/Projects/logiclab-statememory/src', service)
        self.assertIn('ExecStart=/usr/bin/python3 -m statememory.cli scan', service)
        self.assertIn('UMask=0077', service)
        self.assertIn('WantedBy=default.target', service)
        self.assertIn('OnActiveSec=1min', timer)
        self.assertIn('OnUnitInactiveSec=15min', timer)
        self.assertIn('WantedBy=timers.target', timer)
        self.assertNotIn('sudo', observer + service + timer)
        self.assertNotIn('systemctl', observer + service + timer)

    def test_dry_run_does_not_write_user_units(self):
        with tempfile.TemporaryDirectory() as td:
            unit_dir = Path(td) / 'systemd' / 'user'
            written = install_user_units(
                repo_root=Path('/home/tester/Projects/logiclab-statememory'),
                unit_dir=unit_dir,
                interval_minutes=15,
                dry_run=True,
            )
            self.assertEqual(len(written), 3)
            self.assertFalse(unit_dir.exists())

    def test_install_writes_only_three_user_units(self):
        with tempfile.TemporaryDirectory() as td:
            unit_dir = Path(td) / 'systemd' / 'user'
            written = install_user_units(
                repo_root=Path('/home/tester/Projects/logiclab-statememory'),
                unit_dir=unit_dir,
                interval_minutes=15,
                dry_run=False,
            )
            self.assertEqual({p.name for p in written}, {
                'logiclab-statememory-observer.service',
                'logiclab-statememory-scan.service',
                'logiclab-statememory-scan.timer',
            })
            self.assertEqual({p.name for p in unit_dir.iterdir()}, {p.name for p in written})

    def test_main_dry_run_reports_without_writing(self):
        with tempfile.TemporaryDirectory() as td:
            unit_dir = Path(td) / 'systemd' / 'user'
            output = StringIO()
            with redirect_stdout(output):
                code = main([
                    '--repo-root', '/home/tester/Projects/logiclab-statememory',
                    '--unit-dir', str(unit_dir),
                    '--interval-minutes', '15',
                    '--dry-run',
                ])
            self.assertEqual(code, 0)
            payload = json.loads(output.getvalue())
            self.assertTrue(payload['dry_run'])
            self.assertEqual(payload['interval_minutes'], 15)
            self.assertEqual(len(payload['files']), 3)
            self.assertFalse(unit_dir.exists())


if __name__ == '__main__':
    unittest.main()
