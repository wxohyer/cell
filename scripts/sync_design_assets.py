#!/usr/bin/env python3
"""Inline canonical design assets into self-contained SVG previews."""

from __future__ import annotations

import argparse
import re
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "docs/design/products/cell-blueprint/branding/app-icon-v1.svg"
TARGETS = (
    ROOT / "docs/design/products/cell-blueprint/branding/app-icon-preview-v1.svg",
    ROOT / "docs/design/products/cell-blueprint/screens/editor-workspace-v1.svg",
    ROOT / "docs/design/products/cell-blueprint/screens/debug-workspace-v1.svg",
    ROOT / "docs/design/products/cell-blueprint/screens/agent-workspace-v1.svg",
)
BEGIN = "<!-- CELL_APP_ICON_SYMBOL_BEGIN -->"
END = "<!-- CELL_APP_ICON_SYMBOL_END -->"
BLOCK_RE = re.compile(re.escape(BEGIN) + r".*?" + re.escape(END), re.DOTALL)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="fail when generated blocks are stale")
    mode.add_argument("--watch", action="store_true", help="keep SVG previews synchronized while editing")
    return parser.parse_args()


def build_symbol() -> str:
    source = SOURCE.read_text(encoding="utf-8")
    defs = re.search(r"<defs>(.*?)</defs>", source, re.DOTALL)
    if defs is None:
        raise SystemExit(f"Missing <defs> in {SOURCE.relative_to(ROOT)}")
    body_end = source.rfind("</svg>")
    if body_end < 0:
        raise SystemExit(f"Missing </svg> in {SOURCE.relative_to(ROOT)}")

    content = f"<defs>{defs.group(1)}</defs>{source[defs.end():body_end]}"
    for asset_id in set(re.findall(r'\bid="([^"]+)"', content)):
        prefixed = f"cell-app-icon-{asset_id}"
        content = content.replace(f'id="{asset_id}"', f'id="{prefixed}"')
        content = content.replace(f"url(#{asset_id})", f"url(#{prefixed})")

    return (
        '<symbol id="cell-blueprint-appicon" viewBox="0 0 1024 1024">'
        + content.strip()
        + "</symbol>"
    )


def expected_document(target: Path, symbol: str) -> str:
    source = target.read_text(encoding="utf-8")
    block_count = len(BLOCK_RE.findall(source))
    if block_count == 0:
        source = source.replace(f"<defs>", f"<defs>{BEGIN}\n    {END}", 1)
        block_count = len(BLOCK_RE.findall(source))
    if block_count != 1:
        raise SystemExit(f"Expected one generated icon block: {target.relative_to(ROOT)}")
    source = re.sub(
        r'<image href="app-icon-v1\.svg" x="72" y="10" width="32" height="32"[^>]*/>',
        '<use href="#cell-blueprint-appicon" x="72" y="10" width="32" height="32"/>',
        source,
    )
    return BLOCK_RE.sub(f"{BEGIN}\n    {symbol}\n    {END}", source, count=1)


def stale_targets(symbol: str) -> list[tuple[Path, str]]:
    stale: list[tuple[Path, str]] = []
    for target in TARGETS:
        expected = expected_document(target, symbol)
        if target.read_text(encoding="utf-8") != expected:
            stale.append((target, expected))
    return stale


def sync() -> list[tuple[Path, str]]:
    stale = stale_targets(build_symbol())
    for target, expected in stale:
        target.write_text(expected, encoding="utf-8")
        print(f"Synced {target.relative_to(ROOT)}", flush=True)
    return stale


def check() -> int:
    stale = stale_targets(build_symbol())
    if not stale:
        print("Generated design assets are synchronized.")
        return 0
    for target, _ in stale:
        print(f"Stale generated design asset: {target.relative_to(ROOT)}")
    print("Run: python3 scripts/sync_design_assets.py")
    return 1


def watch() -> int:
    print(f"Watching {SOURCE.relative_to(ROOT)}", flush=True)
    sync()
    print("Initial design asset sync complete", flush=True)
    last_source = SOURCE.stat().st_mtime_ns
    try:
        while True:
            current_source = SOURCE.stat().st_mtime_ns
            if current_source != last_source:
                sync()
                last_source = current_source
            time.sleep(0.75)
    except KeyboardInterrupt:
        return 0


def main() -> int:
    args = parse_args()
    if args.check:
        return check()
    if args.watch:
        return watch()
    sync()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
