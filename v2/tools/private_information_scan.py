#!/usr/bin/env python3
"""Read-only, bounded review-artifact scanner. Findings never contain matched text.

Exact local-value checks and conservative heuristics are distinct. A PASS is not
proof that every possible secret is absent. Does not modify scanned artifacts.
"""
from __future__ import annotations
import argparse
import fnmatch
import getpass
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import sys

MAX_BYTES = 8 * 1024 * 1024
SKIP_DIRS = {'.git', 'target', '.venv', '__pycache__'}
RULES = {
    'home_path': re.compile(r'/home/(?!example(?:/|\b)|synthetic(?:[-/]|\b)|user(?:/|\b)|<)[A-Za-z0-9_.-]+(?:/[^\s"\x27<>]*)?'),
    'credential': re.compile(r'(?:\b(?:api[_-]?key|password|access[_-]?token|authorization|secret)\b["\x27]?\s*[:=]\s*["\x27]?)([A-Za-z0-9_+/.=-]{12,})', re.I),
    'token_format': re.compile(r'\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{30,}|sk-[A-Za-z0-9_-]{24,}|AKIA[A-Z0-9]{16})\b'),
    'private_key': re.compile(r'-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----'),
    'machine_identifier': re.compile(r'\b(?:machine[_-]?id|boot[_-]?id)\b["\x27]?\s*[:=]\s*["\x27]?([0-9a-f-]{32,36})', re.I),
    'host_identity': re.compile(r'\b(?:hostname|host_name|username|user_name)\b["\x27]?\s*[:=]\s*["\x27]?(?!synthetic|example|redacted|unknown|unavailable|none|null|<)([A-Za-z0-9][A-Za-z0-9_.-]{2,})', re.I),
}


def digest(value: bytes) -> str:
    return hashlib.sha256(value).hexdigest()


def local_private_values() -> list[str]:
    values = [str(Path.home()), getpass.getuser(), socket.gethostname()]
    for path in ('/etc/machine-id', '/proc/sys/kernel/random/boot_id'):
        try:
            values.append(Path(path).read_text().strip())
        except OSError:
            pass
    return sorted({v for v in values if len(v) >= 3 and v not in {'root', 'user', 'localhost'}})


def load_allowlist(path: Path | None) -> set[tuple[str, str, str]]:
    if path is None:
        return set()
    data = json.loads(path.read_text())
    if not isinstance(data, dict) or data.get('version') != 1 or not isinstance(data.get('entries'), list):
        raise ValueError('policy')
    result = set()
    for entry in data['entries']:
        if not isinstance(entry, dict) or not isinstance(entry.get('reason'), str) or not entry['reason'].strip():
            raise ValueError('policy')
        for key in ('artifact_id', 'line_sha256'):
            if not re.fullmatch('[0-9a-f]{64}', entry.get(key, '')):
                raise ValueError('policy')
        rule = entry.get('rule')
        if rule not in RULES and rule != 'exact_local_value':
            raise ValueError('policy')
        # Credentials and machine identifiers are never engineering examples.
        if rule not in {'home_path', 'exact_local_value', 'host_identity'}:
            raise ValueError('policy')
        result.add((entry['artifact_id'], entry['line_sha256'], rule))
    return result


def scan(root: Path, known: list[str], allowed: set, includes: list[str]) -> dict:
    findings = []
    unscanned = []
    scanned = allowlisted = 0
    matched_includes = set()
    def traversal_error(error):
        # Do not copy exception text (it may contain sensitive paths).
        unscanned.append({'artifact_id': digest(os.fsencode(error.filename or 'unknown')), 'reason': 'traversal_failed'})
    exact = [re.compile(r'(?<![A-Za-z0-9_])' + re.escape(v) + r'(?![A-Za-z0-9_])') for v in known if v]
    for directory, dirs, files in os.walk(root, followlinks=False, onerror=traversal_error):
        # A symlink is reported, never followed, even when it is a directory.
        links = [name for name in dirs if (Path(directory) / name).is_symlink()]
        dirs[:] = sorted(name for name in dirs if name not in SKIP_DIRS and name not in links)
        for name in sorted(files + links):
            path = Path(directory) / name
            rel = path.relative_to(root).as_posix()
            matched = {pattern for pattern in includes if rel == pattern or rel.startswith(pattern.rstrip('/') + '/') or fnmatch.fnmatchcase(rel, pattern)}
            if includes and not matched:
                continue
            matched_includes.update(matched)
            artifact_id = digest(rel.encode())
            if any(pattern.search(rel) for pattern in exact):
                findings.append({'artifact_id': artifact_id, 'line': 0, 'rule': 'exact_local_value',
                                 'check': 'exact', 'location': 'artifact_name'})
            try:
                if path.is_symlink() or not path.is_file() or path.stat().st_size > MAX_BYTES:
                    raise ValueError('unsupported')
                # Do not silently skip binary or malformed UTF-8 evidence.
                text = path.read_text(encoding='utf-8')
                if '\0' in text:
                    raise ValueError('binary')
            except (OSError, ValueError, UnicodeError):
                unscanned.append({'artifact_id': artifact_id, 'reason': 'not_safely_scannable'})
                continue
            scanned += 1
            for number, line in enumerate(text.splitlines(), 1):
                matched = [name for name, pattern in RULES.items() if pattern.search(line)]
                if any(pattern.search(line) for pattern in exact):
                    matched.append('exact_local_value')
                line_hash = digest(line.encode())
                for rule in matched:
                    key = (artifact_id, line_hash, rule)
                    if key in allowed:
                        allowlisted += 1
                        continue
                    findings.append({'artifact_id': artifact_id, 'line': number, 'rule': rule,
                                     'check': 'exact' if rule == 'exact_local_value' else 'heuristic'})
    for pattern in set(includes) - matched_includes:
        unscanned.append({'artifact_id': digest(pattern.encode()), 'reason': 'scope_unmatched'})
    if scanned == 0:
        unscanned.append({'artifact_id': digest(b'empty_scope'), 'reason': 'no_files_scanned'})
    return {'scanner_version': 1, 'status': 'FAIL' if findings or unscanned else 'PASS',
            'files_scanned': scanned, 'exact_findings': sum(f['check'] == 'exact' for f in findings),
            'heuristic_findings': sum(f['check'] == 'heuristic' for f in findings),
            'allowlisted_findings': allowlisted, 'unscanned_artifacts': len(unscanned),
            'findings': findings, 'unscanned': unscanned,
            'limitation': 'Exact known-value and heuristic checks only; does not prove absence of all secrets.'}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', required=True, type=Path)
    parser.add_argument('--include', action='append', default=[], help='Relative path or glob; repeat for each review scope')
    parser.add_argument('--known-private-values', type=Path, help='Local JSON array; never included in reports')
    parser.add_argument('--allowlist', type=Path, help='Exact artifact/line hashes, rule and documented reason')
    args = parser.parse_args()
    try:
        if args.root.is_symlink() or not args.root.is_dir():
            raise ValueError('root')
        known = local_private_values()
        if args.known_private_values:
            extra = json.loads(args.known_private_values.read_text())
            if not isinstance(extra, list) or not all(isinstance(v, str) and v for v in extra):
                raise ValueError('known values')
            known += extra
        report = scan(args.root, known, load_allowlist(args.allowlist), args.include)
        print(json.dumps(report, sort_keys=True))
        return 0 if report['status'] == 'PASS' else 1
    except (OSError, ValueError, TypeError, KeyError):
        print('{"status":"ERROR","reason":"invalid_scan_input_or_policy"}')
        return 2


if __name__ == '__main__':
    sys.exit(main())
