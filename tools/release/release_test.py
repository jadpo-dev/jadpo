#!/usr/bin/env python3
"""Tests for tools/release/: what may change in a lock file when the
version moves on, the version the rehearsal moves to, when the Matter
trust store is too old to release, what the published packages' checks
add up to, which run of the registry's workflow is the one started, which
pull request the merge queue is testing, and which release is the newest.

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
import newest
import packages
import registry
import rehearsal
import site_rehearsal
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



class PublishedPackages(unittest.TestCase):
    REGISTRY = 'error: The registry couldn\'t be read\n  reason: x\n  rule: registry.unreachable\n\nmore\n'
    CODE = 'Wrote x\nerror: `a` has no label\n  rule: package.personal_unlabelled\n\nerror: b\n  rule: semantic.unknown\n'

    def outcome(self, check=None, install=None, own_code=False):
        return packages.Outcome('package-x', 'its default branch', check, install, own_code)

    def test_a_refusal_is_the_packages_own_only_without_a_registry_rule(self):
        self.assertTrue(packages.refused_for_its_code(self.CODE))
        self.assertFalse(packages.refused_for_its_code(self.REGISTRY))
        self.assertFalse(packages.refused_for_its_code(self.CODE + self.REGISTRY))
        self.assertFalse(packages.refused_for_its_code('it stopped without a rule'))

    def test_the_first_problem_is_shown(self):
        self.assertEqual(packages.first_error(self.CODE).splitlines()[0], 'error: `a` has no label')
        self.assertNotIn('error: b', packages.first_error(self.CODE))

    def test_the_registry_spells_a_name_in_kebab_case(self):
        index = 'package OpenAi.v2 {\n    publisher: "@jadpo"\n}\n'
        self.assertEqual(packages.registry_name(index), '@jadpo/open-ai')
        self.assertIsNone(packages.registry_name('package OpenAi.v2 {\n}\n'))

    def test_a_fix_waiting_for_the_release_is_to_publish_not_a_problem(self):
        self.assertEqual(packages.judge([self.outcome(install='x', own_code=True)]), ([], ['package-x']))
        self.assertEqual(packages.judge([self.outcome()]), ([], []))

    def test_a_failed_check_and_a_registry_refusal_are_problems(self):
        self.assertEqual(len(packages.judge([self.outcome(check='x', install='x', own_code=True)])[0]), 1)
        self.assertEqual(len(packages.judge([self.outcome(install='x')])[0]), 1)


class RegistryRun(unittest.TestCase):
    def test_only_a_run_started_since_with_the_title_is_it(self):
        runs = [{'databaseId': 3, 'displayTitle': 'other'}, {'databaseId': 2, 'displayTitle': 'mine'},
                {'databaseId': 1, 'displayTitle': 'mine'}]
        self.assertEqual(registry.named(runs, 'mine', {1}), 2)
        self.assertIsNone(registry.named(runs, 'mine', {1, 2}))


class SiteRehearsal(unittest.TestCase):
    def test_the_queue_s_branch_names_the_pull_request(self):
        ref = 'refs/heads/gh-readonly-queue/main/pr-932-56ce8927a1b2c3d4e5f60718293a4b5c6d7e8f90'
        self.assertEqual(site_rehearsal.queued_pull_request(ref), '932')
        self.assertIsNone(site_rehearsal.queued_pull_request('refs/heads/main'))
        self.assertIsNone(site_rehearsal.queued_pull_request(''))

    def test_a_ref_that_names_no_pull_request_can_t_wait(self):
        self.assertFalse(site_rehearsal.can_wait('refs/heads/main'))


class Newest(unittest.TestCase):
    PUBLISHED = ['v0.10.0', 'v0.9.0', 'v0.4.1']

    def test_a_fix_for_an_earlier_line_is_not_the_newest(self):
        self.assertFalse(newest.newest('v0.9.1', self.PUBLISHED))

    def test_a_later_release_is_whatever_its_digits_sort_as(self):
        self.assertTrue(newest.newest('v0.10.1', self.PUBLISHED))
        self.assertTrue(newest.newest('v0.11.0', self.PUBLISHED))
        self.assertTrue(newest.newest('v1.0.0', self.PUBLISHED))

    def test_a_release_run_again_once_published_is_still_the_newest(self):
        self.assertTrue(newest.newest('v0.10.0', self.PUBLISHED))

    def test_a_pre_release_is_never_the_newest_and_hides_none(self):
        self.assertFalse(newest.newest('v0.11.0-rc.1', self.PUBLISHED))
        self.assertTrue(newest.newest('v0.10.1', [*self.PUBLISHED, 'v0.11.0-rc.1']))


if __name__ == '__main__':
    unittest.main()
