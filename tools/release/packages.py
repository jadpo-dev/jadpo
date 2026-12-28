#!/usr/bin/env python3
"""Jadpo's own packages and the registry, held to the next release before
it ships (docs/documentation.md, "Versions and releases").

A rule a release adds can stop a published package compiling, and a change
to the registry protocol can stop every install from jadpo.dev. Neither
shows in this repository's tests, which keep copies of the packages and a
registry of their own. So this runs `jadpo` on the real ones:

- each `package-*` repository of the jadpo-dev organisation passes
  `jadpo package check`. A fix only the next release accepts can't merge
  before that release is out, so it waits on the repository's
  `next-jadpo` branch, which is checked in place of the default one;
- each of them installs from the registry into a new app. A package that
  is refused for its own code passes here when its repository's check
  passed: the fixed version is published once the release is out, and the
  list of those is printed.

The rehearsal runs it with the `jadpo` it built, when JADPO_CHECK_PACKAGES
is `true`, as validation.yml's `release` job sets it: it reads GitHub and
jadpo.dev, and the gate on a developer's machine reads neither. A problem
fails release-please's own pull request (JADPO_RELEASE_PULL_REQUEST) and
is a warning on any other, so the change that breaks a package says so.

  python3 tools/release/packages.py <jadpo>
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import NamedTuple

ORGANISATION = 'jadpo-dev'
PREFIX = 'package-'
NEXT = 'next-jadpo'
LIMIT = 300


class Outcome(NamedTuple):
    """What one package's two checks gave: a problem's text, or `None`."""
    package: str
    branch: str
    check: str | None
    install: str | None
    # The install was refused for the package's own code, not by the
    # registry's answers.
    own_code: bool


def environment(jadpo: Path) -> dict[str, str]:
    """The environment a package's code runs in: no GitHub token, and
    PostgreSQL's own programs on the PATH where Ubuntu keeps them."""
    env = {name: value for name, value in os.environ.items() if name not in ('GH_TOKEN', 'GITHUB_TOKEN')}
    servers = sorted(Path('/usr/lib/postgresql').glob('*/bin'), key=lambda path: int(path.parent.name))
    env['PATH'] = os.pathsep.join([*map(str, servers[-1:]), env.get('PATH', '')])
    return {**env, 'JADPO_BIN': str(jadpo), 'JADPO_TOOLCHAIN': 'local'}


def run(command: list[str], cwd: Path, env: dict[str, str]) -> tuple[int, str]:
    try:
        process = subprocess.run(command, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                 stdin=subprocess.DEVNULL, text=True, errors='replace', timeout=LIMIT)
    except subprocess.TimeoutExpired:
        return 1, f'`{" ".join(command)}` took more than {LIMIT} seconds'
    return process.returncode, process.stdout


def repositories() -> list[str]:
    """The organisation's public `package-*` repositories, archived ones
    left out."""
    found, page = [], 1
    while True:
        request = urllib.request.Request(
            f'https://api.github.com/orgs/{ORGANISATION}/repos?type=public&per_page=100&page={page}',
            headers={'Accept': 'application/vnd.github+json'})
        token = os.environ.get('GH_TOKEN')
        if token:
            request.add_header('Authorization', f'Bearer {token}')
        with urllib.request.urlopen(request, timeout=30) as answer:
            listed = json.load(answer)
        found += [each['name'] for each in listed if each['name'].startswith(PREFIX) and not each['archived']]
        if len(listed) < 100:
            return sorted(found)
        page += 1


def first_error(output: str) -> str:
    """The first problem `jadpo` printed, up to the blank line after it."""
    lines = output.splitlines()
    start = next((at for at, line in enumerate(lines) if line.startswith('error')), None)
    if start is None:
        return '\n'.join(lines[-5:])
    end = next((at for at in range(start, len(lines)) if not lines[at].strip()), len(lines))
    return '\n'.join(lines[start:end])


def refused_for_its_code(output: str) -> bool:
    """Whether every problem of a refused install is in the package's own
    code: a `registry.` or `install.` rule is about the registry's
    answers, or what it served."""
    rules = [line.split(':', 1)[1].strip() for line in output.splitlines() if line.strip().startswith('rule:')]
    return bool(rules) and not any(rule.startswith(('registry.', 'install.')) for rule in rules)


