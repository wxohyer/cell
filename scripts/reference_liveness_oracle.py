#!/usr/bin/env python3
"""Independent retained union for explicit fixture graphs; never opens a CAS.

A successful report describes only the supplied declarations. It cannot prove
Session root coverage, reader protection, typed payloads or deletion safety.
"""
from __future__ import annotations

import argparse
from collections import deque
import json
import math
import os
from pathlib import Path
import re
import stat
from typing import Any

HARD_MAX_INPUT_BYTES = 8 * 1024 * 1024
HARD_MAX_NODES = 10_000
HARD_MAX_EDGES = 50_000
HARD_MAX_VISITS = 200_000
MAX_TEXT_BYTES = 4096
ROLE_CAPS = {
    "raw_body": 512 * 1024 * 1024, "catalog": 64 * 1024 * 1024,
    "settings": 256 * 1024, "folders": 8 * 1024 * 1024,
    "resource_archive": 8 * 1024 * 1024, "published_commit": 1024 * 1024,
    "image": 1024 * 1024, "index_node": 1024 * 1024,
    "author_owner": 1024 * 1024, "saved_owner": 1024 * 1024,
    "history_entry": 1024 * 1024, "effect": 1024 * 1024,
    "delta": 64 * 1024 * 1024, "diff": 64 * 1024 * 1024,
    "request": 64 * 1024 * 1024, "history_node": 1024 * 1024,
    "history_root": 1024 * 1024, "terminal_result": 1024 * 1024,
    "state_root": 1024 * 1024, "wal_frame": 1024 * 1024,
    "checkpoint": 1024 * 1024, "publication_plan": 1024 * 1024,
}
REF_FIELDS = ("role", "version", "project", "digest", "length")
STRENGTH = {"shallow": 1, "strong": 2}
MODE_NAME = {1: "shallow", 2: "strong"}


class OracleError(ValueError):
    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code


def _require(condition: bool, code: str, message: str) -> None:
    if not condition:
        raise OracleError(code, message)


def _limit(value: Any, maximum: int, name: str) -> int:
    _require(type(value) is int and 0 < value <= maximum,
             "INVALID_BUDGET", f"{name} must be an integer in 1..{maximum}")
    return value


def _fields(value: Any, expected: set[str], label: str) -> None:
    _require(type(value) is dict and len(value) == len(expected) and set(value) == expected,
             "INVALID_GRAPH", f"{label}: unexpected or missing fields")


def _text(value: Any, label: str) -> None:
    _require(type(value) is str and bool(value), "INVALID_TEXT", f"{label}: nonempty text required")
    _require(len(value) <= MAX_TEXT_BYTES, "TEXT_BUDGET_EXCEEDED", f"{label}: text exceeds limit")
    try:
        size = len(value.encode("utf-8"))
    except UnicodeError as error:
        raise OracleError("INVALID_TEXT", f"{label}: invalid UTF-8 text") from error
    _require(size <= MAX_TEXT_BYTES, "TEXT_BUDGET_EXCEEDED", f"{label}: text exceeds limit")


def _json_size(value: Any, maximum: int) -> None:
    """Count schema-validated, bounded scalars without a full JSON allocation."""
    total = 0
    try:
        for chunk in json.JSONEncoder(ensure_ascii=False, allow_nan=False).iterencode(value):
            total += len(chunk.encode("utf-8"))
            _require(total <= maximum, "INPUT_BUDGET_EXCEEDED", "graph input exceeds byte budget")
    except OracleError:
        raise
    except (ValueError, TypeError, RecursionError, UnicodeError, OverflowError) as error:
        raise OracleError("INVALID_JSON", "graph must be finite, acyclic JSON data") from error


