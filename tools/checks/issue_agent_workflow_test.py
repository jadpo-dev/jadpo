#!/usr/bin/env python3
"""Tests for tools/checks/issue_agent_workflow.py.

  python3 tools/checks/issue_agent_workflow_test.py
"""

import unittest

import issue_agent_workflow as check

PIN = 'actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1'

# The smallest workflow the check passes: a job that holds the model's key
# with a read-only token, and a job that writes and holds no secret.
GOOD = f'''name: Issue agent

on:
  issues:
    types: [opened]
  workflow_dispatch:
    inputs:
      issue:
        description: The issue
        required: true
        type: number

permissions: {{}}

jobs:
  read:
    if: vars.ISSUE_AGENT == 'on'
    runs-on: ubuntu-24.04
    permissions:
      contents: read
      issues: read
    outputs:
      ran: ${{{{ steps.key.outputs.present }}}}
    steps:
      - name: Whether the key is set
        id: key
        env:
          ANTHROPIC_API_KEY: ${{{{ secrets.ANTHROPIC_API_KEY }}}}
        run: |
          if [ -n "$ANTHROPIC_API_KEY" ]; then
            echo present=true >> "$GITHUB_OUTPUT"
          fi
      - uses: {PIN}
        if: steps.key.outputs.present == 'true'
        with:
          persist-credentials: false
      - name: Answer
        if: steps.key.outputs.present == 'true'
        env:
          ANTHROPIC_API_KEY: ${{{{ secrets.ANTHROPIC_API_KEY }}}}
          ISSUE: ${{{{ github.event.issue.number || inputs.issue }}}}
        run: python3 -I tools/issue_agent/agent.py --issue "$ISSUE"
  answer:
    needs: read
    if: vars.ISSUE_AGENT == 'on' && needs.read.outputs.ran == 'true'
    runs-on: ubuntu-24.04
    permissions:
      issues: write
    steps:
      - uses: {PIN}
        with:
          persist-credentials: false
      - name: Comment
        env:
          GH_TOKEN: ${{{{ github.token }}}}
          TITLE: ${{{{ github.event.issue.title }}}}
        run: python3 -I tools/issue_agent/publish.py answer
'''


def problems(text, scripts=None):
    return check.problems(text, scripts or {})


def assert_flags(test, text, fragment):
    found = problems(text)
    test.assertTrue(any(fragment in p for p in found),
                    f'expected a problem containing {fragment!r}, got {found}')


class Parser(unittest.TestCase):
    def test_reads_mappings_sequences_and_block_scalars(self):
        tree = check.parse(GOOD)
        self.assertEqual(tree['permissions'], {})
        self.assertEqual(tree['on']['issues']['types'], ['opened'])
        steps = tree['jobs']['read']['steps']
        self.assertEqual(steps[0]['id'], 'key')
        self.assertIn('echo present=true', steps[0]['run'])
        self.assertEqual(steps[1]['with']['persist-credentials'], 'false')
        self.assertEqual(steps[1]['uses'], PIN.split(' #')[0])

    def test_refuses_what_it_does_not_read(self):
        for text in ['a: &x 1\nb: *x\n', 'a: {b: 1}\n', 'a: !tag 1\n', '---\na: 1\n']:
            with self.assertRaises(check.Unsupported, msg=text):
                check.parse(text)


