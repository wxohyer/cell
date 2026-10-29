#!/usr/bin/env python3
"""P5-A preparation: source inventory and explicit Native CAS byte probes.

This is not a retention walker. No discovered reference is followed, no directory
is inventoried, and root coverage can never become complete in this tool.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import stat
from typing import Any

DEFAULT_REGISTRY = Path("scripts/data/reference-liveness-inventory.json")
MAX_INPUT_BYTES = 8 * 1024 * 1024
MAX_SOURCE_BYTES = 4 * 1024 * 1024
ROLE_VARIANTS = (
    "RawBody", "Catalog", "Settings", "Folders", "ResourceArchive",
    "PublishedCommit", "Image", "IndexNode", "AuthorOwner", "SavedOwner",
    "HistoryEntry", "Effect", "Delta", "Diff", "Request", "HistoryNode",
    "HistoryRoot", "TerminalResult", "StateRoot", "WalFrame", "Checkpoint",
    "PublicationPlan",
)
HOLDER_IDS = (
    "disk_roots", "runtime", "pending", "projection", "flush", "save", "unknown",
    "creation", "import", "saved_history_archive", "pins", "resident_lease",
    "external_readers", "old_report", "future_roots", "exact_saved_read_jobs",
)


def snake_case(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


ROLE_CAPS = {snake_case(role): 1024 * 1024 for role in ROLE_VARIANTS}
ROLE_CAPS.update(raw_body=512 * 1024 * 1024, settings=256 * 1024,
                 folders=8 * 1024 * 1024, resource_archive=8 * 1024 * 1024)
ROLE_CAPS.update({role: 64 * 1024 * 1024 for role in ("delta", "diff", "catalog", "request")})


class InventoryError(ValueError):
    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code


def loads_strict(text: str) -> Any:
    """Reject duplicate keys and non-JSON numbers at every nesting level."""
    def pairs(items: list[tuple[str, Any]]) -> dict:
        result = {}
        for key, value in items:
            if key in result:
                raise InventoryError("DUPLICATE_KEY", f"duplicate JSON key: {key}")
            result[key] = value
        return result

    def constant(value: str) -> None:
        raise InventoryError("NONFINITE_NUMBER", f"non-JSON number: {value}")

    def finite_float(value: str) -> float:
        number = float(value)
        _require(math.isfinite(number), "NONFINITE_NUMBER", "JSON number overflows finite float")
        return number

    try:
        _require(type(text) is str, "INVALID_JSON", "JSON input must be text")
        return json.loads(text, object_pairs_hook=pairs, parse_constant=constant,
                          parse_float=finite_float)
    except InventoryError:
        raise
    except (ValueError, RecursionError, UnicodeError) as error:
        raise InventoryError("INVALID_JSON", str(error)) from error


def _require(condition: bool, code: str, message: str) -> None:
    if not condition:
        raise InventoryError(code, message)


def _positive(value: Any, code: str, message: str) -> int:
    _require(type(value) is int and value > 0, code, message)
    return value


def _record(value: Any, fields: set[str], label: str) -> None:
    _require(type(value) is dict and set(value) == fields,
             "INVALID_REGISTRY", f"{label}: unexpected or missing fields")


def _strings(value: Any, label: str) -> None:
    _require(type(value) is list and bool(value) and
             all(type(item) is str and bool(item) for item in value),
             "INVALID_REGISTRY", f"{label}: nonempty string array required")


def _text(value: Any, label: str) -> None:
    _require(type(value) is str and bool(value), "INVALID_REGISTRY", f"{label}: text required")


def _blocker(error: Exception) -> dict:
    return {"code": getattr(error, "code", "READ_ERROR"), "message": str(error)}


def _boundary() -> dict:
    return {"root_coverage": "BLOCKED", "deletion_authorized": False,
            "coverage_blockers": [
                {"code": "ROOT_COVERAGE_UNPROVEN", "message":
                 "No Session root/flight/pending enumeration or reader/maintenance protocol is implemented."},
                {"code": "NOT_A_TYPED_WALKER", "message":
                 "Static registration and explicit byte probes do not compute a retained closure."},
            ]}


def _open_directory_no_symlinks(path: Path) -> int:
    """Walk from / using dir_fd; never resolve a symlink before checking it."""
    path = Path(os.path.abspath(path))
    flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
    fd = os.open(path.anchor, flags)
    try:
        for component in path.parts[1:]:
            child = os.open(component, flags, dir_fd=fd)
            os.close(fd)
            fd = child
        return fd
    except BaseException:
        os.close(fd)
        raise


def _read_relative(root_fd: int, relative: str, maximum: int,
                   expected: int | None = None) -> bytes:
    """Admit metadata before reading; reject symlinks and changing files."""
    _require(type(relative) is str, "INVALID_PATH", "relative path must be text")
    parts = relative.split("/")
    _require(all(part not in ("", ".", "..") for part in parts),
             "INVALID_PATH", "only explicit relative paths are accepted")
    directory = os.dup(root_fd)
    file_fd = None
    try:
        for component in parts[:-1]:
            child = os.open(component, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW,
                            dir_fd=directory)
            os.close(directory)
            directory = child
        file_fd = os.open(parts[-1], os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK,
                          dir_fd=directory)
        before = os.fstat(file_fd)
        _require(stat.S_ISREG(before.st_mode), "NOT_REGULAR_FILE", relative)
        _require(0 <= before.st_size <= maximum, "READ_BUDGET_EXCEEDED", relative)
        if expected is not None:
            _require(before.st_size == expected, "LENGTH_MISMATCH", relative)
        remaining = before.st_size
        chunks = []
        while remaining:
            chunk = os.read(file_fd, min(64 * 1024, remaining))
            _require(bool(chunk), "FILE_CHANGED", f"file truncated: {relative}")
            chunks.append(chunk)
            remaining -= len(chunk)
        after = os.fstat(file_fd)
        _require((before.st_size, before.st_mtime_ns, before.st_ctime_ns) ==
                 (after.st_size, after.st_mtime_ns, after.st_ctime_ns),
                 "FILE_CHANGED", relative)
        return b"".join(chunks)
    finally:
        if file_fd is not None:
            os.close(file_fd)
        os.close(directory)


def _read_input(path: Path, maximum: int = MAX_INPUT_BYTES) -> bytes:
    parent = _open_directory_no_symlinks(path.absolute().parent)
    try:
        return _read_relative(parent, path.name, maximum)
    finally:
        os.close(parent)


def check_inventory(repo_root: Path, registry_path: Path | None = None) -> dict:
    """Check explicit registration against exact reviewed source, without tests."""
    report = {**_boundary(), "inventory_status": "FAIL", "blockers": [],
              "sources": [], "role_count": 0, "typed_role_count": 0}
    root_fd = None
    try:
        repo_root = Path(repo_root)
        root_fd = _open_directory_no_symlinks(repo_root)
        registry_path = Path(registry_path) if registry_path is not None else repo_root / DEFAULT_REGISTRY
        registry_bytes = _read_input(registry_path)
        registry = loads_strict(registry_bytes.decode("utf-8"))
        _record(registry, {"inventory_version", "purpose", "reviewed_commit", "root_coverage",
                           "deletion_authorized", "binding_policy", "source_bindings", "roles",
                           "root_holders"}, "registry")
        _require(type(registry["inventory_version"]) is int and registry["inventory_version"] == 1,
                 "UNKNOWN_INVENTORY_VERSION", "unsupported preparation registry")
        for field in ("purpose", "reviewed_commit", "binding_policy"):
            _text(registry[field], field)
        _require(registry.get("root_coverage") == "BLOCKED" and
                 registry.get("deletion_authorized") is False,
                 "BOUNDARY_CHANGED", "registry cannot authorize complete roots or deletion")
        sources = registry["source_bindings"]
        _require(type(sources) is list and bool(sources), "INVALID_REGISTRY", "source bindings required")
        source_text = {}
        for binding in sources:
            _record(binding, {"id", "path", "sha256", "anchors"}, "source binding")
            for field in ("id", "path", "sha256"):
                _text(binding[field], field)
            _strings(binding["anchors"], "anchors")
            _require(re.fullmatch(r"[0-9a-f]{64}", binding["sha256"]) is not None,
                     "INVALID_REGISTRY", "source SHA256 must be canonical hex")
            relative = binding["path"]
            _require(relative not in source_text, "DUPLICATE_SOURCE", relative)
            data = _read_relative(root_fd, relative, MAX_SOURCE_BYTES)
            actual = hashlib.sha256(data).hexdigest()
            _require(actual == binding["sha256"], "SOURCE_REVIEW_REQUIRED",
                     f"source changed; manually review shapes, roles and contexts: {relative}")
            text = data.decode("utf-8")
            for anchor in binding["anchors"]:
                _require(anchor in text, "SOURCE_SHAPE_CHANGED", f"{relative}: {anchor}")
            source_text[relative] = text
            report["sources"].append({"path": relative, "sha256": actual})
        schema = source_text["project/src/reference_format/schema.rs"]
        match = re.search(r"pub\(crate\) enum Role\s*\{([^{}]+)\}", schema)
        _require(match is not None, "ROLE_SHAPE_CHANGED", "Role declaration requires manual review")
        variants = tuple(part.strip() for part in match.group(1).split(",") if part.strip())
        _require(variants == ROLE_VARIANTS, "UNKNOWN_ROLE", "reviewed 22 Role declaration changed")
        roles = registry["roles"]
        _require(type(roles) is list and len(roles) == 22, "ROLE_REGISTRY_MISMATCH", "22 registrations required")
        for role in roles:
            _record(role, {"role", "rust_variant", "typed", "cap_bytes", "payload",
                           "edge_contexts", "evidence"}, "role")
            for field in ("role", "rust_variant", "payload"):
                _text(role[field], field)
            _require(type(role["typed"]) is bool, "INVALID_REGISTRY", "typed must be bool")
            _positive(role["cap_bytes"], "INVALID_REGISTRY", "cap_bytes must be positive int")
            _strings(role["edge_contexts"], "edge_contexts")
            _strings(role["evidence"], "role evidence")
        _require(tuple(row["rust_variant"] for row in roles) == ROLE_VARIANTS,
                 "ROLE_REGISTRY_MISMATCH", "role registration/order differs")
        evidence_ids = {binding["id"] for binding in sources}
        _require(len(evidence_ids) == len(sources), "DUPLICATE_EVIDENCE", "source ids must be unique")
        for role in roles:
            name = snake_case(role["rust_variant"])
            _require(role["role"] == name and role["typed"] is (name != "raw_body") and
                     role["cap_bytes"] == ROLE_CAPS[name] and bool(role["edge_contexts"]),
                     "ROLE_REGISTRY_MISMATCH", name)
            _require(bool(role["evidence"]) and set(role["evidence"]) <= evidence_ids,
                     "UNKNOWN_EVIDENCE", name)
        holders = registry["root_holders"]
        _require(type(holders) is list and len(holders) == len(HOLDER_IDS),
                 "INCOMPLETE_HOLDER_REGISTRY", "known holders and explicit gaps required")
        holder_ids = set()
        for holder in holders:
            _record(holder, {"id", "owner", "states", "generation", "acquisition", "handoff",
                             "storage", "future_cas_reads", "coverage", "blockers", "evidence"}, "holder")
            for field in ("id", "owner", "generation", "acquisition", "handoff", "storage",
                          "future_cas_reads", "coverage"):
                _text(holder[field], f"holder.{field}")
            for field in ("states", "blockers", "evidence"):
                _strings(holder[field], f"holder.{field}")
            _require(holder["id"] not in holder_ids, "DUPLICATE_HOLDER", holder["id"])
            holder_ids.add(holder["id"])
            for field in ("owner", "states", "generation", "acquisition", "handoff", "storage",
                          "future_cas_reads", "coverage", "blockers", "evidence"):
                _require(bool(holder[field]), "INCOMPLETE_HOLDER_REGISTRY", f"{holder['id']}.{field}")
            _require(holder["coverage"] in ("DOCUMENTED_ONLY", "BLOCKED", "UNKNOWN"),
                     "BOUNDARY_CHANGED", holder["id"])
            _require(set(holder["evidence"]) <= evidence_ids, "UNKNOWN_EVIDENCE", holder["id"])
        _require(holder_ids == set(HOLDER_IDS), "INCOMPLETE_HOLDER_REGISTRY",
                 "known holder inventory changed; manual review required")
        report.update(inventory_status="PASS", role_count=22, typed_role_count=21,
                      root_holders=holders, roles=roles,
                      binding_policy=registry["binding_policy"],
                      registry_sha256=hashlib.sha256(registry_bytes).hexdigest())
    except (InventoryError, OSError, UnicodeError, KeyError, TypeError, ValueError) as error:
        report["blockers"].append(_blocker(error))
    finally:
        if root_fd is not None:
            os.close(root_fd)
    return report


def _validate_ref(reference: Any) -> None:
    _require(isinstance(reference, dict) and set(reference) ==
             {"role", "version", "project", "digest", "length"},
             "INVALID_OBJECT_REF", "ObjectRef requires exactly five fields")
    _require(type(reference["role"]) is str and reference["role"] in ROLE_CAPS,
             "UNKNOWN_ROLE", "unregistered ObjectRef role")
    _require(type(reference["version"]) is int and reference["version"] == 1,
             "UNKNOWN_SCHEMA", "only current ObjectRef version 1 is registered")
    _require(isinstance(reference["project"], str) and re.fullmatch(
        r"project:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", reference["project"]) is not None,
        "INVALID_PROJECT_ID", "expected canonical project UUID")
    _require(isinstance(reference["digest"], str) and re.fullmatch(r"blob:[0-9a-f]{64}", reference["digest"]) is not None,
             "INVALID_DIGEST", "expected canonical SHA256 BlobId")
    _positive(reference["length"], "INVALID_LENGTH", "length must be a positive integer")
    _require(reference["length"] <= ROLE_CAPS[reference["role"]],
             "ROLE_CAP_EXCEEDED", "ObjectRef exceeds registered role cap")


def probe_references(project_root: Path, references: list[dict], *, max_objects: int = 1024,
                     max_object_bytes: int = 64 * 1024 * 1024,
                     max_total_bytes: int = 128 * 1024 * 1024) -> dict:
    """Read only supplied ObjectRefs, never their children; all errors fail closed.

    Total admission counts every requested read, including repeated identities.
    No path/envelope/RawBody inspection derives additional references.
    """
    report = {**_boundary(), "probe_status": "FAIL", "objects": [], "blockers": [],
              "backend": "NATIVE_FILES_ONLY", "payload_semantics": "NOT_VALIDATED",
              "canonical_encoding": "NOT_VALIDATED", "bytes_verified": 0}
    root_fd = None
    try:
        for value, name in ((max_objects, "max_objects"), (max_object_bytes, "max_object_bytes"),
                            (max_total_bytes, "max_total_bytes")):
            _positive(value, "INVALID_BUDGET", name)
        _require(isinstance(references, list) and bool(references), "EMPTY_REFERENCES", "explicit references required")
        _require(len(references) <= max_objects, "OBJECT_BUDGET_EXCEEDED", "too many explicit references")
        identities = {}
        total = 0
        for reference in references:
            _validate_ref(reference)
            digest = reference["digest"]
            _require(digest not in identities or identities[digest] == reference,
                     "IDENTITY_CONFLICT", "one digest has conflicting complete identities")
            identities[digest] = reference
            _require(reference["project"] == references[0]["project"],
                     "PROJECT_CONFLICT", "one probe must bind one project")
            total += reference["length"]
            _require(reference["length"] <= max_object_bytes and total <= max_total_bytes,
                     "READ_BUDGET_EXCEEDED", "object/total read budget refused before opening CAS")
        root_fd = _open_directory_no_symlinks(Path(project_root))
        for reference in references:
            digest_hex = reference["digest"][5:]
            relative = f".cell/objects/{digest_hex[:2]}/{digest_hex}"
            data = _read_relative(root_fd, relative, max_object_bytes, reference["length"])
            _require(hashlib.sha256(data).hexdigest() == digest_hex, "DIGEST_MISMATCH", relative)
            typed = reference["role"] != "raw_body"
            if typed:
                envelope = loads_strict(data.decode("utf-8"))
                _require(isinstance(envelope, dict) and set(envelope) == {"role", "version", "project", "payload"},
                         "INVALID_ENVELOPE", relative)
                _require(type(envelope["version"]) is int and all(
                    envelope[key] == reference[key] for key in ("role", "version", "project")),
                    "ENVELOPE_IDENTITY_MISMATCH", relative)
            report["objects"].append({"identity": dict(reference), "path": relative,
                                      "bytes_verified": True, "envelope_verified": typed})
            report["bytes_verified"] += len(data)
        report["probe_status"] = "PASS"
    except (InventoryError, OSError, UnicodeError, KeyError, TypeError, ValueError) as error:
        report["blockers"].append(_blocker(error))
    finally:
        if root_fd is not None:
            os.close(root_fd)
    return report


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo-root", type=Path, default=Path(__file__).absolute().parent.parent)
    parser.add_argument("--registry", type=Path)
    parser.add_argument("--project-root", type=Path)
    parser.add_argument("--refs-json", type=Path, help="explicit ObjectRef array; no discovery")
    parser.add_argument("--max-objects", type=int, default=1024)
    parser.add_argument("--max-object-bytes", type=int, default=64 * 1024 * 1024)
    parser.add_argument("--max-total-bytes", type=int, default=128 * 1024 * 1024)
    parser.add_argument("--output", type=Path, help="report file; must be outside probed project")
    args = parser.parse_args(argv)
    report = {**_boundary(), "inventory_status": "FAIL", "cas_probe_status": "NOT_REQUESTED", "blockers": []}
    try:
        inventory = check_inventory(args.repo_root, args.registry)
        report.update(inventory=inventory, inventory_status=inventory["inventory_status"])
        report["blockers"].extend(inventory["blockers"])
        _require((args.project_root is None) == (args.refs_json is None),
                 "PROBE_ARGUMENTS", "--project-root and --refs-json must be supplied together")
        if args.project_root is not None:
            report["cas_probe_status"] = "FAIL"
            references = loads_strict(_read_input(args.refs_json).decode("utf-8"))
            probe = probe_references(args.project_root, references, max_objects=args.max_objects,
                                     max_object_bytes=args.max_object_bytes, max_total_bytes=args.max_total_bytes)
            report.update(probe=probe, cas_probe_status=probe["probe_status"])
            report["blockers"].extend(probe["blockers"])
        if args.output is not None and args.project_root is not None:
            _require(not args.output.resolve().is_relative_to(args.project_root.resolve()),
                     "OUTPUT_INSIDE_PROJECT", "report output must not modify probed project")
    except (InventoryError, OSError, UnicodeError, ValueError) as error:
        report["blockers"].append(_blocker(error))
    output = json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False) + "\n"
    if args.output is not None and not any(b["code"] == "OUTPUT_INSIDE_PROJECT" for b in report["blockers"]):
        directory = None
        try:
            # Exclusive creation through checked parents cannot follow an output symlink.
            directory = _open_directory_no_symlinks(args.output.absolute().parent)
            fd = os.open(args.output.name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                         0o600, dir_fd=directory)
            with os.fdopen(fd, "w", encoding="utf-8") as stream:
                stream.write(output)
        except OSError as error:
            report["blockers"].append(_blocker(error))
            output = json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False) + "\n"
        finally:
            if directory is not None:
                os.close(directory)
    print(output, end="")
    return int(bool(report["blockers"]))


if __name__ == "__main__":
    raise SystemExit(main())
