#!/usr/bin/env python3
"""Tests for tools/checks/roadmap_coverage.py.

  python3 tools/checks/roadmap_coverage_test.py
"""

import tempfile
import unittest
from pathlib import Path

import roadmap_coverage as coverage

IDENTITY = """# Identity
<!-- topic: identity -->

## What is built
<!-- topic: identity-built -->

| Feature | Status |
|---|---|
| Sessions | Built. |
| `Driver.apple` and `oauth_provider:` | Not built yet. |
| Scopes on `oauth_token` ([Policy](09-policy.md)) | Partly built: on `external_token`. Not built yet: on `oauth_token`, which comes with `oauth_provider:`. |
| Scopes on `external_token` | Built. |

| Mistake | Reported by |
|---|---|
| A grant without a scope | Not built yet, and a second table, which is no row |

## Errors
"""

POLICY = """# Policy

## What is built

| Feature | Status |
|---|---|
| Grants | Built. |
| Row-level security | Not built yet. |
"""

ROADMAP = """# Jadpo roadmap

## How a session works

An open chunk names each row it builds: Rows: area 8, "Driver.apple".

## Phase 12

- [x] **N2 Scopes**: area 9, "Scopes". Rows: area 9, "Row-level security".
- [ ] **N1c Sign in with Apple** **needs a maintainer**: area 8,
  "Providers". Rows: area 8, "`Driver.apple`".
- [ ] **N3 Acting as an OAuth provider** `opus · high`: area 8. Rows:
  area 8, "Scopes on
  oauth_token"; area 9, "Row-level security".
"""


def project(identity=IDENTITY, policy=POLICY, roadmap=ROADMAP):
    root = Path(tempfile.mkdtemp())
    (root / 'docs/language').mkdir(parents=True)
    (root / 'docs/language/08-identity.md').write_text(identity)
    (root / 'docs/language/09-policy.md').write_text(policy)
    (root / 'docs/roadmap.md').write_text(roadmap)
    return root


class Covered(unittest.TestCase):
    def test_every_row_named_by_an_open_chunk_passes(self):
        self.assertEqual(coverage.problems(project()), [])

    def test_a_row_no_open_chunk_names_is_a_problem(self):
        roadmap = ROADMAP.replace(' Rows: area 8, "`Driver.apple`".', '')
        found = coverage.problems(project(roadmap=roadmap))
        self.assertEqual(len(found), 1, found)
        self.assertIn('docs/language/08-identity.md, "What is built"', found[0])
        self.assertIn('"Driver.apple and oauth_provider:" is not built', found[0])
        # It says what to add, and where.
        self.assertIn('area 8, "Driver.apple and oauth_provider:"', found[0])
        self.assertIn('Rows:', found[0])
        self.assertIn('docs/roadmap.md', found[0])

    def test_a_partly_built_row_says_what_it_lacks(self):
        roadmap = ROADMAP.replace('area 8, "Scopes on\n  oauth_token"; ', '')
        found = coverage.problems(project(roadmap=roadmap))
        self.assertEqual(len(found), 1, found)
        self.assertIn('"Scopes on oauth_token" is partly built', found[0])
        self.assertIn("on oauth_token, which comes with oauth_provider:", found[0])

    def test_a_ticked_chunk_covers_nothing(self):
        roadmap = ROADMAP.replace('; area 9, "Row-level security"', '')
        found = coverage.problems(project(roadmap=roadmap))
        self.assertEqual(len(found), 1, found)
        self.assertIn('docs/language/09-policy.md', found[0])
        self.assertIn('"Row-level security"', found[0])

    def test_prose_outside_a_chunk_covers_nothing(self):
        roadmap = ROADMAP.replace('"Providers". Rows: area 8, "`Driver.apple`".', '"Providers".')
        found = coverage.problems(project(roadmap=roadmap))
        self.assertEqual(len(found), 1, found)
        self.assertIn('Driver.apple', found[0])

    def test_a_numbered_chunk_counts(self):
        roadmap = ROADMAP.replace('- [ ] **N1c', '9. [ ] **N1c')
        self.assertEqual(coverage.problems(project(roadmap=roadmap)), [])

    def test_a_chunk_ends_at_the_next_item(self):
        roadmap = ROADMAP.replace(' Rows: area 8, "`Driver.apple`".', '') + (
            '\nNot a chunk. Rows: area 8, "Driver.apple".\n')
        found = coverage.problems(project(roadmap=roadmap))
        self.assertEqual(len(found), 1, found)
        self.assertIn('Driver.apple', found[0])

    def test_the_start_of_a_row_is_enough_and_backticks_are_optional(self):
        for named in ('"Driver.apple"', '"`Driver.apple` and"', '"Driver.apple and oauth_provider:"'):
            roadmap = ROADMAP.replace('"`Driver.apple`"', named)
            self.assertEqual(coverage.problems(project(roadmap=roadmap)), [], named)

    def test_several_rows_of_one_area(self):
        roadmap = ROADMAP.replace(' Rows: area 8, "`Driver.apple`".', '').replace(
            'area 8, "Scopes on\n  oauth_token"', 'area 8, "Driver.apple", "Scopes on oauth_token"')
        self.assertEqual(coverage.problems(project(roadmap=roadmap)), [])


class NamedWrong(unittest.TestCase):
    def found(self, rows):
        roadmap = ROADMAP + f'- [ ] **N4 More** `opus · high`: area 8. Rows: {rows}.\n'
        return coverage.problems(project(roadmap=roadmap))

    def test_a_built_row_named_is_a_problem(self):
        found = self.found('area 8, "Sessions"')
        self.assertEqual(len(found), 1, found)
        self.assertIn('docs/roadmap.md:15', found[0])
        self.assertIn('N4', found[0])
        self.assertIn('"Sessions"', found[0])
        self.assertIn('says Built', found[0])

    def test_a_row_the_table_lacks_is_a_problem(self):
        found = self.found('area 8, "Passkeys"')
        self.assertEqual(len(found), 1, found)
        self.assertIn('no row starting "Passkeys"', found[0])
        self.assertIn('docs/language/08-identity.md', found[0])

    def test_a_start_two_rows_share_is_a_problem(self):
        found = self.found('area 8, "Scopes on"')
        self.assertEqual(len(found), 1, found)
        self.assertIn('2 rows', found[0])
        self.assertIn('Scopes on external_token', found[0])

    def test_an_area_with_no_table_is_a_problem(self):
        found = self.found('area 23, "Maps"')
        self.assertEqual(len(found), 1, found)
        self.assertIn('area 23', found[0])

    def test_rows_it_cannot_read_are_a_problem(self):
        for rows in ('the scopes row', 'area 8, Driver.apple', '"Driver.apple"'):
            found = self.found(rows)
            self.assertEqual(len(found), 1, (rows, found))
            self.assertIn('area <n>, "<the start of the row>"', found[0])


class RealRoadmap(unittest.TestCase):
    def test_every_row_that_is_not_built_has_an_open_chunk(self):
        self.assertEqual(coverage.problems(coverage.ROOT), [])


if __name__ == '__main__':
    unittest.main()