def registry_name(index: str) -> str | None:
    """`@jadpo/open-ai`, from the publisher and the name `package.jadpo`
    gives: `OpenAi.v2` is `open-ai` on the registry."""
    publisher = name = None
    for line in index.splitlines():
        words = line.split()
        if words[:1] == ['package']:
            name = words[1].split('.')[0]
        elif words[:1] == ['publisher:']:
            publisher = words[1].strip('"')
    if not name or not publisher:
        return None
    kebab = ''.join(f'-{c.lower()}' if c.isupper() else c for c in name).lstrip('-')
    return f'{publisher}/{kebab}'


def check_one(repository: str, jadpo: Path, scratch: Path) -> Outcome:
    env = environment(jadpo)
    url = f'https://github.com/{ORGANISATION}/{repository}'
    folder = scratch / repository
    # Its whole history: the check compares a release with the tag before.
    code, said = run(['git', 'clone', '--quiet', url, str(folder)], scratch, env)
    if code:
        return Outcome(repository, '', f'{url} couldn\'t be cloned:\n{said}', None, False)
    waiting, _ = run(['git', 'rev-parse', '--verify', '--quiet', f'origin/{NEXT}'], folder, env)
    branch = 'its default branch'
    if waiting == 0:
        branch = NEXT
        code, said = run(['git', 'checkout', '--quiet', NEXT], folder, env)
        if code:
            return Outcome(repository, branch, said, None, False)
    name = registry_name((folder / 'package.jadpo').read_text())
    code, said = run([str(jadpo), 'package', 'check'], folder, env)
    check = first_error(said) if code else None
    if name is None:
        return Outcome(repository, branch, check or 'package.jadpo names no package and publisher', None, False)

    app = 'app_' + repository.removeprefix(PREFIX).replace('-', '_')
    code, said = run([str(jadpo), 'new', app], scratch, env)
    if code:
        return Outcome(repository, branch, check, f'`jadpo new` failed:\n{said}', False)
    code, said = run([str(jadpo), 'package', 'add', name], scratch / app, env)
    return Outcome(repository, branch, check, first_error(said) if code else None,
                   bool(code) and refused_for_its_code(said))


def judge(outcomes: list[Outcome]) -> tuple[list[str], list[str]]:
    """The problems, and the packages whose fixed version is to be
    published once the release is out."""
    problems, publish = [], []
    for each in outcomes:
        if each.check:
            problems.append(f'{each.package}: `jadpo package check` fails on {each.branch}:\n{each.check}')
        if each.install and not each.own_code:
            problems.append(f'{each.package}: it can\'t be installed from the registry:\n{each.install}')
        elif each.install and not each.check:
            publish.append(each.package)
    return problems, publish


def verify(jadpo: Path, release: bool) -> int:
    """Checks every package with this `jadpo` and says what it found: 1
    for a problem on release-please's pull request, else 0."""
    found, publish = [], []
    try:
        found = repositories()
        if not found:
            raise ValueError(f'no {PREFIX}* repository in {ORGANISATION}')
        with tempfile.TemporaryDirectory(prefix='jadpo-packages-') as made, ThreadPoolExecutor(4) as pool:
            outcomes = list(pool.map(lambda each: check_one(each, jadpo, Path(made)), found))
        problems, publish = judge(outcomes)
    except (OSError, ValueError) as error:
        problems = [f'the packages couldn\'t be read: {error}']
    for problem in problems:
        print(f'{"FAIL" if release else "warning:"} {problem}\n')
    if problems and not release and os.environ.get('GITHUB_ACTIONS') == 'true':
        names = ' '.join(problem.split('\n')[0] for problem in problems)
        print(f'::warning title=The next release would break packages::{names}')
    for package in publish:
        print(f'{package}: publish its next version once this release is out; the published one no longer installs')
    if not problems:
        print(f'{len(found)} packages pass their check, and the registry answers as this jadpo reads it')
    return 1 if problems and release else 0


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    return verify(Path(sys.argv[1]).resolve(), os.environ.get('JADPO_RELEASE_PULL_REQUEST') == 'true')


if __name__ == '__main__':
    sys.exit(main())
