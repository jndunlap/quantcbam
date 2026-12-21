"""Print one release's notes from CHANGELOG.md, for the GitHub release of its tag.

Usage: python3 scripts/release-notes.py [VERSION]

VERSION is a release such as 0.1.0 (a leading v is accepted); without it, the latest release.
Exits non-zero if the changelog has no such release, or the release has no notes.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

CHANGELOG = Path(__file__).resolve().parents[1] / "CHANGELOG.md"
HEADING = re.compile(r"^## \[(?P<version>[^\]]+)\](?: - (?P<date>\d{4}-\d{2}-\d{2}))?$", re.M)


def releases(text: str) -> dict[str, str]:
    """Each section's notes by version, newest first, without its heading or link references.
    ``Unreleased`` is included under that name."""
    found = list(HEADING.finditer(text))
    notes = {}
    for i, match in enumerate(found):
        end = found[i + 1].start() if i + 1 < len(found) else len(text)
        body = re.sub(r"^\[[^\]]+\]: \S+\n?", "", text[match.end() : end], flags=re.M)
        notes[match["version"]] = body.strip()
    return notes


def notes(version: str | None, text: str) -> str:
    released = {v: n for v, n in releases(text).items() if v != "Unreleased"}
    if not released:
        raise SystemExit("CHANGELOG.md has no release yet.")
    version = (version or next(iter(released))).removeprefix("v")
    if version not in released:
        raise SystemExit(f"CHANGELOG.md has no release {version}; it has {', '.join(released)}.")
    if not released[version]:
        raise SystemExit(f"Release {version} in CHANGELOG.md has no notes.")
    return released[version]


def main() -> None:
    if len(sys.argv) > 2 or sys.argv[1:] in (["-h"], ["--help"]):
        raise SystemExit(__doc__)
    print(notes(sys.argv[1] if len(sys.argv) == 2 else None, CHANGELOG.read_text(encoding="utf-8")))


if __name__ == "__main__":
    main()