class Workflow(unittest.TestCase):
    def test_the_smallest_good_workflow_passes(self):
        self.assertEqual(problems(GOOD), [])

    def test_the_repository_workflow_passes(self):
        self.assertEqual(check.check_repository(), [])

    def test_issue_text_in_a_run_command(self):
        bad = GOOD.replace('run: python3 -I tools/issue_agent/publish.py answer',
                           'run: echo "${{ github.event.issue.body }}"')
        assert_flags(self, bad, 'run:')

    def test_any_expression_in_a_run_command(self):
        bad = GOOD.replace('--issue "$ISSUE"', '--issue "${{ inputs.issue }}"')
        assert_flags(self, bad, 'run:')

    def test_issue_text_outside_env(self):
        bad = GOOD.replace("if: vars.ISSUE_AGENT == 'on' && needs",
                           "if: contains(github.event.issue.body, 'x') && vars.ISSUE_AGENT == 'on' && needs")
        assert_flags(self, bad, 'github.event.issue.body')
        bad = GOOD.replace('          persist-credentials: false\n      - name: Comment',
                           '          persist-credentials: false\n          ref: ${{ github.event.issue.title }}\n      - name: Comment')
        assert_flags(self, bad, 'github.event.issue.title')

    def test_top_level_permissions_must_be_empty(self):
        assert_flags(self, GOOD.replace('permissions: {}', 'permissions: write-all'), 'top level')
        assert_flags(self, GOOD.replace('permissions: {}\n', ''), 'top level')

    def test_every_job_names_its_permissions(self):
        bad = GOOD.replace('    permissions:\n      issues: write\n', '')
        assert_flags(self, bad, 'answer')

    def test_no_scope_beyond_contents_issues_and_pull_requests(self):
        for scope in ['actions', 'id-token', 'packages', 'checks', 'statuses', 'security-events']:
            bad = GOOD.replace('      issues: write\n', f'      issues: write\n      {scope}: write\n')
            assert_flags(self, bad, scope)

    def test_the_job_holding_the_key_cannot_write(self):
        for scope in ['contents', 'issues']:
            bad = GOOD.replace(f'      {scope}: read\n', f'      {scope}: write\n', 1)
            assert_flags(self, bad, 'holds the model')

    def test_no_secret_but_the_model_key(self):
        bad = GOOD.replace('GH_TOKEN: ${{ github.token }}', 'GH_TOKEN: ${{ secrets.RELEASE_TOKEN }}')
        assert_flags(self, bad, 'secrets.RELEASE_TOKEN')
        bad = GOOD.replace('secrets.ANTHROPIC_API_KEY }}\n          ISSUE',
                           'toJSON(secrets) }}\n          ISSUE')
        assert_flags(self, bad, 'secrets')

    def test_the_key_only_in_a_step_env(self):
        bad = GOOD.replace('    runs-on: ubuntu-24.04\n    permissions:\n      contents: read',
                           '    runs-on: ubuntu-24.04\n    env:\n      KEY: ${{ secrets.ANTHROPIC_API_KEY }}\n'
                           '    permissions:\n      contents: read')
        assert_flags(self, bad, 'step')

    def test_the_key_never_beside_a_token(self):
        bad = GOOD.replace('          ISSUE: ${{ github.event.issue.number || inputs.issue }}',
                           '          ISSUE: ${{ github.event.issue.number || inputs.issue }}\n'
                           '          GH_TOKEN: ${{ github.token }}')
        assert_flags(self, bad, 'token')

    def test_a_writing_job_holds_no_secret(self):
        bad = GOOD.replace('TITLE: ${{ github.event.issue.title }}',
                           'ANTHROPIC_API_KEY: ${{ secrets.ANTHROPIC_API_KEY }}')
        assert_flags(self, bad, 'holds the model')

    def test_every_job_waits_for_the_variable(self):
        bad = GOOD.replace("if: vars.ISSUE_AGENT == 'on' && needs.read", 'if: needs.read')
        assert_flags(self, bad, 'ISSUE_AGENT')

    def test_only_issue_and_dispatch_triggers(self):
        for trigger in ['pull_request_target', 'workflow_run', 'issue_comment', 'push']:
            bad = GOOD.replace('  workflow_dispatch:\n', f'  {trigger}:\n  workflow_dispatch:\n')
            assert_flags(self, bad, trigger)

    def test_actions_pinned_and_checkout_without_credentials(self):
        assert_flags(self, GOOD.replace(PIN, 'actions/checkout@v7', 1), 'pinned')
        bad = GOOD.replace('          persist-credentials: false\n      - name: Answer', '      - name: Answer')
        assert_flags(self, bad, 'persist-credentials')

    def test_never_merges_approves_or_releases(self):
        for command in ['gh pr merge 1 --squash', 'gh pr merge --auto 1', 'gh pr review --approve 1',
                        'gh release create v1', 'gh api repos/o/r/pulls/1/merge']:
            bad = GOOD.replace('python3 -I tools/issue_agent/publish.py answer', command)
            found = problems(bad)
            self.assertTrue(any('never' in p for p in found), (command, found))
        found = problems(GOOD, {'publish.py': 'run(["gh", "pr", "merge", "--auto"])'})
        self.assertTrue(any('publish.py' in p for p in found), found)


if __name__ == '__main__':
    unittest.main()
