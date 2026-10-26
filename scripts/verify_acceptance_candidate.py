#!/usr/bin/env python3
"""Read-only checks of frozen candidate inputs; never runs tests or builds."""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import stat
import sys
from pathlib import Path, PurePosixPath


SHA256 = re.compile(r"[0-9a-f]{64}\Z")
TEST_NAME = re.compile(r"[^\s\x00-\x1f\x7f]+\Z")
SUMMARY = re.compile(r"(\d+) tests?, (\d+) benchmarks?\Z")
MAX_TEXT_BYTES = 16 * 1024 * 1024
SCOPE = (
    "Only listed file bytes and optional exact test-list membership are checked. "
    "No build, test execution, real CAS, runtime or GUI acceptance is established. "
    "Original QA evidence defines those scopes; unlisted files are not covered."
)


class InvalidInput(ValueError):
    """The supplied evidence is malformed or unsafe to read."""


def clean_path(value: object, label: str, *, absolute: bool) -> Path:
    if not isinstance(value, str) or not value or "\\" in value:
        raise InvalidInput(f"{label}: expected a nonempty POSIX path")
    if any(ord(char) < 32 or ord(char) == 127 for char in value):
        raise InvalidInput(f"{label}: control character in path")
    pure = PurePosixPath(value)
    if pure.is_absolute() != absolute or any(p in ("", ".", "..") for p in value.split("/")[absolute:]):
        raise InvalidInput(f"{label}: path must be normalized and {'absolute' if absolute else 'relative'}")
    return Path(value)


def directory(value: object, label: str) -> Path:
    path = clean_path(value, label, absolute=True)
    resolved = path.resolve(strict=True)
    if resolved != path or not resolved.is_dir():
        raise InvalidInput(f"{label}: expected a real directory without symlink components")
    return resolved


def regular_file(path: Path, label: str) -> Path:
    # Resolve before opening so directories, devices and symlink escapes are rejected.
    resolved = path.resolve(strict=True)
    if not stat.S_ISREG(resolved.stat().st_mode):
        raise InvalidInput(f"{label}: expected a regular file")
    return resolved


def rooted_file(root: Path, value: object, label: str, *, allow_absolute: bool = False) -> Path:
    is_absolute = isinstance(value, str) and value.startswith("/")
    path = clean_path(value, label, absolute=allow_absolute and is_absolute)
    target = path if path.is_absolute() else root / path
    resolved = target.resolve(strict=True)
    if not resolved.is_relative_to(root):
        raise InvalidInput(f"{label}: path escapes root {root}")
    return regular_file(resolved, label)


def text_file(path: Path) -> str:
    path = regular_file(path, str(path))
    with path.open("rb") as handle:
        data = handle.read(MAX_TEXT_BYTES + 1)
    if len(data) > MAX_TEXT_BYTES:
        raise InvalidInput(f"{path}: text input exceeds {MAX_TEXT_BYTES} bytes")
    return data.decode("utf-8")


def unique_object(pairs: list[tuple[str, object]]) -> dict:
    result = {}
    for key, value in pairs:
        if key in result:
            raise InvalidInput(f"duplicate JSON key: {key}")
        result[key] = value
    return result


def reject_constant(value: str) -> None:
    raise InvalidInput(f"invalid JSON constant: {value}")


def load_manifest(path: Path) -> dict:
    data = json.loads(text_file(path), object_pairs_hook=unique_object, parse_constant=reject_constant)
    if not isinstance(data, dict):
        raise InvalidInput("manifest: expected a JSON object")
    # Existing source-frozen manifests have no version; never silently accept a new one.
    if "version" in data and (type(data["version"]) is not int or data["version"] != 1):
        raise InvalidInput("manifest: unsupported version (supported: absent or integer 1)")
    if "schema_version" in data:
        raise InvalidInput("manifest: schema_version is not supported")
    return data


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def hash_group(data: dict, key: str, root: Path, *, allow_absolute: bool = False) -> tuple[int, list[str]]:
    mapping = data.get(key)
    if not isinstance(mapping, dict) or not mapping:
        raise InvalidInput(f"{key}: expected a nonempty path-to-SHA256 object")
    errors = []
    for name, expected in mapping.items():
        if not isinstance(expected, str) or not SHA256.fullmatch(expected):
            raise InvalidInput(f"{key}[{name!r}]: expected lowercase 64-character SHA256")
        target = rooted_file(root, name, f"{key}[{name!r}]", allow_absolute=allow_absolute)
        actual = sha256(target)
        if actual != expected:
            errors.append(f"{key}[{name!r}]: SHA256 mismatch (expected {expected}, actual {actual})")
    return len(mapping), errors