def parse_graph(text: str, *, max_input_bytes: int = HARD_MAX_INPUT_BYTES) -> dict:
    """Parse bounded strict JSON; failures raise OracleError with a stable code."""
    _limit(max_input_bytes, HARD_MAX_INPUT_BYTES, "max_input_bytes")
    _require(type(text) is str, "INVALID_JSON", "graph JSON input must be text")
    # The character check also avoids encoding an obviously oversized string.
    _require(len(text) <= max_input_bytes, "INPUT_BUDGET_EXCEEDED", "graph input exceeds byte budget")
    try:
        _require(len(text.encode("utf-8")) <= max_input_bytes,
                 "INPUT_BUDGET_EXCEEDED", "graph input exceeds byte budget")
    except UnicodeError as error:
        raise OracleError("INVALID_JSON", "invalid UTF-8 text") from error

    def pairs(items: list[tuple[str, Any]]) -> dict:
        result = {}
        for key, value in items:
            _require(key not in result, "DUPLICATE_KEY", f"duplicate JSON key: {key}")
            result[key] = value
        return result

    def constant(value: str) -> None:
        raise OracleError("NONFINITE_NUMBER", f"non-JSON number: {value}")

    def finite_float(value: str) -> float:
        number = float(value)
        _require(math.isfinite(number), "NONFINITE_NUMBER", "JSON number overflows finite float")
        return number

    try:
        graph = json.loads(text, object_pairs_hook=pairs, parse_constant=constant,
                           parse_float=finite_float)
        _require(type(graph) is dict, "INVALID_GRAPH", "graph must be an object")
        return graph
    except OracleError:
        raise
    except (ValueError, RecursionError, UnicodeError, OverflowError) as error:
        raise OracleError("INVALID_JSON", str(error)) from error


def _reference(reference: Any) -> tuple:
    _fields(reference, set(REF_FIELDS), "ObjectRef")
    _require(type(reference["role"]) is str and reference["role"] in ROLE_CAPS,
             "UNKNOWN_ROLE", "ObjectRef role is not registered")
    _require(type(reference["version"]) is int and reference["version"] == 1,
             "UNKNOWN_SCHEMA", "only ObjectRef version 1 is supported")
    _require(type(reference["project"]) is str and re.fullmatch(
        r"project:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}",
        reference["project"]) is not None, "INVALID_PROJECT_ID", "canonical project UUID required")
    _require(type(reference["digest"]) is str and re.fullmatch(r"blob:[0-9a-f]{64}",
             reference["digest"]) is not None, "INVALID_DIGEST", "canonical SHA256 BlobId required")
    length = reference["length"]
    _require(type(length) is int and length > 0, "INVALID_LENGTH", "positive integer length required")
    _require(length <= ROLE_CAPS[reference["role"]], "ROLE_CAP_EXCEEDED", "ObjectRef exceeds role cap")
    return tuple(reference[field] for field in REF_FIELDS)


def _target(target: Any) -> tuple:
    _fields(target, {"ref", "context"}, "target")
    identity = _reference(target["ref"])
    _text(target["context"], "context")
    return identity, target["context"]


def _target_record(key: tuple) -> dict:
    identity, context = key
    return {"ref": dict(zip(REF_FIELDS, identity)), "context": context}


def _boundary() -> dict:
    return {
        "scope": "DECLARED_GRAPH_ORACLE_ONLY", "root_coverage": "BLOCKED",
        "deletion_authorized": False, "cas_validation": "NOT_PERFORMED",
        "coverage_blockers": [
            {"code": "DECLARATIONS_ONLY", "message": "Only explicit fixture nodes and edges are interpreted."},
            {"code": "ROOT_AND_READER_COVERAGE_UNPROVEN", "message":
             "No Session holder enumeration, reader lease or maintenance protocol is verified."},
            {"code": "CAS_AND_PAYLOADS_UNVERIFIED", "message":
             "No CAS bytes, digests, payload semantics or canonical encodings are read or verified."},
        ],
    }


def _empty_report() -> dict:
    return {
        **_boundary(), "oracle_status": "FAIL", "blockers": [], "retained_nodes": [],
        "reason_atoms": [], "physical_retained": [], "weak_commitments": [],
        "counts": {name: 0 for name in (
            "declared_nodes", "declared_edges", "retained_contexts", "retained_identities",
            "physical_objects", "context_bytes", "identity_bytes", "physical_union_bytes",
            "visits", "node_visits", "edges_examined")},
    }


