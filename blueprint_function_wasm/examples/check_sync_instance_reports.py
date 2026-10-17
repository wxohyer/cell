#!/usr/bin/env python3
"""Strictly compare new Native/actual-Chrome E3 receipts. Never fabricates guest outputs."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import struct


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_report(path):
    require(path.stat().st_size <= 4 * 1024 * 1024, "report/log exceeds budget")
    text = path.read_text(encoding="utf-8")
    try:
        result = json.loads(text)
    except json.JSONDecodeError:
        candidates = []
        for line in text.splitlines():
            if "M6E3_BROWSER_REPORT=" in line:
                value, _ = json.JSONDecoder().raw_decode(line.split("M6E3_BROWSER_REPORT=", 1)[1])
                candidates.append(value)
        require(len(candidates) == 1, "browser log must contain exactly one E3 report")
        result = candidates[0]
    require(isinstance(result, dict), "report must be a JSON object")
    return result


def rows(report, platform):
    require(report.get("schema_version") == 1 and report.get("stage") == "M6E3-candidate-not-qualified", "wrong report schema/stage")
    require(report.get("platform") == platform and report.get("passed") is True, "wrong platform or failed report")
    require(report.get("warmup") == 1 and report.get("samples_per_mode") == 5, "changed fixed baseline plan")
    require(isinstance(report.get("compile_ms"), (float, int)) and math.isfinite(report["compile_ms"]) and report["compile_ms"] >= 0, "invalid compile measurement")
    values = report.get("rows")
    require(isinstance(values, list) and len(values) == 12, "missing/extra raw samples")
    result = {}
    for row in values:
        index, mode = row.get("index"), row.get("mode")
        require(type(index) is int and 0 <= index < 6 and mode in ("fresh", "reuse"), "invalid sample identity")
        require((index, mode) not in result and row.get("passed") is True and row.get("warmup") is (index == 0), "duplicate/failed/mislabelled sample")
        for key in ("input_bits", "expected_bits", "actual_bits"):
            require(isinstance(row.get(key), str) and re.fullmatch(r"[0-9a-f]{16}", row[key]), "invalid f64 bit record")
        value = struct.unpack(">d", bytes.fromhex(row["input_bits"]))[0]
        require(math.isfinite(value) and value == index + 0.125, "input changed from frozen plan")
        expected = struct.pack(">d", 0.0 if value == 0 else value).hex()
        require(row["expected_bits"] == expected == row["actual_bits"], "independent complete f64 oracle mismatch")
        require(type(row.get("gas_used")) is int and 0 < row["gas_used"] <= 1000, "invalid metering evidence")
        require(type(row.get("initialization_units")) is int and row["initialization_units"] > 0, "missing semantic initialization cost")
        require(row.get("output_remaining_bytes") == 1024 - 8 * (index + 1), "output ledger reset/refund")
        require(row.get("instance_id") == (index + 1 if mode == "fresh" else 1), "instance lifetime mismatch")
        require(row.get("reused") is (mode == "reuse" and index > 0), "fresh/reuse observation mismatch")
        for key in ("total_ms", "instantiate_ms", "execution_ms"):
            require(isinstance(row.get(key), (float, int)) and math.isfinite(row[key]) and row[key] >= 0, "invalid timing sample")
        result[index, mode] = row
    require(report.get("instances") == {"fresh_created": 6, "reuse_created": 1, "reuse_calls": 5}, "actual instance counts disagree")
    return result


def summary(values, mode):
    samples = sorted(row["total_ms"] for (index, name), row in values.items() if index > 0 and name == mode)
    rank = lambda p: samples[math.ceil(len(samples) * p)-1]
    return {"count": len(samples), "p50": rank(.5), "p95": rank(.95), "min": samples[0], "max": samples[-1], "unit": "ms"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native", type=Path)
    parser.add_argument("browser", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    native, browser = read_report(args.native), read_report(args.browser)
    left, right = rows(native, "Native"), rows(browser, "Browser")
    require(native.get("identity") == browser.get("identity"), "package/module/archive/contract-policy binding or oracle identity changed across platforms")
    identity = native["identity"]
    require(identity.get("profile") == "cell.sync-number.v1" and identity.get("work_units") == 1, "wrong profile or work unit")
    for key in ("package_digest", "module_digest", "archive_sha256", "certificate_binding"):
        require(isinstance(identity.get(key), str) and re.fullmatch(r"sha256:[0-9a-f]{64}", identity[key]), "missing exact release identity")
    archive = args.native.parent / "identity.cellfn"
    require(archive.stat().st_size <= 16 * 1024 * 1024 + 256 * 1024, "archive budget exceeded")
    require("sha256:" + hashlib.sha256(archive.read_bytes()).hexdigest() == identity["archive_sha256"], "retained Native release archive differs")
    require(isinstance(browser.get("user_agent"), str) and "Chrome/" in browser["user_agent"], "actual Chrome identity absent")
    for key in left:
        for field in ("input_bits", "expected_bits", "actual_bits", "gas_used", "gas_remaining", "initialization_units", "initialization_remaining", "output_remaining_bytes"):
            require(left[key].get(field) == right[key].get(field), f"same-call oracle/budget mismatch: {key} {field}")
    receipt = {"schema_version": 1, "passed": True, "identity": identity,
               "native_report_sha256": hashlib.sha256(args.native.read_bytes()).hexdigest(),
               "browser_report_sha256": hashlib.sha256(args.browser.read_bytes()).hexdigest(),
               "browser_user_agent": browser["user_agent"],
               "native": {mode: summary(left, mode) for mode in ("fresh", "reuse")},
               "browser": {mode: summary(right, mode) for mode in ("fresh", "reuse")},
               "scope": "same exact new release, complete primitive IEEE754 oracle, actual instance counts and cumulative semantic budgets; no App/VM/RSS or platform speed multiplier claim"}
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(receipt, output, indent=2)
        output.write("\n")


if __name__ == "__main__":
    main()
