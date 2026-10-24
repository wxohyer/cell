#!/usr/bin/env python3
"""Validate the P0 reviewed inventory without inferring Rust schemas from text.

The exact runtime schema gate is optional here so source-only documentation checks
can run without a Rust build. P0 completion separately requires --runtime-schema
with the output of the formal ten-Adapter fixture. This script never updates
hashes, rewrites inventories, opens projects, or builds an app.
"""

import argparse
import hashlib
import json
from pathlib import Path
import sys


ROOT = Path(__file__).resolve().parents[1]
def validate(root, runtime_schema=None, runtime_ui_properties=None):
    errors = []
    inventories = {}
    for name in ("operations", "consumers"):
        path = root / "docs/evidence/large-document-p0" / f"{name}.json"
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as error:
            errors.append(f"{path}: {error}")
            continue
        inventories[name] = data
        if data.get("schema_version") != 1:
            errors.append(f"{name}: unsupported inventory schema")
        closure = data.get("source_closure", [])
        paths = [entry["path"] for entry in closure]
        if len(paths) != len(set(paths)):
            errors.append(f"{name}: duplicate source closure path")
        for entry in closure:
            path = root / entry["path"]
            if not path.is_file():
                errors.append(f"{name}: missing reviewed source {entry['path']}")
            elif hashlib.sha256(path.read_bytes()).hexdigest() != entry["sha256"]:
                errors.append(
                    f"{name}: reviewed source changed: {entry['path']}; "
                    "review operation/consumer coverage before updating its fingerprint"
                )

        def walk(value):
            if isinstance(value, dict):
                if "path" in value and "symbol" in value:
                    path = root / value["path"]
                    if value["path"] not in paths:
                        errors.append(f"{name}: evidence outside closure: {value['path']}")
                    if not path.is_file():
                        errors.append(f"{name}: evidence file missing: {value['path']}")
                    elif value["symbol"] not in path.read_text(encoding="utf-8"):
                        errors.append(
                            f"{name}: source anchor missing: "
                            f"{value['path']}::{value['symbol']}"
                        )
                for child in value.values():
                    walk(child)
            elif isinstance(value, list):
                for child in value:
                    walk(child)

        walk(data)
        if data.get("coverage", {}).get("critical_unknown_entrypoints") != []:
            errors.append(f"{name}: unresolved or undeclared critical entrypoint coverage")

    operations = inventories.get("operations", {})
    adapters = operations.get("adapter_operations", {})
    if len(adapters) != operations.get("coverage", {}).get("registered_adapters"):
        errors.append("operations: registered Adapter count differs")
    union = set()
    for adapter, names in adapters.items():
        if names != sorted(set(names)):
            errors.append(f"operations: {adapter} names must be sorted and unique")
        union.update(names)
    groups = operations.get("operation_groups", [])
    ids = [group["id"] for group in groups]
    if len(ids) != len(set(ids)):
        errors.append("operations: duplicate classification group ID")
    classified = []
    required = (
        "category", "command_entry", "representation", "effect_scope",
        "validation_closure", "failure_contract", "next_stage", "evidence",
    )
    for group in groups:
        if any(not group.get(key) for key in required):
            errors.append(f"operations: incomplete classification {group['id']}")
        if group.get("failure_contract") not in operations.get("failure_contracts", {}):
            errors.append(f"operations: unknown failure contract {group['id']}")
        classified.extend(group.get("operations", []))
    if len(classified) != len(set(classified)):
        errors.append("operations: one operation is classified more than once")
    if union != set(classified):
        errors.append(
            "operations: Adapter/classification mismatch; "
            f"unclassified={sorted(union - set(classified))}, "
            f"unregistered={sorted(set(classified) - union)}"
        )
    family_ids = []
    for family in operations.get("property_families", []):
        family_ids.append(family["id"])
        if any(not family.get(key) for key in (
            "operations", "field_selectors", "owning_validator", "impact_closure_class",
            "current_representation", "p1_required", "p2_followup", "evidence",
        )):
            errors.append(f"operations: incomplete property family {family['id']}")
        if set(family.get("operations", [])) - union:
            errors.append(f"operations: property family uses unregistered operation {family['id']}")
    if not family_ids or len(family_ids) != len(set(family_ids)):
        errors.append("operations: absent or duplicate property families")
    commands = operations.get("project_commands", [])
    command_groups = [
        variant for group in operations.get("project_command_groups", [])
        for variant in group["variants"]
    ]
    if len(commands) != len(set(commands)) or sorted(commands) != sorted(command_groups):
        errors.append("operations: ProjectCommand classification mismatch")
    consumers = inventories.get("consumers", {})
    rows = consumers.get("consumers", [])
    if len(rows) != consumers.get("coverage", {}).get("consumer_count"):
        errors.append("consumers: declared count differs")
    if len(rows) != len({row["id"] for row in rows}):
        errors.append("consumers: duplicate boundary ID")
    for row in rows:
        if any(not row.get(key) for key in (
            "category", "platforms", "read_authority", "evidence",
            "new_format_boundary", "validation_closure", "next_stages", "coverage",
        )):
            errors.append(f"consumers: incomplete boundary {row['id']}")
    if runtime_schema is not None:
        try:
            actual = json.loads(runtime_schema.read_text(encoding="utf-8"))
            actual = actual.get("adapter_operations", actual)
            if set(actual) != set(adapters):
                errors.append("runtime: exact registered Adapter set differs")
            for adapter in set(actual) | set(adapters):
                expected = set(adapters.get(adapter, []))
                observed = set(actual.get(adapter, []))
                if expected != observed:
                    errors.append(
                        f"runtime: {adapter}: missing={sorted(expected - observed)}, "
                        f"unregistered={sorted(observed - expected)}"
                    )
        except (OSError, ValueError, TypeError, AttributeError) as error:
            errors.append(f"runtime schema: {error}")
    snapshot = operations.get("ui_registry_snapshot", {})
    by_tag = snapshot.get("by_tag", {})
    field_count = sum(len(row["author_fields"]) + len(row["attribute_fields"])
                      for row in by_tag.values())
    if len(by_tag) != snapshot.get("tag_count") or field_count != snapshot.get("field_count"):
        errors.append("UI registry: absent or inconsistent formal per-tag field snapshot")
    if runtime_ui_properties is not None:
        try:
            actual = json.loads(runtime_ui_properties.read_text(encoding="utf-8"))
            observed = {
                tag: {
                    "author_fields": sorted(row["field"] for row in value.get("author_fields", [])),
                    "attribute_fields": sorted(row["field"] for row in value.get("attributes", [])),
                }
                for tag, value in actual.items()
            }
            canonical = json.dumps(actual, ensure_ascii=False, sort_keys=True,
                                   separators=(",", ":")).encode("utf-8")
            if observed != by_tag:
                errors.append("runtime UI registry: exact per-tag field set differs")
            if hashlib.sha256(canonical).hexdigest() != snapshot.get("canonical_contract_sha256"):
                errors.append("runtime UI registry: full formal property contracts changed")
        except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
            errors.append(f"runtime UI registry: {error}")
    return errors, len(adapters), len(union), len(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime-schema", type=Path,
                        help="formal Adapter fixture JSON, never a text-derived approximation")
    parser.add_argument("--runtime-ui-properties", type=Path,
                        help="formal author_registry allowed_properties export JSON")
    args = parser.parse_args()
    errors, adapters, operations, consumers = validate(
        ROOT, args.runtime_schema, args.runtime_ui_properties)
    if errors:
        for error in errors:
            print(f"ERROR: {error}", file=sys.stderr)
        return 1
    gate = "runtime exact set checked" if args.runtime_schema else "runtime exact set NOT checked"
    ui_gate = ("formal UI fields/contracts checked" if args.runtime_ui_properties
               else "runtime UI registry NOT checked")
    print(f"P0 inventory: {adapters} Adapters, {operations} unique operations, "
          f"{consumers} consumer boundaries; source fingerprints/anchors/classification OK; "
          f"{gate}; {ui_gate}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
