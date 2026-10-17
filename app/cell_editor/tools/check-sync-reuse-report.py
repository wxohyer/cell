#!/usr/bin/env python3
"""Verify App E4 against both original strict E3 reports; never infer missing success."""
import argparse
import hashlib
import importlib.util
import json
import math
import re
from pathlib import Path
import struct
import sys
import uuid

sys.dont_write_bytecode = True

ROOT = Path(__file__).resolve().parents[3]
spec = importlib.util.spec_from_file_location("e3", ROOT / "blueprint_function_wasm/examples/check_sync_instance_reports.py")
e3 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(e3)


def verify(app, native, browser, archive):
    left, right = e3.rows(native, "Native"), e3.rows(browser, "Browser")
    require = e3.require
    require("Chrome/" in browser.get("user_agent", ""), "actual Chrome identity absent")
    require(app.get("schema_id") == "cell.app_sync_reuse_compare" and app.get("schema_version") == 1, "wrong App schema")
    require(app.get("stage") == "M6E4-candidate-unmeasured" and app.get("platform") == "Native", "wrong App stage/platform")
    require(app.get("identity") == native.get("identity") == browser.get("identity"), "original E3/App certificate or release differs")
    identity = app["identity"]
    require(identity.get("profile") == "cell.sync-number.v1" and identity.get("work_units") == 1, "wrong profile/work unit")
    for key in ("package_digest", "module_digest", "archive_sha256", "certificate_binding"):
        require(isinstance(identity.get(key), str) and re.fullmatch(r"sha256:[0-9a-f]{64}", identity[key]), "exact release identity absent")
    for key in left:
        for field in ("input_bits", "expected_bits", "actual_bits", "gas_used", "gas_remaining", "initialization_units", "initialization_remaining", "output_remaining_bytes"):
            require(left[key].get(field) == right[key].get(field), f"E3 same-call budget/oracle mismatch: {key} {field}")
    require(len(archive) <= 16 * 1024 * 1024 + 256 * 1024, "archive exceeds budget")
    require("sha256:" + hashlib.sha256(archive).hexdigest() == app["identity"]["archive_sha256"], "retained App archive differs")
    require(app.get("warmup") == 1 and app.get("samples_per_mode") == 5, "App plan changed")
    source = app.get("source")
    require(isinstance(source, dict) and all(source.get(key) for key in ("project", "asset", "revision")), "formal Project source absent")
    for key in ("project", "asset", "revision"):
        require(str(uuid.UUID(source[key])) == source[key], "noncanonical Project source identity")
    rows = app.get("rows")
    require(isinstance(rows, list) and len(rows) == 12, "App missing/extra rows")
    seen = {}
    per_mode = {"fresh": [], "reuse": []}
    for position, row in enumerate(rows):
        index, mode = row.get("index"), row.get("mode")
        expected_modes = ("fresh", "reuse") if position // 2 % 2 == 0 else ("reuse", "fresh")
        require(index == position // 2 and mode == expected_modes[position % 2], "App alternating order changed")
        key = index, mode
        require(key not in seen and row.get("passed") is True and row.get("warmup") is (index == 0), "duplicate/failed App sample")
        oracle = struct.pack(">d", index + 0.125).hex()
        require(row.get("input_bits") == row.get("expected_bits") == row.get("actual_bits") == oracle, "App complete f64 oracle differs")
        for name in ("input_bits", "expected_bits", "actual_bits", "gas_used", "initialization_units"):
            require(row.get(name) == left[key].get(name) == right[key].get(name), f"App/backend oracle or per-call charge differs: {key} {name}")
        require(row.get("reused") is (mode == "reuse" and index > 0), "App Fresh/reuse observation differs")
        require(row.get("instance_id") == 1, "App runtime-local instance lifetime changed")
        require(row.get("output_remaining_bytes") == 8192 - 8 * (index + 1), "App output ledger reset/refund")
        per_mode[mode].append(row)
        for name in ("total_ms", "instantiate_ms", "execution_ms", "advance_ms"):
            require(type(row.get(name)) in (int, float) and math.isfinite(row[name]) and row[name] >= 0, "invalid App duration")
        seen[key] = row
    for values in per_mode.values():
        init, gas = 500_000 * 1024, 1_000_000
        for row in values:
            init -= row["initialization_units"]
            gas -= row["gas_used"]
            require(row.get("initialization_remaining") == init and row.get("gas_remaining") == gas, "App cumulative ledger reset/refund")
    require(app.get("instances") == {"fresh": {"created": 6, "reused": 0, "discarded": 6, "completed": 6, "idle": 0}, "reuse": {"created": 1, "reused": 5, "discarded": 0, "completed": 6, "idle": 1}}, "App actual lifetime counts disagree")
    return {mode: e3.summary(seen, mode) for mode in ("fresh", "reuse")}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("app", "native", "browser", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    for path in (args.app, args.native, args.browser):
        e3.require(path.stat().st_size <= 4 * 1024 * 1024, "report exceeds budget")
    app = json.loads(args.app.read_text())
    native, browser = e3.read_report(args.native), e3.read_report(args.browser)
    archive = args.app.parent / "identity.cellfn"
    e3.require(archive.stat().st_size <= 16 * 1024 * 1024 + 256 * 1024, "archive exceeds budget")
    native_archive = args.native.parent / "identity.cellfn"
    e3.require(native_archive.stat().st_size == archive.stat().st_size, "E3/App retained archive size differs")
    e3.require(native_archive.read_bytes() == archive.read_bytes(), "E3/App retained archive bytes differ")
    summary = verify(app, native, browser, archive.read_bytes())
    receipt = {"schema_id": "cell.app_sync_reuse_compare_receipt", "schema_version": 1, "passed": True, "identity": app["identity"], "summary": summary, "input_report_sha256": {name: hashlib.sha256(getattr(args, name).read_bytes()).hexdigest() for name in ("app", "native", "browser")}, "scope": "App same-package correctness/count/semantic-budget comparison only; no automatic enable or platform multiplier"}
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(receipt, output, indent=2)
        output.write("\n")


if __name__ == "__main__":
    main()
