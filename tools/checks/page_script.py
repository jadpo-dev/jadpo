#!/usr/bin/env python3
"""The scripts Jadpo's pages carry, as they are sent.

`page.js`, `fields.js`, `map.js` and `inside.js` in crates/jadpo-runtime/src/http/ are
written for whoever reads them. What a page is sent is a copy with the comments
and the indentation taken out, `page.min.js` beside each, named by its hash in
the Rust that serves it. Nothing is renamed or joined, so a line in a browser's
error is still a line someone can find.

Run it after any change to one of them; `--check` only says what is out of
date.
"""

import base64
import hashlib
import re
import sys
from pathlib import Path

HTTP = Path(__file__).resolve().parents[2] / 'crates/jadpo-runtime/src/http'
# Each script, and the file and the constants that hold its path and its hash.
SCRIPTS = [
    ('page', 'script.rs', 'SCRIPT_PATH', 'SCRIPT_HASH'),
    ('fields', 'fields.rs', 'FIELDS_PATH', 'FIELDS_HASH'),
    ('map', 'map.rs', 'SCRIPT_PATH', 'SCRIPT_HASH'),
    ('inside', 'inside.rs', 'SCRIPT_PATH', 'SCRIPT_HASH'),
]
# What a `/` after it begins a regular expression rather than divides.
BEFORE_REGEX = set('(,=:[!&|?{};<>+-*%~^')
WORDS = {'return', 'typeof', 'case', 'of', 'in', 'await', 'void', 'delete'}


def quoted(text, at):
    """Where the string that starts at `at` ends."""
    end = at + 1
    while text[end] != text[at]:
        end += 2 if text[end] == '\\' else 1
    return end + 1


def regex(text, at):
    end, listed = at + 1, False
    while listed or text[end] != '/':
        if text[end] == '\\':
            end += 1
        elif text[end] in '[]':
            listed = text[end] == '['
        end += 1
    return end + 1


def template(text, at):
    end = at + 1
    while text[end] != '`':
        if text[end] == '\\':
            end += 2
        elif text.startswith('${', end):
            end = code(text, end + 2, [], '}') + 1
        else:
            end += 1
    return end + 1


def code(text, at, out, close=None):
    """Puts the code from `at` in `out` without its comments, up to a `close`
    that nothing in it opened, and gives where that is."""
    depth, last = 0, ''
    while at < len(text):
        c = text[at]
        if c == close and depth == 0:
            return at
        if text.startswith('//', at):
            at = text.find('\n', at)
            if at < 0:
                return len(text)
            continue
        if text.startswith('/*', at):
            at = text.index('*/', at) + 2
            continue
        start = at
        if c in '\'"':
            at = quoted(text, at)
        elif c == '`':
            at = template(text, at)
        elif c == '/' and (not last or last in BEFORE_REGEX or last in WORDS):
            at = regex(text, at)
        elif c.isalnum() or c in '_$':
            at = re.compile(r'[\w$]+').match(text, at).end()
        else:
            at += 1
            depth += (c == '{') - (c == '}')
        piece = text[start:at]
        out.append((piece, c in '\'"`/' and len(piece) > 1))
        if not c.isspace():
            last = piece
    return at


def sent(text):
    """`text` as it is sent."""
    pieces = []
    code(text, 0, pieces)
    # A text or a template is kept as it is, whatever lines it has.
    held = []
    joined = ''
    for piece, whole in pieces:
        if whole:
            joined += f'\0{len(held)}\0'
            held.append(piece)
        else:
            joined += piece
    lines = (line.strip() for line in joined.split('\n'))
    short = '\n'.join(line for line in lines if line) + '\n'
    return re.sub('\0(\\d+)\0', lambda at: held[int(at[1])], short)


def main():
    check = '--check' in sys.argv[1:]
    old = []
    for name, rust, path, whole in SCRIPTS:
        copy = sent((HTTP / f'{name}.js').read_text())
        digest = hashlib.sha256(copy.encode()).digest()
        source = (HTTP / rust).read_text()
        named = re.sub(
            rf'({path}: &str = ")[^"]*"',
            rf'\g<1>/_jadpo/{name}-{digest[:4].hex()}.js"',
            source,
        )
        named = re.sub(
            rf'({whole}: &str =\s*")[^"]*"',
            lambda at: f'{at[1]}sha256-{base64.b64encode(digest).decode()}"',
            named,
        )
        file = HTTP / f'{name}.min.js'
        for target, text in [(file, copy), (HTTP / rust, named)]:
            if not target.exists() or target.read_text() != text:
                old.append(target.name)
                if not check:
                    target.write_text(text)
    if check and old:
        print(f'out of date: {", ".join(old)}. Run `python3 tools/checks/page_script.py`')
        return 1
    print(f'page scripts: {"written: " + ", ".join(old) if old else "up to date"}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
