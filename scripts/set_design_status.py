#!/usr/bin/env python3
"""Update the status metadata of one Cell design document."""

from __future__ import annotations

import argparse
import re
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
DESIGN_ROOT = (ROOT / "docs" / "design").resolve()
STATUSES = ("draft", "review", "approved", "implemented", "verified")
STATUS_RE = re.compile(
    r"^(?P<prefix>-[ \t]+状态：\s*`)(?P<status>"
    + "|".join(STATUSES)
    + r")(?P<suffix>`\s*)$",
    re.MULTILINE,
)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("document", type=Path, help="Markdown file under docs/design")
    parser.add_argument("status", choices=STATUSES)
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    document = args.document.resolve()

    if document.suffix.lower() != ".md" or not document.is_relative_to(DESIGN_ROOT):
        raise SystemExit(f"Refusing to edit a non-design Markdown file: {document}")
    if not document.is_file():
        raise SystemExit(f"Document does not exist: {document}")

    source = document.read_text(encoding="utf-8")
    matches = list(STATUS_RE.finditer(source))
    if len(matches) != 1:
        raise SystemExit(
            f"Expected exactly one '- 状态：`...`' field, found {len(matches)}: {document}"
        )

    current = matches[0].group("status")
    relative = document.relative_to(ROOT)
    if current == args.status:
        print(f"{relative}: status is already {current}")
        return 0

    updated = STATUS_RE.sub(
        lambda match: f"{match.group('prefix')}{args.status}{match.group('suffix')}",
        source,
        count=1,
    )
    document.write_text(updated, encoding="utf-8")
    print(f"{relative}: {current} -> {args.status}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
