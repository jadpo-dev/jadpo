#!/usr/bin/env python3
"""Holds the issue agent's workflow to what it may do (docs/security.md,
"The issue agent").

  python3 tools/checks/issue_agent_workflow.py --check

The agent reads issues anyone can open, so the workflow that runs it
(.github/workflows/issue-agent.yml) must keep that text away from its
shell and its secrets. This fails it when:

- it runs on anything but `issues` and `workflow_dispatch`;
- the top level sets any permission, a job names none, or a job holds a
  scope other than contents, issues and pull-requests;
- a job holding the model's key (`secrets.ANTHROPIC_API_KEY`) has any write
  permission, or the step holding it also holds a token;
- it reads any other secret, or the key anywhere but a step's `env:`;
- a `run:` command holds an expression (`${{ ... }}`) of any kind, or an
  event field other than the issue's number appears outside `env:`;
- a job runs without `vars.ISSUE_AGENT == 'on'` among its conditions;
- an action isn't pinned to a commit, or a checkout keeps its credentials;
- the workflow or the scripts it runs (tools/issue_agent/) merge, approve
  or release anything;
- the agent's instructions no longer say that issue text carries no
  authority.

It reads the workflow with its own small YAML reader, which refuses what
it does not understand (anchors, tags, flow mappings), so the file stays
plain enough to read at a glance.
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ROOT / '.github' / 'workflows' / 'issue-agent.yml'
AGENT = ROOT / 'tools' / 'issue_agent'
INSTRUCTIONS = AGENT / 'instructions.md'
NO_AUTHORITY = 'carries no authority'

KEY = 'ANTHROPIC_API_KEY'
SWITCH = "vars.ISSUE_AGENT == 'on'"
TRIGGERS = {'issues', 'workflow_dispatch'}
SCOPES = {'contents', 'issues', 'pull-requests'}
LEVELS = {'read', 'write', 'none'}
# Event fields that are numbers GitHub sets, not text anyone writes.
SAFE_EVENT = {'github.event.issue.number'}
PINNED = re.compile(r'^[\w.-]+/[\w./-]+@[0-9a-f]{40}$')
EXPRESSION = re.compile(r'\$\{\{(.*?)\}\}', re.S)
SECRET = re.compile(r'\bsecrets\b(?:\.([A-Za-z_][A-Za-z0-9_]*))?')
EVENT = re.compile(r'\bgithub\.(?:event(?:\.[A-Za-z0-9_.-]+)?|head_ref)\b')
NEVER = [
    re.compile(p) for p in (
        r'\bpr\s+merge\b', r'\bpr\s+review\b', r'--auto\b', r'--approve\b', r'auto-?merge',
        r'enablePullRequestAutoMerge', r'/merges?\b', r'\brelease\s+(?:create|upload|edit)\b',
        r'''['"](?:merge|review|release)['"]''',
    )
]


class Unsupported(Exception):
    """YAML this reader does not understand."""


# The YAML reader: block mappings and sequences, plain and quoted scalars,
# `|` and `>` block scalars, `[a, b]` and `{}`. Scalars stay strings.

KEY_LINE = re.compile(r'''^("[^"]*"|'[^']*'|[^\s'"#\[\]{},:&*!|>-][^:#]*?|-[^\s:#][^:#]*?):(?:\s+(.*))?$''')


def _indent(line: str) -> int:
    return len(line) - len(line.lstrip(' '))


def _scalar(text: str):
    text = text.strip()
    if not text:
        return None
    if text[0] in '&*!':
        raise Unsupported(f'anchors, aliases and tags: {text!r}')
    if text == '{}':
        return {}
    if text[0] == '{':
        raise Unsupported(f'flow mapping: {text!r}')
    if text[0] == '[':
        end = text.find(']')
        rest = text[end + 1:].strip()
        if end < 0 or (rest and not rest.startswith('#')) or any(c in text[1:end] for c in '[]{}'):
            raise Unsupported(f'flow sequence: {text!r}')
        inner = text[1:end].strip()
        return [_scalar(item) for item in inner.split(',')] if inner else []
    if text[0] in '"\'':
        quote = text[0]
        i, out = 1, []
        while i < len(text):
            c = text[i]
            if quote == "'" and c == "'":
                if text[i + 1:i + 2] == "'":
                    out.append("'")
                    i += 2
                    continue
                break
            if quote == '"' and c == '\\' and i + 1 < len(text):
                out.append({'n': '\n', 't': '\t'}.get(text[i + 1], text[i + 1]))
                i += 2
                continue
            if quote == '"' and c == '"':
                break
            out.append(c)
            i += 1
        else:
            raise Unsupported(f'unterminated quote: {text!r}')
        rest = text[i + 1:].strip()
        if rest and not rest.startswith('#'):
            raise Unsupported(f'text after a quoted scalar: {text!r}')
        return ''.join(out)
    # A plain scalar ends at a comment.
    comment = re.search(r'\s#', text)
    return (text[:comment.start()] if comment else text).strip()


class _Reader:
    def __init__(self, text: str):
        if re.search(r'^(?:---|\.\.\.)\s*$', text, re.M):
            raise Unsupported('more than one document')
        if '\t' in text:
            raise Unsupported('tabs')
        self.lines = text.split('\n')
        self.i = 0

    def next_indent(self):
        while self.i < len(self.lines):
            stripped = self.lines[self.i].strip()
            if stripped and not stripped.startswith('#'):
                return _indent(self.lines[self.i])
            self.i += 1
        return None

    def content(self) -> str:
        return self.lines[self.i].strip()

    def node(self, indent: int):
        if self.content() == '-' or self.content().startswith('- '):
            return self.sequence(indent)
        return self.mapping(indent)

    def mapping(self, indent: int):
        out: dict = {}
        while True:
            at = self.next_indent()
            if at is None or at < indent:
                return out
            if at > indent:
                raise Unsupported(f'line {self.i + 1}: unexpected indentation')
            line = self.content()
            if line == '-' or line.startswith('- '):
                return out
            match = KEY_LINE.match(line)
            if not match:
                raise Unsupported(f'line {self.i + 1}: not a `key: value` line: {line!r}')
            key = _scalar(match.group(1))
            if key in out:
                raise Unsupported(f'line {self.i + 1}: `{key}` twice')
            self.i += 1
            out[key] = self.value(match.group(2) or '', indent)

    def sequence(self, indent: int):
        out = []
        while True:
            at = self.next_indent()
            if at is None or at < indent:
                return out
            if at > indent:
                raise Unsupported(f'line {self.i + 1}: unexpected indentation')
            line = self.content()
            if not (line == '-' or line.startswith('- ')):
                return out
            rest = line[1:].strip()
            if rest.startswith('- '):
                raise Unsupported(f'line {self.i + 1}: a sequence inside a sequence item')
            if KEY_LINE.match(rest):
                # `- key: value` starts a mapping two columns in.
                self.lines[self.i] = ' ' * (indent + 2) + rest
                out.append(self.mapping(indent + 2))
            else:
                self.i += 1
                out.append(self.value(rest, indent))

    def value(self, rest: str, indent: int):
        rest = rest.strip()
        if re.match(r'^[|>][+-]?(?:\s+#.*)?$', rest):
            return self.block(indent, folded=rest[0] == '>', keep=rest[1:2] == '+', chomp=rest[1:2] == '-')
        if rest and not rest.startswith('#'):
            return _scalar(rest)
        at = self.next_indent()
        if at is None:
            return None
        if at > indent:
            return self.node(at)
        if at == indent and (self.content() == '-' or self.content().startswith('- ')):
            return self.sequence(indent)
        return None

    def block(self, indent: int, folded: bool, keep: bool, chomp: bool) -> str:
        lines, inner = [], None
        while self.i < len(self.lines):
            line = self.lines[self.i]
            if line.strip():
                if _indent(line) <= indent:
                    break
                if inner is None:
                    inner = _indent(line)
                if _indent(line) < inner:
                    raise Unsupported(f'line {self.i + 1}: a block scalar losing its indentation')
                lines.append(line[inner:])
            else:
                lines.append('')
            self.i += 1
        while lines and not lines[-1] and not keep:
            lines.pop()
        text = (' ' if folded else '\n').join(lines)
        return text if chomp else text + '\n'


def parse(text: str):
    reader = _Reader(text)
    at = reader.next_indent()
    if at is None:
        return {}
    if at != 0:
        raise Unsupported('the document must start at column 0')
    tree = reader.node(0)
    if reader.next_indent() is not None:
        raise Unsupported(f'line {reader.i + 1}: unexpected indentation')
    return tree


def _scalars(node, path=()):
    """Every string in the tree with the keys and indexes that lead to it."""
    if isinstance(node, dict):
        for key, value in node.items():
            yield path + (key,), key
            yield from _scalars(value, path + (key,))
    elif isinstance(node, list):
        for index, value in enumerate(node):
            yield from _scalars(value, path + (index,))
    elif isinstance(node, str):
        yield path, node


def _expressions(path, text):
    found = [m.group(1) for m in EXPRESSION.finditer(text)]
    if path and path[-1] == 'if' and not found:
        found = [text]
    return found


def _where(path) -> str:
    return '.'.join(str(p) for p in path)


def _in_env(path) -> bool:
    return len(path) >= 2 and path[-2] == 'env'


def _in_step_env(path) -> bool:
    return (len(path) == 6 and path[0] == 'jobs' and path[2] == 'steps'
            and isinstance(path[3], int) and path[4] == 'env')


def _never(where: str, text: str) -> list[str]:
    out = []
    for pattern in NEVER:
        for match in pattern.finditer(text):
            out.append(f'{where} must never merge, approve or release: `{match.group(0)}`')
    return out


def _holds_key(node) -> bool:
    return any(f'secrets.{KEY}' in text for _, text in _scalars(node))


def problems(text: str, scripts: dict[str, str]) -> list[str]:
    try:
        tree = parse(text)
    except Unsupported as error:
        return [f'issue-agent.yml uses YAML this check does not read ({error}); '
                'keep to block mappings, sequences and `|` scalars']
    if not isinstance(tree, dict):
        return ['issue-agent.yml is not a mapping']
    out: list[str] = []

    on = tree.get('on')
    triggers = on if isinstance(on, (dict, list)) else [on]
    for trigger in triggers:
        if trigger not in TRIGGERS:
            out.append(f'trigger `{trigger}` is not allowed: the agent runs only on `issues` and `workflow_dispatch`')

    if tree.get('permissions') != {}:
        out.append('the top level must set `permissions: {}`, so each job holds only what it names')

    for path, value in _scalars(tree):
        if path and path[-1] == 'run' and '${{' in value:
            out.append(f'`run:` at {_where(path)} holds an expression; pass the value through `env:` and quote it in the shell')
        for expression in _expressions(path, value):
            for match in SECRET.finditer(expression):
                name = match.group(1)
                if name != KEY:
                    out.append(f'`{match.group(0)}` at {_where(path)}: the agent reads no secret but `secrets.{KEY}`')
                elif not _in_step_env(path):
                    out.append(f'`secrets.{KEY}` at {_where(path)}: the key goes only in one step\'s `env:`')
            for match in EVENT.finditer(expression):
                if match.group(0) not in SAFE_EVENT and not _in_env(path):
                    out.append(f'`{match.group(0)}` at {_where(path)} is text anyone can write; it goes only in `env:`')

    jobs = tree.get('jobs')
    if not isinstance(jobs, dict) or not jobs:
        out.append('the workflow has no jobs')
        jobs = {}
    for name, job in jobs.items():
        if not isinstance(job, dict):
            out.append(f'job `{name}` is not a mapping')
            continue
        permissions = job.get('permissions')
        if not isinstance(permissions, dict):
            out.append(f'job `{name}` must name its permissions')
            permissions = {}
        for scope, level in permissions.items():
            if scope not in SCOPES:
                out.append(f'job `{name}` holds `{scope}`; the agent holds only contents, issues and pull-requests')
            elif level not in LEVELS:
                out.append(f'job `{name}`: `{scope}: {level}` is not read, write or none')
        holds_key = _holds_key(job)
        if holds_key and 'write' in permissions.values():
            out.append(f'job `{name}` holds the model\'s key, so its token must be read-only')

        condition = job.get('if') or ''
        condition = EXPRESSION.sub(lambda m: m.group(1), condition).strip() if isinstance(condition, str) else ''
        if '||' in condition or SWITCH not in [term.strip() for term in condition.split('&&')]:
            out.append(f"job `{name}` must run only when `{SWITCH}`, joined to its other conditions by `&&`")

        steps = job.get('steps') or []
        for index, step in enumerate(steps if isinstance(steps, list) else []):
            if not isinstance(step, dict):
                continue
            uses = step.get('uses')
            if isinstance(uses, str):
                if not PINNED.match(uses):
                    out.append(f'job `{name}` step {index + 1}: `{uses}` must be pinned to a commit')
                with_ = step.get('with') or {}
                if uses.startswith('actions/checkout@') and with_.get('persist-credentials') != 'false':
                    out.append(f'job `{name}` step {index + 1}: a checkout sets `persist-credentials: false`')
            env = step.get('env') or {}
            values = [v for v in env.values() if isinstance(v, str)] if isinstance(env, dict) else []
            if any(f'secrets.{KEY}' in v for v in values) and any(
                    'github.token' in v or 'GITHUB_TOKEN' in v for v in values):
                out.append(f'job `{name}` step {index + 1} holds the model\'s key and a token; it may hold only the key')

    out.extend(_never('issue-agent.yml', text))
    for script, source in scripts.items():
        out.extend(_never(script, source))
    return out


def check_repository() -> list[str]:
    if not WORKFLOW.exists():
        return [f'{WORKFLOW.relative_to(ROOT)} is missing']
    scripts = {
        str(path.relative_to(ROOT)): path.read_text()
        for path in sorted(AGENT.glob('*.py')) if not path.name.endswith('_test.py')
    }
    out = problems(WORKFLOW.read_text(), scripts)
    if not INSTRUCTIONS.exists() or NO_AUTHORITY not in INSTRUCTIONS.read_text():
        out.append(f'{INSTRUCTIONS.relative_to(ROOT)} must say that issue text {NO_AUTHORITY}')
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('--check', action='store_true', required=True)
    parser.parse_args()
    found = check_repository()
    for problem in found:
        print(f'issue agent workflow: {problem}', file=sys.stderr)
    if found:
        return 1
    print('issue agent workflow: ok')
    return 0


if __name__ == '__main__':
    sys.exit(main())