def _clear_union(report: dict) -> None:
    """Keep failure diagnostics without retaining a partial union or its counts."""
    for field in ("retained_nodes", "physical_retained", "reason_atoms", "weak_commitments"):
        report[field] = []
    for field in ("retained_contexts", "retained_identities", "physical_objects",
                  "context_bytes", "identity_bytes", "physical_union_bytes"):
        report["counts"][field] = 0


def compute_retained_union(graph: dict, *, max_nodes: int = HARD_MAX_NODES,
                           max_edges: int = HARD_MAX_EDGES, max_visits: int = 100_000,
                           max_input_bytes: int = HARD_MAX_INPUT_BYTES) -> dict:
    """Compute explicit retained union independently of production traversal.

    Graph declaration errors reject the entire graph, including invalid unreachable
    declarations. Each atomic reason has its own per-context strength; a shallow
    reason cannot borrow another reason's strong traversal. Queue processing and
    reason propagation consume a hard-capped work budget. No files are accessed.
    """
    report = _empty_report()
    counts = report["counts"]
    try:
        _limit(max_nodes, HARD_MAX_NODES, "max_nodes")
        _limit(max_edges, HARD_MAX_EDGES, "max_edges")
        _limit(max_visits, HARD_MAX_VISITS, "max_visits")
        _limit(max_input_bytes, HARD_MAX_INPUT_BYTES, "max_input_bytes")
        _fields(graph, {"schema_version", "nodes", "roots"}, "graph")
        _require(type(graph["schema_version"]) is int and graph["schema_version"] == 1,
                 "UNKNOWN_SCHEMA", "only graph schema_version 1 is supported")
        nodes, roots = graph["nodes"], graph["roots"]
        _require(type(nodes) is list and type(roots) is list,
                 "INVALID_GRAPH", "nodes and roots must be arrays")
        _require(len(nodes) <= max_nodes, "NODE_BUDGET_EXCEEDED", "too many declared nodes")
        _require(len(roots) <= max_edges, "EDGE_BUDGET_EXCEEDED", "too many roots")
        edge_count = len(roots)
        for node in nodes:
            _fields(node, {"ref", "context", "edges"}, "node")
            _require(type(node["edges"]) is list, "INVALID_GRAPH", "node.edges must be an array")
            edge_count += len(node["edges"])
            _require(edge_count <= max_edges, "EDGE_BUDGET_EXCEEDED", "too many roots and edges")
        counts.update(declared_nodes=len(nodes), declared_edges=edge_count)
        physical_lengths = {}

        def bind(target: Any) -> tuple:
            key = _target(target)
            reference = target["ref"]
            physical = reference["project"], reference["digest"]
            previous = physical_lengths.get(physical)
            _require(previous is None or previous == reference["length"],
                     "LENGTH_CONFLICT", "one (project,digest) has conflicting lengths")
            physical_lengths[physical] = reference["length"]
            return key

        node_map = {}
        for index, node in enumerate(nodes):
            key = bind({"ref": node["ref"], "context": node["context"]})
            _require(key not in node_map, "DUPLICATE_NODE", "duplicate complete identity and context")
            node_map[key] = (index, node)
        atoms = {}
        edges = {}
        root_ids = []

        def declaration(item: Any, atom_id: str, source: dict, *, root: bool = False) -> tuple:
            _fields(item, {"target", "strength", "reason", "verification_dependency"}, "root/edge")
            key = bind(item["target"])
            strength = item["strength"]
            _require(type(strength) is str and strength in (*STRENGTH, "weak_commitment"),
                     "INVALID_STRENGTH", "unknown edge strength")
            _require(not root or strength in STRENGTH,
                     "INVALID_STRENGTH", "roots must be strong or shallow")
            _text(item["reason"], "reason")
            required = item["verification_dependency"]
            _require(type(required) is bool, "INVALID_VERIFICATION_DEPENDENCY", "verification_dependency must be bool")
            _require(not (required and strength == "weak_commitment"),
                     "INVALID_VERIFICATION_DEPENDENCY", "weak commitments cannot require reads")
            if strength != "weak_commitment":
                _require(key in node_map, "MISSING_TARGET", "nonweak target identity/context is not declared")
            atoms[atom_id] = {"atom_id": atom_id, "source": source, "target": _target_record(key),
                              "strength": strength, "reason": item["reason"],
                              "verification_dependency": required}
            return key, strength, required, atom_id

        for index, root in enumerate(roots):
            root_ids.append(declaration(root, f"root:{index}", {"kind": "root", "index": index}, root=True))
        for key, (index, node) in node_map.items():
            edges[key] = [declaration(edge, f"edge:{index}:{edge_index}",
                          {"kind": "edge", "node_index": index, "edge_index": edge_index})
                          for edge_index, edge in enumerate(node["edges"])]
        # Every scalar/container now has an exact schema and bounded text.
        # Stream the normalized JSON size without allocating its full encoding;
        # direct API calls cannot bypass the CLI input ceiling.
        _json_size(graph, max_input_bytes)
        # For each key, retain the highest strength of each finite reason atom.
        # New reasons requeue even when the node was already expanded strongly.
        reasons = {}
        queue = deque()
        used_atoms = set()
        weak_reasons = {}

        def tick() -> None:
            _require(counts["visits"] < max_visits, "VISIT_BUDGET_EXCEEDED", "reason propagation exceeds work budget")
            counts["visits"] += 1

        def admit(key: tuple, mode: int, atom_id: str) -> None:
            tick()
            state = reasons.setdefault(key, {})
            if state.get(atom_id, 0) < mode:
                state[atom_id] = mode
                used_atoms.add(atom_id)
                queue.append((key, mode, atom_id))

        for key, strength, _required, atom_id in root_ids:
            admit(key, STRENGTH[strength], atom_id)
        while queue:
            tick()
            key, mode, source_atom = queue.popleft()
            counts["node_visits"] += 1
            if reasons[key][source_atom] != mode:
                continue  # This queued shallow reason was already upgraded.
            for target, strength, required, edge_atom in edges[key]:
                tick()
                counts["edges_examined"] += 1
                if strength == "weak_commitment":
                    # Recording a commitment reads neither its target nor children.
                    state = weak_reasons.setdefault(edge_atom, {})
                    state[source_atom] = max(mode, state.get(source_atom, 0))
                    used_atoms.add(edge_atom)
                elif mode == 2 or required:
                    target_mode = STRENGTH[strength]
                    admit(target, target_mode, source_atom)
                    admit(target, target_mode, edge_atom)
        identities = set()
        physical = {}
        for key in sorted(reasons):
            identity, context = key
            record = _target_record(key)
            modes = reasons[key]
            record.update(strength=MODE_NAME[max(modes.values())], reasons=[
                {"atom_id": atom_id, "strength": MODE_NAME[modes[atom_id]]} for atom_id in sorted(modes)])
            report["retained_nodes"].append(record)
            identities.add(identity)
            reference = record["ref"]
            physical_key = reference["project"], reference["digest"]
            item = physical.setdefault(physical_key, {"project": reference["project"],
                "digest": reference["digest"], "length": reference["length"], "identities": set()})
            item["identities"].add(identity)
        for physical_key in sorted(physical):
            item = physical[physical_key]
            item["identities"] = [dict(zip(REF_FIELDS, identity)) for identity in sorted(item["identities"])]
            report["physical_retained"].append(item)
        report["reason_atoms"] = [atoms[atom_id] for atom_id in sorted(used_atoms)]
        for atom_id in sorted(weak_reasons):
            item = dict(atoms[atom_id])
            key = _target(item["target"])
            item.update(target_declared=key in node_map, source_reasons=[
                {"atom_id": source_atom, "strength": MODE_NAME[mode]}
                for source_atom, mode in sorted(weak_reasons[atom_id].items())])
            report["weak_commitments"].append(item)
        counts.update(retained_contexts=len(reasons), retained_identities=len(identities),
                      physical_objects=len(physical), context_bytes=sum(key[0][4] for key in reasons),
                      identity_bytes=sum(identity[4] for identity in identities),
                      physical_union_bytes=sum(item["length"] for item in physical.values()))
        report["oracle_status"] = "PASS"
    except (OracleError, ValueError, TypeError, KeyError, RecursionError, UnicodeError, OverflowError) as error:
        report["blockers"].append({"code": getattr(error, "code", "INVALID_GRAPH"), "message": str(error)})
        # A partial union is never exposed as a successful retention result.
        _clear_union(report)
    return report