def expected_names(value: object) -> list[str]:
    if not isinstance(value, list) or not value:
        raise InvalidInput("expected_tests: expected a nonempty exact-name array; zero tests cannot verify a list")
    if any(not isinstance(name, str) or not TEST_NAME.fullmatch(name) for name in value):
        raise InvalidInput("expected_tests: each name must be nonempty and contain no whitespace/control characters")
    if len(set(value)) != len(value):
        raise InvalidInput("expected_tests: duplicate exact names are ambiguous; verify each test binary separately")
    return value


def listed_names(text: str) -> list[str]:
    """Parse one binary's libtest --list stdout with exactly one honest summary."""
    names = []
    group_count = 0
    summaries = 0
    for line in text.splitlines():
        if not line:
            continue
        if summaries:
            raise InvalidInput("test list: content after summary; verify each test binary separately")
        if line.endswith(": test") and TEST_NAME.fullmatch(line[:-6]):
            names.append(line[:-6])
            group_count += 1
            continue
        summary = SUMMARY.fullmatch(line)
        if summary:
            count, benchmarks = map(int, summary.groups())
            if benchmarks or count != group_count:
                raise InvalidInput("test list: summary differs from names or includes benchmarks")
            group_count = 0
            summaries += 1
            continue
        raise InvalidInput(f"test list: unrecognized stdout line: {line!r}")
    if group_count or not summaries or not names:
        raise InvalidInput("test list: missing summary or zero tests; no execution result is implied")
    if len(set(names)) != len(names):
        raise InvalidInput("test list: duplicate exact names; verify each test binary separately")
    return names


def verify(data: dict, workspace: Path, artifact_root: Path | None = None,
           test_list: Path | None = None) -> dict:
    claimed = directory(data.get("workspace"), "manifest workspace")
    if claimed != workspace:
        raise InvalidInput(f"workspace mismatch: manifest {claimed}, expected {workspace}")
    counts = {}
    errors = []
    for key in ("sources_sha256", "protected_manifest_toolchain_sha256"):
        count, mismatches = hash_group(data, key, workspace)
        counts[key] = count
        errors.extend(mismatches)
    tool_coverage = "not-listed"
    counts["tool_source_sha256"] = 0
    if "tool_source_sha256" in data:
        count, mismatches = hash_group(data, "tool_source_sha256", workspace)
        counts["tool_source_sha256"] = count
        errors.extend(mismatches)
        tool_coverage = "listed"
    if "artifacts_sha256" in data:
        if artifact_root is None:
            raise InvalidInput("artifacts_sha256 requires an explicit --artifact-root")
        count, mismatches = hash_group(data, "artifacts_sha256", artifact_root, allow_absolute=True)
        counts["artifacts_sha256"] = count
        errors.extend(mismatches)
    elif artifact_root is not None:
        raise InvalidInput("--artifact-root supplied but manifest has no artifacts_sha256")
    complete = None
    test_counts = None
    if "expected_tests" in data:
        expected = expected_names(data["expected_tests"])
        if test_list is None:
            raise InvalidInput("expected_tests requires --test-list with existing libtest --list stdout")
        actual = listed_names(text_file(test_list))
        missing = sorted(set(expected) - set(actual))
        extra = sorted(set(actual) - set(expected))
        complete = not missing and not extra
        test_counts = {"expected": len(expected), "listed": len(actual), "missing": missing, "extra": extra}
        if not complete:
            errors.append("test list does not exactly match expected_tests")
    elif test_list is not None:
        raise InvalidInput("--test-list supplied but manifest has no expected_tests")
    return {"inputsVerified": not errors, "workspace": str(workspace), "checkedFileCounts": counts,
            "toolSourceCoverage": tool_coverage,
            "testListComplete": complete, "testList": test_counts, "errors": errors, "scope": SCOPE}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path, help="existing source-frozen JSON; never captured or rewritten")
    parser.add_argument("--workspace", required=True, help="expected absolute workspace, supplied independently")
    parser.add_argument("--artifact-root", help="explicit absolute root for optional binary hashes")
    parser.add_argument("--test-list", type=Path, help="existing libtest --list stdout; commands are never executed")
    args = parser.parse_args(argv)
    try:
        data = load_manifest(args.manifest)
        workspace = directory(args.workspace, "--workspace")
        artifacts = directory(args.artifact_root, "--artifact-root") if args.artifact_root else None
        result = verify(data, workspace, artifacts, args.test_list)
        code = 0 if result["inputsVerified"] else 1
    except (InvalidInput, OSError, UnicodeError, ValueError, RecursionError) as error:
        result = {"inputsVerified": False, "testListComplete": None, "errors": [str(error)], "scope": SCOPE}
        code = 2
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return code


if __name__ == "__main__":
    sys.exit(main())
