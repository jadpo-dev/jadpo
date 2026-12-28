#!/usr/bin/env python3
"""jadpo.dev, rehearsed with a release before it is out (docs/documentation.md,
"Versions and releases").

The site is jadpo-dev/jadpo-website. For release-please's pull request in
the merge queue, this starts the site's `release-rehearsal.yml` with the CI
run holding the release's `jadpo` and docs, and waits for it: the site
builds with those docs, the code and compiler output on its own pages match
that `jadpo`, and those pages have been read against the release. A failure
fails the release, unless a maintainer has put the label
`website-can-wait` on the release's pull request.

GH_TOKEN is WEBSITE_DEPLOY_TOKEN, as for registry.py. GITHUB_TOKEN, the
job's own, reads the pull request's labels. QUEUE_REF is the merge queue's
branch, which names the pull request.

  python3 tools/release/site_rehearsal.py <this repository's run id>
"""
from __future__ import annotations

import json
import os
import re
import subprocess
import sys

import registry
import versions

WORKFLOW = 'release-rehearsal.yml'
LABEL = 'website-can-wait'


def queued_pull_request(ref: str) -> str | None:
    """`932`, of `refs/heads/gh-readonly-queue/main/pr-932-<commit>`."""
    found = re.fullmatch(r'refs/heads/gh-readonly-queue/main/pr-(\d+)-[0-9a-f]+', ref)
    return found.group(1) if found else None


def can_wait(ref: str) -> bool:
    number = queued_pull_request(ref)
    if number is None:
        return False
    read = subprocess.run(['gh', 'pr', 'view', number, '--repo', os.environ['GITHUB_REPOSITORY'], '--json', 'labels'],
                          env={**os.environ, 'GH_TOKEN': os.environ.get('GITHUB_TOKEN', '')},
                          stdout=subprocess.PIPE, text=True)
    # Labels that can't be read don't let a release past the check.
    return read.returncode == 0 and any(label['name'] == LABEL for label in json.loads(read.stdout)['labels'])


def rehearse(run_id: str, version: str) -> str | None:
    """What stops the release, or None."""
    if not os.environ.get('GH_TOKEN'):
        return ("WEBSITE_DEPLOY_TOKEN isn't set, so the site can't be tried with this release. "
                'docs/documentation.md, "Versions and releases", says how to make it.')
    run = registry.start({'run': run_id, 'version': version},
                         f'Release rehearsal {version} with run {run_id}', WORKFLOW)
    if run is None:
        return f"{WORKFLOW} in {registry.REPOSITORY} didn't start; WEBSITE_DEPLOY_TOKEN may have expired."
    url = f'https://github.com/{registry.REPOSITORY}/actions/runs/{run}'
    print(f'Waiting for {url}', flush=True)
    if registry.wait(run, 35) == 'success':
        return None
    return (f"jadpo.dev isn't ready for {version}: {url}. Fix it in the website's repository "
            '(its AGENTS.md, "Before a Jadpo release"), then queue the release again.')


def main() -> int:
    if len(sys.argv) != 2 or not re.fullmatch(r'\d+', sys.argv[1]):
        print(__doc__)
        return 2
    version = versions.workspace_version(versions.ROOT)
    problem = rehearse(sys.argv[1], version)
    if problem is None:
        print(f'jadpo.dev is ready for {version}')
        return 0
    if can_wait(os.environ.get('QUEUE_REF', '')):
        print(f'::warning::{problem} The release goes ahead: its pull request has the label `{LABEL}`.')
        return 0
    print(f'::error::{problem} To release anyway, a maintainer puts the label `{LABEL}` on its pull request.')
    return 1


if __name__ == '__main__':
    sys.exit(main())