def _open_directory(path: Path) -> int:
    """Use checked descriptors for every parent, including absolute ancestors."""
    path = Path(os.path.abspath(path))
    flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
    directory = os.open(path.anchor, flags)
    try:
        for component in path.parts[1:]:
            child = os.open(component, flags, dir_fd=directory)
            os.close(directory)
            directory = child
        return directory
    except BaseException:
        os.close(directory)
        raise


def _read_graph(path: Path, maximum: int) -> str:
    directory = _open_directory(path.absolute().parent)
    descriptor = None
    try:
        descriptor = os.open(path.name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory)
        before = os.fstat(descriptor)
        _require(stat.S_ISREG(before.st_mode), "NOT_REGULAR_FILE", "graph input must be a regular file")
        _require(0 <= before.st_size <= maximum, "INPUT_BUDGET_EXCEEDED", "graph input exceeds byte budget")
        remaining, chunks = before.st_size, []
        while remaining:
            chunk = os.read(descriptor, min(64 * 1024, remaining))
            _require(bool(chunk), "FILE_CHANGED", "graph input was truncated")
            chunks.append(chunk)
            remaining -= len(chunk)
        after = os.fstat(descriptor)
        _require((before.st_size, before.st_mtime_ns, before.st_ctime_ns) ==
                 (after.st_size, after.st_mtime_ns, after.st_ctime_ns), "FILE_CHANGED", "graph input changed during read")
        return b"".join(chunks).decode("utf-8")
    finally:
        if descriptor is not None:
            os.close(descriptor)
        os.close(directory)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--graph-json", type=Path, required=True, help="explicit declaration graph; no discovery")
    parser.add_argument("--output", type=Path, help="exclusive new report file")
    parser.add_argument("--max-input-bytes", type=int, default=HARD_MAX_INPUT_BYTES)
    parser.add_argument("--max-nodes", type=int, default=HARD_MAX_NODES)
    parser.add_argument("--max-edges", type=int, default=HARD_MAX_EDGES)
    parser.add_argument("--max-visits", type=int, default=100_000)
    args = parser.parse_args(argv)
    report = _empty_report()
    try:
        # Reject all bad limits before any graph input is opened.
        for value, maximum, name in (
            (args.max_input_bytes, HARD_MAX_INPUT_BYTES, "max_input_bytes"),
            (args.max_nodes, HARD_MAX_NODES, "max_nodes"),
            (args.max_edges, HARD_MAX_EDGES, "max_edges"),
            (args.max_visits, HARD_MAX_VISITS, "max_visits")):
            _limit(value, maximum, name)
        graph = parse_graph(_read_graph(args.graph_json, args.max_input_bytes), max_input_bytes=args.max_input_bytes)
        report = compute_retained_union(graph, max_nodes=args.max_nodes, max_edges=args.max_edges,
                                        max_visits=args.max_visits, max_input_bytes=args.max_input_bytes)
    except (OracleError, OSError, UnicodeError, ValueError) as error:
        report["blockers"].append({"code": getattr(error, "code", "READ_ERROR"), "message": str(error)})
    if args.output is not None:
        directory = None
        try:
            directory = _open_directory(args.output.absolute().parent)
            descriptor = os.open(args.output.name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                                 0o600, dir_fd=directory)
            with os.fdopen(descriptor, "w", encoding="utf-8") as stream:
                json.dump(report, stream, ensure_ascii=False, indent=2, allow_nan=False)
                stream.write("\n")
        except (OSError, ValueError, UnicodeError) as error:
            report["oracle_status"] = "FAIL"
            report["blockers"].append({"code": "OUTPUT_ERROR", "message": str(error)})
            _clear_union(report)
        finally:
            if directory is not None:
                os.close(directory)
    print(json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False))
    return int(report["oracle_status"] != "PASS")


if __name__ == "__main__":
    raise SystemExit(main())
