#!/usr/bin/env python3
"""Verify historical E4/E3 reports or an E5b Native/Chrome App pair, fail closed."""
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


def legacy_main():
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


# Frozen E3 Identity release, retained in the E4 evidence. A coordinated drift in
# two reports must not silently define a new plan or a new metering policy.
PAIR_IDENTITY = {
    "archive_sha256": "sha256:05451171a48fc64095d433e3b245f7afd50e0b3bf5092604eb9e29c8c9a9d130",
    "certificate_binding": "sha256:ab69ab9d19a3bf1f7d0aec28d8c6cd06050959002119cb76fd3fa8af81f048e3",
    "module_digest": "sha256:3a59d85f9a3529b0424a8e4c2f6459a5a36f93ac4fb8cfd1c99612a229e10575",
    "package_digest": "sha256:04b6a693e7476135b389b9eaf0e20850cb89a9957921038b4ee06e321456110b",
    "profile": "cell.sync-number.v1",
    "oracle": "independent Rust finite identity / canonical zero; compare complete f64 IEEE754 bits",
    "work_unit": "one synchronous numeric call",
    "work_units": 1,
}
PAIR_BUDGET = {"initialization_units": 512_000_000, "gas": 1_000_000, "output_bytes": 8192}
PAIR_TIMINGS = ("instantiate_ms", "execution_ms", "total_ms", "advance_ms")
PAIR_STATS = {
    "fresh": {"created": 6, "reused": 0, "discarded": 6, "completed": 6, "idle": 0},
    "reuse": {"created": 1, "reused": 5, "discarded": 0, "completed": 6, "idle": 1},
}


def canonical_uuid(value):
    e3.require(isinstance(value, str), "missing UUID")
    e3.require(str(uuid.UUID(value)) == value and uuid.UUID(value).int != 0, "noncanonical/nil UUID")


def canonical_typed_uuid(value, prefix):
    e3.require(isinstance(value, str) and value.startswith(prefix + ":"), f"missing/wrong {prefix} ID prefix")
    canonical_uuid(value[len(prefix) + 1:])


def exact_json(actual, expected, description):
    # Python equality alone accepts True == 1 and 1.0 == 1 in ledgers/metadata.
    e3.require(type(actual) is type(expected), f"invalid {description} type")
    if isinstance(expected, dict):
        e3.require(actual.keys() == expected.keys(), f"missing/extra {description} fields")
        for key, value in expected.items():
            exact_json(actual[key], value, f"{description}.{key}")
    else:
        e3.require(actual == expected, f"wrong {description}")


def pair_rows(report, platform):
    require = e3.require
    require(isinstance(report, dict), "App report must be an object")
    exact_json(report.get("schema_version"), 1, "schema version")
    require(report.get("schema_id") == "cell.app_sync_reuse_compare", "wrong App schema")
    require(report.get("stage") == "M6E4-candidate-unmeasured", "wrong App stage")
    require(report.get("cost_plan") == "M6E5b-app-pair-v1", "wrong App pair plan")
    require(report.get("platform") == platform and report.get("passed") is True, "wrong platform/failed App pair")
    exact_json(report.get("identity"), PAIR_IDENTITY, "frozen release identity")
    exact_json(report.get("warmup"), 1, "warmup")
    exact_json(report.get("samples_per_mode"), 5, "samples")
    exact_json(report.get("advance_wall_ms"), 2 if platform == "Native" else 4, "advance wall")
    exact_json(report.get("instruction_budget"), 8192, "instruction budget")
    exact_json(report.get("poll_interval"), 256, "poll interval")
    require(report.get("epoch_anchor") == "once-per-driver-epoch", "missing/changed epoch anchor")
    exact_json(report.get("budget_initial"), PAIR_BUDGET, "initial budget")
    source = report.get("source")
    require(isinstance(source, dict) and set(source) == {"project", "asset", "revision"}, "incomplete formal Project source")
    for value in source.values():
        canonical_uuid(value)
    # db::AssetId and blueprint VariableId preserve their type prefix in JSON;
    # LibraryPackageSource above intentionally serializes raw CellId values.
    canonical_typed_uuid(report.get("root_asset"), "asset")
    canonical_typed_uuid(report.get("input_variable"), "bpvariable")
    if platform == "Browser":
        ua = report.get("user_agent")
        require(isinstance(ua, str) and len(ua) <= 4096 and re.search(r"\b(?:HeadlessChrome|Chrome)/[0-9]+\.", ua), "actual Chrome identity absent")
        require(isinstance(report.get("native_report_sha256"), str) and re.fullmatch(r"[0-9a-f]{64}", report["native_report_sha256"]), "missing Native report binding")
    values = report.get("rows")
    require(isinstance(values, list) and len(values) == 12, "missing/extra App pair raw samples")
    seen = {}
    for position, row in enumerate(values):
        require(isinstance(row, dict), "App pair row must be an object")
        index = position // 2
        modes = ("fresh", "reuse") if index % 2 == 0 else ("reuse", "fresh")
        mode = modes[position % 2]
        exact_json(row.get("index"), index, "sample index/order")
        require(row.get("mode") == mode, "App pair alternating order changed")
        require(row.get("passed") is True and row.get("warmup") is (index == 0), "failed/mislabelled App pair sample")
        require("error" not in row, "successful sample contains error")
        expected = struct.pack(">d", index + 0.125).hex()
        for key in ("input_bits", "expected_bits", "actual_bits"):
            require(row.get(key) == expected, f"independent complete f64 oracle differs: {index} {mode} {key}")
        require(row.get("reused") is (mode == "reuse" and index > 0), "actual reuse observation changed")
        exact_json(row.get("instance_id"), 1, "App runtime-local instance lifetime")
        # Each call, including warmup and reused calls, pays the original frozen
        # certificate's inventory fee and the independent Identity instruction fee.
        exact_json(row.get("initialization_units"), 1113, "per-call initialization")
        exact_json(row.get("gas_used"), 2, "per-call gas")
        exact_json(row.get("initialization_remaining"), 512_000_000 - 1113 * (index + 1), "cumulative initialization ledger")
        exact_json(row.get("gas_remaining"), 1_000_000 - 2 * (index + 1), "cumulative gas ledger")
        exact_json(row.get("output_remaining_bytes"), 8192 - 8 * (index + 1), "cumulative output ledger")
        for key in PAIR_TIMINGS:
            value = row.get(key)
            require(type(value) in (int, float) and math.isfinite(value) and value >= 0, f"invalid {platform} {key}")
        seen[index, mode] = row
    exact_json(report.get("instances"), PAIR_STATS, "actual instance statistics")
    return seen


