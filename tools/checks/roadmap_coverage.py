#!/usr/bin/env python3
"""Holds docs/roadmap.md to what the area pages say isn't built
(docs/compiler-runtime.md §2.7, "The roadmap covers what isn't built").

  python3 tools/checks/roadmap_coverage.py --check

Each area page's "What is built" table (its first table) gives every
feature a status that starts Built, Partly built or Not built. Every row
that isn't Built must be named by an open chunk of the roadmap, a list item
that starts `[ ]` and the chunk's bold id, on its `Rows:`:

    - [ ] **N3 Acting as an OAuth provider** `opus · high`: area 8, ...
      Rows: area 8, "Driver.apple and oauth_provider:"; area 9, "Scopes".

`Rows:` ends the chunk's text. Each entry is `area <n>, "<the start of the
row's first cell>"`, more rows of the same area following as further
quoted starts, entries separated by `;`. Backticks, links and line breaks
are ignored when comparing, and a start that matches one row whole, or the
start of exactly one row, names it. A ticked chunk names nothing.

It fails when a row that isn't Built has no open chunk naming it, and when
an open chunk names a row that says Built, a row its table lacks, a start
two rows share, or an area with no table, so finishing the roadmap finishes
what the pages specify. A row's own words say what is missing; one chunk
may name several rows, and several chunks one row.
"""
from __future__ import annotations

import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools' / 'docs'))

import agent_guidance  # noqa: E402  (tools/docs reads the tables the same way)

AREA_PAGES = Path('docs/language')
ROADMAP = Path('docs/roadmap.md')
TABLE = '## What is built'
BUILT = 'Built'
OPEN_CHUNK = re.compile(r'^(\s*)(?:[-*]|\d+\.)\s+\[ \]\s+\*\*([^*\s]+)')
ITEM = re.compile(r'^\s*(?:[-*]|\d+\.)\s')
ROWS = 'Rows:'
# One piece of a `Rows:` entry list: an area, a quoted row, or a separator.
PIECE = re.compile(r'\s*(?:area\s+(\d+)\s*,|"([^"]*)"|[,;.]|and\b)\s*')
SAY = 200


def norm(text: str) -> str:
    """Text as rows and names are compared: no backticks, one space between
    words."""
    return ' '.join(text.replace('`', '').split())


@dataclass
class Row:
    area: int
    page: str
    name: str
    status: str

    @property
    def built(self) -> bool:
        return self.status.startswith(BUILT)

    def lacks(self) -> str:
        """What the row says is missing: its words after "Not built yet:",
        or its whole status."""
        said = norm(agent_guidance.plain(self.status))
        _, found, after = said.partition('Not built yet:')
        said = after.strip() if found and after.strip() else said
        return said if len(said) <= SAY else said[:SAY - 1].rstrip() + '…'


@dataclass
class Chunk:
    id: str
    line: int
    text: str


def rows(root: Path) -> dict[int, list[Row]]:
    """Each area's "What is built" rows, by its number."""
    found = {}
    for path in sorted((root / AREA_PAGES).glob('[0-9][0-9]-*.md')):
        table = agent_guidance.section(path.read_text(), TABLE)
        if table is None:
            continue
        page = str(AREA_PAGES / path.name)
        found[int(path.name[:2])] = [Row(int(path.name[:2]), page, norm(agent_guidance.plain(cells[0])), cells[-1])
                                     for cells in agent_guidance.first_table(table)]
    return found


def open_chunks(text: str) -> list[Chunk]:
    """Each open chunk: its id, first line, and its text to the next item,
    blank line or heading."""
    chunks, current = [], None
    for number, line in enumerate(text.split('\n'), 1):
        start = OPEN_CHUNK.match(line)
        if start:
            current = Chunk(start.group(2), number, line)
            chunks.append(current)
        elif current and line.strip() and not ITEM.match(line) and not line.startswith('#'):
            current.text += '\n' + line
        else:
            current = None
    return chunks


def named(chunk: Chunk) -> tuple[list[tuple[int, str]], str | None]:
    """The rows a chunk's `Rows:` names, as (area, start), or why they
    can't be read."""
    _, found, listed = ' '.join(chunk.text.split()).partition(ROWS)
    if not found:
        return [], None
    names, area, at = [], None, 0
    while at < len(listed):
        piece = PIECE.match(listed, at)
        if not piece or piece.end() == at:
            return [], listed[at:at + 40]
        if piece.group(1):
            area = int(piece.group(1))
        elif piece.group(2) is not None:
            if area is None:
                return [], listed[at:at + 40]
            names.append((area, norm(piece.group(2))))
        at = piece.end()
    return names, None


def find(table: list[Row], start: str) -> list[Row]:
    """The rows a start names: the one it matches whole, else those it
    starts."""
    whole = [row for row in table if row.name == start]
    return whole or [row for row in table if start and row.name.startswith(start)]


def problems(root: Path = ROOT) -> list[str]:
    tables = rows(root)
    path = root / ROADMAP
    chunks = open_chunks(path.read_text()) if path.is_file() else []
    found, covered = [], set()
    for chunk in chunks:
        where = f'{ROADMAP}:{chunk.line}: chunk {chunk.id}'
        names, unread = named(chunk)
        if unread is not None:
            found.append(f'{where}\'s {ROWS} can\'t be read at "{unread.strip()}": write each row as '
                         'area <n>, "<the start of the row>", the rows of one area as more quoted starts, '
                         'entries separated by ;, and nothing after them')
            continue
        for area, start in names:
            if area not in tables:
                found.append(f'{where} names area {area}, "{start}", and {AREA_PAGES} has no page {area:02d}-*.md '
                             f'with a "{TABLE[3:]}" table: check the area\'s number')
                continue
            matches = find(tables[area], start)
            page = tables[area][0].page if tables[area] else f'{AREA_PAGES}/{area:02d}-*.md'
            if not matches:
                found.append(f'{where} names area {area}, "{start}", and {page}\'s "{TABLE[3:]}" table has no row '
                             f'starting "{start}": copy the start of the row\'s first cell')
            elif len(matches) > 1:
                listed = '", "'.join(row.name for row in matches)
                found.append(f'{where} names area {area}, "{start}", which starts {len(matches)} rows of {page} '
                             f'("{listed}"): quote more of the one it builds')
            elif matches[0].built:
                found.append(f'{where} names area {area}, "{matches[0].name}", whose row in {page} says Built: '
                             f'take it out of {ROWS}, or correct the row if part of it isn\'t built')
            else:
                covered.add((area, matches[0].name))
    for area, table in sorted(tables.items()):
        for row in table:
            if row.built or (area, row.name) in covered:
                continue
            state = 'partly built' if row.status.startswith('Partly built') else 'not built'
            found.append(f'{row.page}, "{TABLE[3:]}": "{row.name}" is {state}, and no open chunk in {ROADMAP} names '
                         f'it. Add area {area}, "{row.name}" (or the start of it) to the {ROWS} of the open chunk '
                         f'that builds it, or write a chunk that does ({ROADMAP}, "How a session works"). '
                         f'What it lacks: {row.lacks()}')
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('--check', action='store_true', help='fail on any row no open chunk names (the default)')
    parser.parse_args()
    found = problems()
    for problem in found:
        print(problem, file=sys.stderr)
    if found:
        print(f'roadmap coverage: {len(found)} problem{"s" if len(found) != 1 else ""}', file=sys.stderr)
        return 1
    print('roadmap coverage: every row that isn\'t built has an open chunk')
    return 0


if __name__ == '__main__':
    sys.exit(main())
