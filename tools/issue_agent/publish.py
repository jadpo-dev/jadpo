#!/usr/bin/env python3
"""Posts what the issue agent decided (docs/security.md, "The issue agent").

  python3 -I tools/issue_agent/publish.py propose --issue N --answer DIR
  python3 -I tools/issue_agent/publish.py answer --issue N --answer DIR --link URL --kind KIND

These run in the workflow's `propose` and `answer` jobs, which hold write
tokens and no secret, and never run the model or anything it wrote: the
change arrives as a patch, which is data.

`propose` applies `change.patch` to the checkout, refusing one that touches
`.github/` or `tools/issue_agent/`, commits it to the branch
`issue-agent/<issue>` (that branch alone), and opens a draft pull request
from it. Its pull requests go through the gate and review like any other:
a maintainer who has read one marks it ready for review, which starts CI.
Where the repository doesn't let workflows open pull requests, the branch
is left for a maintainer to open one from. It writes `link` and `kind`
(`pull-request`, `branch` or nothing) to the job's outputs.

`answer` posts `reply.md` on the issue, with the link.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools' / 'checks'))
import commit_type  # noqa: E402

BASE = 'main'
UNCHANGEABLE = ('.github/', 'tools/issue_agent/')
MAX_COMMENT = 60_000
AUTHOR = ['-c', 'user.name=github-actions[bot]',
          '-c', 'user.email=41898282+github-actions[bot]@users.noreply.github.com']
FOOTER = ('<sub>Written by the issue agent from the repository\'s docs and code. A maintainer reads '
          'every change before it merges.</sub>')


def run(*args, check=True, cwd=ROOT) -> subprocess.CompletedProcess:
    result = subprocess.run(list(args), cwd=cwd, capture_output=True, text=True)
    if check and result.returncode:
        sys.exit(f'{" ".join(args[:3])} failed:\n{result.stderr}')
    return result


def touched_paths(patch: Path) -> list[str]:
    """The paths a patch changes; renames and copies are refused outright."""
    text = patch.read_text(errors='replace')
    if any(line.startswith(('rename from ', 'copy from ')) for line in text.splitlines()):
        sys.exit('the change renames or copies a file; the agent writes whole files only')
    result = run('git', 'apply', '--numstat', '-z', str(patch), cwd=patch.parent)
    paths = []
    for record in result.stdout.split('\0'):
        if record.strip():
            paths.append(record.split('\t', 2)[2])
    return paths


def refused(paths: list[str]) -> list[str]:
    return [p for p in paths if p.startswith(UNCHANGEABLE) or p in ('.github', 'tools/issue_agent')]


def title(proposed: str, issue: int) -> str:
    match = commit_type.TITLE.match(proposed.strip())
    if match and match.group('type') in commit_type.TYPES:
        return proposed.strip()
    return f'fix: settle issue #{issue}'


def output(**values) -> None:
    path = os.environ.get('GITHUB_OUTPUT')
    lines = ''.join(f'{key}={value}\n' for key, value in values.items())
    if path:
        with open(path, 'a') as file:
            file.write(lines)
    else:
        print(lines, end='')


def propose(issue: int, answer: Path) -> None:
    patch = answer / 'change.patch'
    if not patch.exists() or not patch.read_text().strip():
        print('no change to propose')
        output(link='', kind='')
        return
    paths = touched_paths(patch)
    if refused(paths):
        print(f'the change touches files the agent may not change: {", ".join(refused(paths))}')
        output(link='', kind='')
        return
    change = json.loads((answer / 'change.json').read_text()) if (answer / 'change.json').exists() else {}
    subject = title(str(change.get('title', '')), issue)
    branch = f'issue-agent/{issue}'
    repository = os.environ['GITHUB_REPOSITORY']

    run('git', 'apply', '--index', str(patch))
    run('git', *AUTHOR, 'commit', '--quiet', '-m', subject, '-m', f'Answers #{issue}; written by the issue agent.')
    run('gh', 'auth', 'setup-git')
    # The agent's own branch, named by the issue, is the only ref it pushes.
    run('git', 'push', '--force', 'origin', f'HEAD:refs/heads/{branch}')

    existing = run('gh', 'pr', 'list', '--repo', repository, '--head', branch, '--state', 'open',
                   '--json', 'url', '--jq', '.[0].url // ""').stdout.strip()
    if existing:
        output(link=existing, kind='pull-request')
        return
    body = answer / 'pull-request.md'
    body.write_text(
        f'{str(change.get("summary", "")).strip()}\n\n'
        f'Answers #{issue}. Opened as a draft by the issue agent, from a public issue: read it as you '
        'would any contributor\'s change, against the area pages. Marking it ready for review starts '
        'CI, whose gate it must pass like any other pull request.\n')
    created = run('gh', 'pr', 'create', '--repo', repository, '--draft', '--base', BASE, '--head', branch,
                  '--title', subject, '--body-file', str(body), check=False)
    if created.returncode == 0:
        output(link=created.stdout.strip().splitlines()[-1], kind='pull-request')
        return
    print(f'the pull request was not opened ({created.stderr.strip()}); the branch is left for a maintainer')
    output(link=f'https://github.com/{repository}/compare/{BASE}...{branch}?expand=1', kind='branch')


def comment(reply: str, link: str, kind: str) -> str:
    if kind == 'pull-request':
        where = f'\n\nA draft pull request with the change: {link}. A maintainer reviews it before it can merge.'
    elif kind == 'branch':
        where = f'\n\nThe change is on a branch, for a maintainer to open as a pull request: {link}'
    else:
        where = ''
    tail = f'{where}\n\n{FOOTER}\n'
    room = MAX_COMMENT - len(tail)
    reply = reply.strip()
    if len(reply) > room:
        reply = reply[:room - 2].rstrip() + ' …'
    return reply + tail


def post(issue: int, answer: Path, link: str, kind: str) -> None:
    reply = answer / 'reply.md'
    if not reply.exists() or not reply.read_text().strip():
        print('no reply to post')
        return
    body = answer / 'comment.md'
    body.write_text(comment(reply.read_text(), link, kind))
    run('gh', 'issue', 'comment', str(issue), '--repo', os.environ['GITHUB_REPOSITORY'],
        '--body-file', str(body))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('action', choices=['propose', 'answer'])
    parser.add_argument('--issue', type=int, required=True)
    parser.add_argument('--answer', type=Path, required=True)
    parser.add_argument('--link', default='')
    parser.add_argument('--kind', default='', choices=['', 'pull-request', 'branch'])
    args = parser.parse_args()
    if args.action == 'propose':
        propose(args.issue, args.answer)
    else:
        post(args.issue, args.answer, args.link, args.kind)
    return 0


if __name__ == '__main__':
    sys.exit(main())
