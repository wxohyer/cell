#!/usr/bin/env python3
"""Validate repository Markdown structure without third-party dependencies."""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote


ROOT = Path(__file__).resolve().parent.parent
LINK_RE = re.compile(r"]\(([^)]+)\)")
SCHEME_RE = re.compile(r"^[a-z][a-z0-9+.-]*:", re.IGNORECASE)


def markdown_files() -> list[Path]:
    # Check tracked docs and new source docs, not ignored exports or vendored asset READMEs.
    # Their original relative links belong to the upstream package, not this repository.
    result = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.md"],
        cwd=ROOT, check=True, capture_output=True,
    )
    return sorted({ROOT / name.decode("utf-8") for name in result.stdout.split(b"\0")
                   if name and (ROOT / name.decode("utf-8")).is_file()})


def check_package_readmes(errors: list[str]) -> None:
    result = subprocess.run(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    metadata = json.loads(result.stdout)
    for package in metadata["packages"]:
        package_dir = Path(package["manifest_path"]).parent
        readme = package_dir / "README.md"
        if not readme.is_file():
            errors.append(f"missing package README: {readme.relative_to(ROOT)}")


def check_links(files: list[Path], errors: list[str]) -> None:
    for source in files:
        for line_number, line in enumerate(source.read_text(encoding="utf-8").splitlines(), 1):
            for raw_target in LINK_RE.findall(line):
                target = raw_target.strip().removeprefix("<").removesuffix(">")
                target = unquote(target.split("#", 1)[0].split("?", 1)[0])
                if not target or target.startswith("#") or SCHEME_RE.match(target):
                    continue
                resolved = (source.parent / target).resolve()
                if not resolved.exists():
                    relative = source.relative_to(ROOT)
                    errors.append(f"broken link: {relative}:{line_number}: {raw_target}")


def check_locations(files: list[Path], errors: list[str]) -> None:
    for source in files:
        relative = source.relative_to(ROOT)
        if "src" in relative.parts:
            errors.append(f"standalone Markdown under src/: {relative}")


def check_mermaid_fences(files: list[Path], errors: list[str]) -> None:
    """Basic structural check; does not claim to parse Mermaid grammar."""
    for source in files:
        active = None
        body = []
        for number, line in enumerate(source.read_text(encoding="utf-8").splitlines(), 1):
            if line.strip() == "```mermaid" and active is None:
                active = number
                body = []
            elif active is not None and line.strip() == "```":
                if not any(value.strip() for value in body):
                    errors.append(f"empty Mermaid block: {source.relative_to(ROOT)}:{active}")
                active = None
            elif active is not None:
                body.append(line)
        if active is not None:
            errors.append(f"unclosed Mermaid block: {source.relative_to(ROOT)}:{active}")


def check_generated_design_assets(errors: list[str]) -> None:
    result = subprocess.run(
        [sys.executable, "scripts/sync_design_assets.py", "--check"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        errors.extend(line for line in result.stdout.splitlines() if line)


def check_governance_contracts(errors: list[str]) -> None:
    """Enforce slim subsystem AGENTS.md files and on-demand domain contracts (zero token bloat)."""
    top_contract = ROOT / "docs/architecture/architecture-contract.md"
    if not top_contract.is_file():
        errors.append("missing top-level architecture contract: docs/architecture/architecture-contract.md")

    root_agents = ROOT / "AGENTS.md"
    if not root_agents.is_file():
        errors.append("missing root AGENTS.md")
    elif root_agents.stat().st_size > 4500:
        errors.append(
            f"root AGENTS.md exceeds 4500-byte context budget ({root_agents.stat().st_size} bytes)"
        )

    for sub_agents in sorted(ROOT.glob("*/AGENTS.md")):
        if sub_agents.stat().st_size > 3500:
            rel = sub_agents.relative_to(ROOT)
            errors.append(
                f"subsystem AGENTS.md exceeds 3500-byte local budget: {rel} ({sub_agents.stat().st_size} bytes)"
            )

    rules_dir = ROOT / ".agents/rules"
    if rules_dir.is_dir():
        for rule in sorted(rules_dir.glob("*.md")):
            head = "\n".join(rule.read_text(encoding="utf-8").splitlines()[:20])
            if "trigger: model_decision" not in head:
                errors.append(
                    f"domain rule must use 'trigger: model_decision' to avoid always-on token cost: {rule.relative_to(ROOT)}"
                )


def main() -> int:
    errors: list[str] = []
    files = markdown_files()
    check_package_readmes(errors)
    check_links(files, errors)
    check_locations(files, errors)
    check_mermaid_fences(files, errors)
    check_generated_design_assets(errors)
    check_governance_contracts(errors)
    if errors:
        print("Documentation checks failed:")
        for error in errors:
            print(f"- {error}")
        return 1
    print(f"Documentation checks passed ({len(files)} Markdown files).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