def verify_app_pair(native, browser, native_archive, browser_archive, native_sha256):
    """Validate reported evidence; this cannot authenticate the reporting process."""
    left, right = pair_rows(native, "Native"), pair_rows(browser, "Browser")
    e3.require(browser["native_report_sha256"] == native_sha256, "Browser bound to another Native report")
    for name in ("identity", "source", "root_asset", "input_variable"):
        e3.require(native[name] == browser[name], f"App pair {name} differs")
    e3.require(0 < len(native_archive) <= 16 * 1024 * 1024 + 256 * 1024, "archive exceeds budget/empty")
    e3.require(native_archive == browser_archive, "Native/Browser retained archive bytes differ")
    e3.require("sha256:" + hashlib.sha256(native_archive).hexdigest() == native["identity"]["archive_sha256"], "retained App archive differs from frozen identity")
    for key in left:
        for field in ("input_bits", "expected_bits", "actual_bits", "gas_used", "gas_remaining", "initialization_units", "initialization_remaining", "output_remaining_bytes"):
            e3.require(left[key][field] == right[key][field], f"App pair same-call oracle/ledger differs: {key} {field}")
    def summarize(rows, mode, field):
        samples = sorted(row[field] for (index, arm), row in rows.items() if index > 0 and arm == mode)
        return {"count": 5, "p50": samples[2], "p95": samples[4], "min": samples[0], "max": samples[4], "unit": "ms"}
    return {platform: {mode: {field: summarize(rows, mode, field) for field in PAIR_TIMINGS} for mode in ("fresh", "reuse")} for platform, rows in (("native", left), ("browser", right))}


def strict_object(pairs):
    result = {}
    for key, value in pairs:
        e3.require(key not in result, f"duplicate JSON key: {key}")
        result[key] = value
    return result


def strict_read(path, maximum):
    e3.require(path.stat().st_size <= maximum, "report/archive exceeds budget")
    return path.read_bytes()


def read_pair_report(path):
    raw = strict_read(path, 4 * 1024 * 1024)
    def invalid_constant(value):
        raise ValueError(f"non-finite JSON number: {value}")
    return json.loads(raw, object_pairs_hook=strict_object, parse_constant=invalid_constant), hashlib.sha256(raw).hexdigest()


def pair_main():
    parser = argparse.ArgumentParser(description="Compare a frozen Native/actual-Chrome App pair; no speed multiplier or automatic enable decision")
    for name in ("native", "browser", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args(sys.argv[2:])
    native, native_hash = read_pair_report(args.native)
    browser, browser_hash = read_pair_report(args.browser)
    archives = [strict_read(path.parent / "identity.cellfn", 16 * 1024 * 1024 + 256 * 1024) for path in (args.native, args.browser)]
    summary = verify_app_pair(native, browser, *archives, native_hash)
    receipt = {"schema_id": "cell.app_sync_reuse_pair_receipt", "schema_version": 1, "passed": True,
               "cost_plan": "M6E5b-app-pair-v1", "identity": native["identity"], "source": native["source"],
               "root_asset": native["root_asset"], "input_variable": native["input_variable"],
               "input_report_sha256": {"native": native_hash, "browser": browser_hash},
               "browser_user_agent": browser["user_agent"], "summary": summary,
               "scope": "Five post-warmup samples per mode/platform, backend instantiate/execution/total and VM advance reported separately; no cross-platform multiplier, product benefit, automatic enable or hard realtime claim. Fresh remains default. Epoch policy fields are reported metadata, not independent dynamic proof."}
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(receipt, output, indent=2, allow_nan=False)
        output.write("\n")


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "app-pair":
        pair_main()
    else:
        legacy_main()


if __name__ == "__main__":
    main()
