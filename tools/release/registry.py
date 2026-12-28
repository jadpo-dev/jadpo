#!/usr/bin/env python3
"""jadpo.dev's package registry, moved to each release (docs/documentation.md,
"Versions and releases").

The registry is a Jadpo app in jadpo-dev/jadpo-website, whose
`registry-upgrade.yml` does the work. This starts it and waits for it:

- when release-please's pull request is in the merge queue, with the
  `jadpo` CI built from it (`rehearse`): the registry is moved to it,
  tested and built, and nothing is kept, so a release the registry can't
  move to fails before it is out;
- once the release is out (`upgrade`): the registry moves to it on staging,
  then in production, and goes back by itself if that fails.

GH_TOKEN is WEBSITE_DEPLOY_TOKEN, which may start that repository's
workflows and read their runs, and nothing else.

  python3 tools/release/registry.py rehearse <this repository's run id>
  python3 tools/release/registry.py upgrade <vX.Y.Z>
"""
from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import time

REPOSITORY = 'jadpo-dev/jadpo-website'
WORKFLOW = 'registry-upgrade.yml'
EVERY = 20


def gh(*arguments: str) -> tuple[int, str]:
    process = subprocess.run(['gh', *arguments], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return process.returncode, process.stdout.strip()


def named(runs: list[dict], title: str, after: set[int]) -> int | None:
    """The run with this title that wasn't there before it was started."""
    return next((run['databaseId'] for run in runs
                 if run['displayTitle'] == title and run['databaseId'] not in after), None)


def listed(workflow: str) -> list[dict]:
    code, said = gh('run', 'list', '--repo', REPOSITORY, '--workflow', workflow, '--limit', '30',
                    '--json', 'databaseId,displayTitle')
    return json.loads(said) if code == 0 else []


def start(inputs: dict[str, str], title: str, workflow: str = WORKFLOW) -> int | None:
    before = {run['databaseId'] for run in listed(workflow)}
    fields = [part for name, value in inputs.items() for part in ('--field', f'{name}={value}')]
    code, said = gh('workflow', 'run', workflow, '--repo', REPOSITORY, '--ref', 'main', *fields)
    if code:
        print(said)
        return None
    for _ in range(15):
        time.sleep(4)
        run = named(listed(workflow), title, before)
        if run:
            return run
    return None


def wait(run: int, minutes: int) -> str:
    """How the run ended, or `` when it hasn't in this long."""
    for _ in range(minutes * 60 // EVERY):
        code, said = gh('run', 'view', str(run), '--repo', REPOSITORY, '--json', 'status,conclusion')
        # One failed read of GitHub isn't a failed run.
        if code == 0 and json.loads(said)['status'] == 'completed':
            return json.loads(said)['conclusion']
        time.sleep(EVERY)
    return ''


def main() -> int:
    shapes = {'rehearse': r'\d+', 'upgrade': r'v\d+\.\d+\.\d+'}
    if len(sys.argv) != 3 or not re.fullmatch(shapes.get(sys.argv[1], '(?!)'), sys.argv[2]):
        print(__doc__)
        return 2
    command, value = sys.argv[1:]
    if not os.environ.get('GH_TOKEN'):
        print('::error::WEBSITE_DEPLOY_TOKEN isn\'t set, so the registry can\'t be moved to this release. '
              'docs/documentation.md, "Versions and releases", says how to make it.')
        return 1
    inputs, title, minutes = {
        'rehearse': ({'run': value}, f'Registry upgrade rehearsed with run {value}', 60),
        'upgrade': ({'tag': value}, f'Registry upgrade {value}', 110),
    }[command]
    run = start(inputs, title)
    if run is None:
        print(f'::error::{WORKFLOW} in {REPOSITORY} didn\'t start; WEBSITE_DEPLOY_TOKEN may have expired.')
        return 1
    url = f'https://github.com/{REPOSITORY}/actions/runs/{run}'
    print(f'Waiting for {url}', flush=True)
    ended = wait(run, minutes)
    if ended == 'success':
        print('The registry moves to this release' if command == 'rehearse' else f'The registry runs on {value}')
        return 0
    if command == 'rehearse':
        print(f'::error::The registry can\'t move to this release yet: {url}. '
              'Make the change it needs on the branch `registry-next-jadpo` of the website\'s repository.')
    else:
        print(f'::error::The registry didn\'t move to {value}: {url}. A deploy that fails puts back the version before.')
    return 1


if __name__ == '__main__':
    sys.exit(main())
