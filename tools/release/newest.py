#!/usr/bin/env python3
"""Says whether a release is the newest (docs/documentation.md, "Fixing an
earlier line").

release.yml asks before it publishes: a fix for an earlier release line
must not become what GitHub, npm and Homebrew give someone who asks for
the newest `jadpo`. It prints `newest=true` or `newest=false`, a line for
$GITHUB_OUTPUT. A pre-release is never the newest.

  python3 tools/release/newest.py v0.9.1 published-tags

`published-tags` is a file of the published releases' tags, one a line,
pre-releases and drafts left out.
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

TAG = re.compile(r'v(\d+)\.(\d+)\.(\d+)')


def version(tag: str) -> tuple[int, ...] | None:
    """`v0.9.1` as (0, 9, 1), or None for a pre-release or another tag."""
    match = TAG.fullmatch(tag)
    return tuple(int(part) for part in match.groups()) if match else None


def newest(tag: str, published: list[str]) -> bool:
    this = version(tag)
    return this is not None and all(this >= other for other in map(version, published) if other is not None)


def main() -> None:
    tag, published = sys.argv[1], Path(sys.argv[2])
    print(f"newest={'true' if newest(tag, published.read_text().split()) else 'false'}")


if __name__ == '__main__':
    main()
