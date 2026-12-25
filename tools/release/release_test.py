#!/usr/bin/env python3
"""Tests for tools/release/: what may change in a lock file when the
version moves on, the version the rehearsal moves to, and when the Matter
trust store is too old to release.

  python3 tools/release/release_test.py
"""
import base64
import datetime
import json
import re
import tempfile
import unittest
from pathlib import Path

import matter_trust_store
import rehearsal
import versions

CRATES = {'jadpo-cli': '0.3.0', 'jadpo-check': '0.3.0'}
BEFORE = {('jadpo-cli', None): ['0.2.0'], ('jadpo-check', None): ['0.2.0'],
          ('serde', 'registry+https://github.com/rust-lang/crates.io-index'): ['1.0.200']}


class LockProblems(unittest.TestCase):
    def test_the_workspace_crates_moving_on_is_all_that_may_change(self):
        after = {**BEFORE, ('jadpo-cli', None): ['0.3.0'], ('jadpo-check', None): ['0.3.0']}
        self.assertEqual(versions.lock_problems(BEFORE, after, CRATES), [])

    def test_a_dependency_that_moves_fails(self):
        after = {**BEFORE, ('jadpo-cli', None): ['0.3.0'], ('jadpo-check', None): ['0.3.0'],
                 ('serde', 'registry+https://github.com/rust-lang/crates.io-index'): ['1.0.201']}
        problems = versions.lock_problems(BEFORE, after, CRATES)
        self.assertEqual(len(problems), 1, problems)
        self.assertIn('serde', problems[0])

    def test_a_workspace_crate_left_behind_fails(self):
        # What release-please's own Cargo.lock entries did for 0.2.0.
        after = {**BEFORE, ('jadpo-cli', None): ['0.3.0']}
        problems = versions.lock_problems(BEFORE, after, CRATES)
        self.assertEqual(problems, ["Cargo.lock: jadpo-check is ['0.2.0'], not 0.3.0"])


class Extension(unittest.TestCase):
    def test_package_lock_takes_package_json_s_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / versions.EXTENSION
            folder.mkdir(parents=True)
            (folder / 'package.json').write_text('{\n  "name": "jadpo",\n  "version": "0.3.0"\n}\n')
            lock = {'name': 'jadpo', 'version': '0.2.0', 'lockfileVersion': 3,
                    'packages': {'': {'name': 'jadpo', 'version': '0.2.0'}}}
            (folder / 'package-lock.json').write_text(json.dumps(lock, indent=2) + '\n')
            self.assertEqual(len(versions.sync_extension(Path(tmp), write=False)), 1)
            self.assertEqual(versions.sync_extension(Path(tmp), write=True), [])
            written = json.loads((folder / 'package-lock.json').read_text())
            self.assertEqual((written['version'], written['packages']['']['version']), ('0.3.0', '0.3.0'))
            self.assertEqual(versions.sync_extension(Path(tmp), write=False), [])


class Plugin(unittest.TestCase):
    def test_the_plugins_manifests_are_at_the_workspace_s_version(self):
        self.assertEqual(versions.PLUGINS, (Path('docs/agent-skill/.claude-plugin/plugin.json'),
                                            Path('docs/agent-skill/plugin.json')))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.3.0"\n')
            for manifest in versions.PLUGINS:
                (root / manifest).parent.mkdir(parents=True, exist_ok=True)
                (root / manifest).write_text('{\n  "name": "jadpo",\n  "version": "0.2.0"\n}\n')
            problems = versions.plugin_problems(root)
            self.assertEqual(len(problems), 2, problems)
            self.assertIn('0.2.0', problems[0])
            for manifest in versions.PLUGINS:
                (root / manifest).write_text('{\n  "name": "jadpo",\n  "version": "0.3.0"\n}\n')
            self.assertEqual(versions.plugin_problems(root), [])


class NextMinor(unittest.TestCase):
    def test_a_feat_moves_the_minor_number_on_before_and_after_1_0(self):
        config = {'bump-minor-pre-major': True}
        self.assertEqual(rehearsal.next_minor('0.2.0', config), '0.3.0')
        self.assertEqual(rehearsal.next_minor('0.2.5', config), '0.3.0')
        self.assertEqual(rehearsal.next_minor('1.4.2', config), '1.5.0')

    def test_the_rehearsal_writes_every_file_release_please_does(self):
        config = json.loads((rehearsal.ROOT / 'release-please-config.json').read_text())
        self.assertEqual(config['packages']['.']['extra-files'], rehearsal.EXTRA_FILES)


class MatterTrustStore(unittest.TestCase):
    NOW = datetime.datetime(2026, 12, 25, tzinfo=datetime.timezone.utc)

    def test_a_store_at_most_thirty_days_old_can_be_released(self):
        self.assertIsNone(matter_trust_store.age_problem('2026-12-25T00:00:00Z', self.NOW))
        self.assertIsNone(matter_trust_store.age_problem('2026-11-25T00:00:00Z', self.NOW))

    def test_an_older_store_or_one_read_later_cant(self):
        problem = matter_trust_store.age_problem('2026-11-24T23:59:59Z', self.NOW)
        self.assertIn('30 days ago', problem)
        self.assertIn('after now', matter_trust_store.age_problem('2026-12-26T00:00:00Z', self.NOW))
        self.assertIn("isn't a time", matter_trust_store.age_problem('last week', self.NOW))

    def test_a_stale_store_fails_only_a_release(self):
        later = self.NOW + datetime.timedelta(days=400)
        self.assertEqual(matter_trust_store.check(False, later), 0)
        self.assertEqual(matter_trust_store.check(True, later), 1)

    def test_a_pem_revocation_list_is_read_as_its_der(self):
        der = bytes(range(40))
        pem = (b'-----BEGIN X509 CRL-----\n' + base64.encodebytes(der) + b'-----END X509 CRL-----\n')
        self.assertEqual(matter_trust_store.crl_der(pem), der)
        self.assertEqual(matter_trust_store.crl_der(der), der)
        with self.assertRaises(ValueError):
            matter_trust_store.crl_der(pem + pem)

    def test_the_age_limit_is_the_controllers(self):
        source = (rehearsal.ROOT / 'crates/jadpo-matter/src/trust_store.rs').read_text()
        limit = re.search(r'pub const MAX_AGE_DAYS: u64 = (\d+);', source)
        self.assertEqual(int(limit.group(1)), matter_trust_store.MAX_AGE_DAYS)


if __name__ == '__main__':
    unittest.main()
