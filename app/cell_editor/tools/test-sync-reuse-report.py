#!/usr/bin/env python3
"""Adversarial checks using retained E4 rows/archive; synthetic metadata is not runtime evidence."""
import base64
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zlib

sys.dont_write_bytecode = True
SCRIPT = Path(__file__).with_name("check-sync-reuse-report.py")
ROOT = SCRIPT.resolve().parents[3]
spec = importlib.util.spec_from_file_location("checker", SCRIPT)
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)
# Original 2146-byte frozen E3 Identity archive, kept inline for portable CLI tests.
# SHA-256 05451171a48fc64095d433e3b245f7afd50e0b3bf5092604eb9e29c8c9a9d130.
ARCHIVE = zlib.decompress(base64.b64decode(
    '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'
))
GENERATED = Path("/Volumes/App/codex/cell/blueprint-function-library/m6/closeout-2026-10-18/e5b-checker")


def encode(value):
    return (json.dumps(value, indent=2, allow_nan=False) + "\n").encode()


def pair():
    # A real previously checked 12-row trace, not rows computed by the checker.
    native = json.loads((ROOT / "docs/evidence/blueprint-app-instance-reuse-e4-2026-10-17/native-r06/component1-app-native.json").read_text())
    native.update(passed=True, cost_plan="M6E5b-app-pair-v1",
                  root_asset="asset:019d0000-0000-7000-8000-000000000001",
                  input_variable="bpvariable:019d0000-0000-7000-8000-000000000002",
                  advance_wall_ms=2, instruction_budget=8192, poll_interval=256,
                  epoch_anchor="once-per-driver-epoch",
                  budget_initial={"initialization_units": 512000000, "gas": 1000000, "output_bytes": 8192})
    browser = copy.deepcopy(native)
    browser.update(platform="Browser", advance_wall_ms=4,
                   user_agent="Mozilla/5.0 Chrome/141.0.0.0 Safari/537.36",
                   native_report_sha256=hashlib.sha256(encode(native)).hexdigest())
    return native, browser


class PairTests(unittest.TestCase):
    def setUp(self):
        self.native, self.browser = pair()
        self.native_hash = hashlib.sha256(encode(self.native)).hexdigest()

    def verify(self, native=None, browser=None, archives=None):
        return checker.verify_app_pair(
            self.native if native is None else native,
            self.browser if browser is None else browser,
            *(archives or (ARCHIVE, ARCHIVE)), self.native_hash)

    def test_retained_trace_and_four_separate_timing_summaries(self):
        result = self.verify()
        self.assertEqual(set(result), {"native", "browser"})
        for platform in result.values():
            for mode in platform.values():
                self.assertEqual(set(mode), {"instantiate_ms", "execution_ms", "total_ms", "advance_ms"})
                self.assertTrue(all(v["count"] == 5 for v in mode.values()))
        samples = sorted(r["advance_ms"] for r in self.native["rows"] if r["mode"] == "fresh" and not r["warmup"])
        self.assertEqual(result["native"]["fresh"]["advance_ms"]["p50"], samples[2])
        self.assertEqual(result["native"]["fresh"]["advance_ms"]["p95"], samples[-1])
        # Exact UA token observed in the actual E5b Chrome r02 report. This
        # synthetic reuse validates tool compatibility, not another runtime run.
        headless = copy.deepcopy(self.browser)
        headless["user_agent"] = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/155.0.0.0 Safari/537.36"
        self.assertEqual(self.verify(browser=headless), result)

    def test_every_required_field_rejects_omission(self):
        fields = ("schema_id", "schema_version", "stage", "platform", "passed", "cost_plan", "identity", "source", "root_asset", "input_variable", "warmup", "samples_per_mode", "advance_wall_ms", "instruction_budget", "poll_interval", "epoch_anchor", "budget_initial", "rows", "instances")
        for arm in ("native", "browser"):
            for key in fields + (("user_agent", "native_report_sha256") if arm == "browser" else ()):
                with self.subTest(arm=arm, key=key):
                    values = copy.deepcopy(getattr(self, arm))
                    del values[key]
                    with self.assertRaises((ValueError, TypeError)):
                        self.verify(**{arm: values})
        for key in self.native["rows"][0]:
            with self.subTest(row_key=key):
                values = copy.deepcopy(self.native)
                del values["rows"][0][key]
                with self.assertRaises((ValueError, TypeError)):
                    self.verify(native=values)

    def test_corrupted_evidence_rejected(self):
        changes = [
            ("passed", False), ("passed", 1), ("schema_version", True),
            ("cost_plan", "M6E5-app-pair-v1"), ("stage", "complete"),
            ("advance_wall_ms", 4), ("instruction_budget", 8193),
            ("poll_interval", 128), ("epoch_anchor", "per-call"),
            ("warmup", 0), ("samples_per_mode", 6),
            ("root_asset", "asset:00000000-0000-0000-0000-000000000000"),
            ("root_asset", "019d0000-0000-7000-8000-000000000001"),
            ("root_asset", "bpvariable:019d0000-0000-7000-8000-000000000001"),
            ("root_asset", "asset:asset:019d0000-0000-7000-8000-000000000001"),
            ("input_variable", "019d0000-0000-7000-8000-000000000002"),
            ("input_variable", "asset:019d0000-0000-7000-8000-000000000002"),
            ("input_variable", "bpvariable:bpvariable:019d0000-0000-7000-8000-000000000002"),
            ("input_variable", "bpvariable:00000000-0000-0000-0000-000000000000"),
            ("input_variable", "bpvariable:019D0000-0000-7000-8000-000000000002"),
            ("input_variable", "not-an-id"), ("platform", "Browser"),
        ]
        for key, value in changes:
            with self.subTest(key=key, value=value):
                mutated = copy.deepcopy(self.native)
                mutated[key] = value
                with self.assertRaises(ValueError):
                    self.verify(native=mutated)
        for field in self.native["identity"]:
            left, right = copy.deepcopy(self.native), copy.deepcopy(self.browser)
            left["identity"][field] = right["identity"][field] = "coordinated drift"
            with self.subTest(identity=field), self.assertRaises(ValueError):
                self.verify(left, right)
        for mutate in (
            lambda n: n["source"].pop("asset"),
            lambda n: n["source"].update(extra="unexpected"),
            lambda n: n["source"].update(project="019d0000-0000-7000-8000-000000000001"),
            lambda n: n["budget_initial"].update(gas=True),
            lambda n: n["instances"]["reuse"].update(created=6, reused=0),
            lambda n: n["instances"]["reuse"].update(created=True),
            lambda n: n["rows"].pop(),
            lambda n: n["rows"].append(copy.deepcopy(n["rows"][0])),
            lambda n: n["rows"].reverse(),
            lambda n: n["rows"].__setitem__(1, copy.deepcopy(n["rows"][0])),
        ):
            left = copy.deepcopy(self.native)
            mutate(left)
            with self.assertRaises(ValueError):
                self.verify(native=left)

    def test_each_row_and_ledger_are_checked_independently(self):
        changes = {"index": True, "mode": "reuse", "passed": False, "warmup": True,
                   "input_bits": "7ff8000000000000", "expected_bits": "4001000000000001",
                   "actual_bits": "4001000000000001", "instance_id": 3,
                   "reused": False, "gas_used": 0, "initialization_units": 0,
                   "gas_remaining": 1000000, "initialization_remaining": 512000000,
                   "output_remaining_bytes": 8192, "error": "Deadline"}
        # index 2 / reuse is a genuine reused formal row. A successful final row
        # cannot hide a failed/missing earlier sample or a reset ledger.
        for field, value in changes.items():
            for position in (5, 11):
                with self.subTest(field=field, position=position):
                    left = copy.deepcopy(self.native)
                    if field == "mode":
                        value = "fresh" if left["rows"][position]["mode"] == "reuse" else "reuse"
                    left["rows"][position][field] = value
                    if field == "reused":
                        left["rows"][position][field] = not self.native["rows"][position][field]
                    with self.assertRaises(ValueError):
                        self.verify(native=left)
        for field in ("gas_used", "initialization_units"):
            left, right = copy.deepcopy(self.native), copy.deepcopy(self.browser)
            for report in (left, right):
                for row in report["rows"]:
                    row[field] += 1
                    if field == "gas_used":
                        row["gas_remaining"] = 1000000 - row[field] * (row["index"] + 1)
                    else:
                        row["initialization_remaining"] = 512000000 - row[field] * (row["index"] + 1)
            with self.assertRaises(ValueError):
                self.verify(left, right)

    def test_bad_timing_not_coerced_or_summarized(self):
        for field in ("instantiate_ms", "execution_ms", "total_ms", "advance_ms"):
            for invalid in (-1, float("nan"), float("inf"), True, "0", None):
                with self.subTest(field=field, invalid=invalid):
                    right = copy.deepcopy(self.browser)
                    right["rows"][3][field] = invalid
                    with self.assertRaises(ValueError):
                        self.verify(browser=right)

    def test_archive_hash_source_and_native_binding(self):
        for archives in ((ARCHIVE, ARCHIVE + b"tamper"), (b"tamper", b"tamper"), (b"", b"")):
            with self.assertRaises(ValueError):
                self.verify(archives=archives)
        for key in ("source", "root_asset", "input_variable", "native_report_sha256", "user_agent"):
            right = copy.deepcopy(self.browser)
            if key == "source":
                right[key]["revision"] = "019d0000-0000-7000-8000-000000000001"
            elif key == "user_agent":
                right[key] = "Firefox/145.0"
            elif key == "native_report_sha256":
                right[key] = "0" * 64
            else:
                right[key] = ("asset:" if key == "root_asset" else "bpvariable:") + right["source"]["project"]
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.verify(browser=right)
        for ua in ("NonChrome/155.0.0.0", "NotChrome/155.0.0.0", "PhantomChrome/155.0.0.0",
                   "Phantom/155.0.0.0", "FakeHeadlessChrome/155.0.0.0", "HeadlessChrome/not-a-version",
                   "Chrome/not-a-version", "Chrome/155", "headlesschrome/155.0.0.0"):
            right = copy.deepcopy(self.browser)
            right["user_agent"] = ua
            with self.subTest(user_agent=ua), self.assertRaises(ValueError):
                self.verify(browser=right)

    def test_strict_json_duplicate_nan_and_oversized(self):
        GENERATED.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=GENERATED) as directory:
            path = Path(directory) / "report.json"
            for raw in ('{"passed":false,"passed":true}', '{"rows":[{"actual":NaN}]}', '{"duration":Infinity}', '[1,2,3]'):
                path.write_text(raw)
                with self.subTest(raw=raw), self.assertRaises((ValueError, TypeError)):
                    report, _ = checker.read_pair_report(path)
                    checker.pair_rows(report, "Native")
            path.write_bytes(b" " * (4 * 1024 * 1024 + 1))
            with self.assertRaises(ValueError):
                checker.read_pair_report(path)

    def test_new_cli_and_historical_three_report_cli(self):
        GENERATED.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=GENERATED) as directory:
            directory = Path(directory)
            left, right = directory / "native", directory / "browser"
            left.mkdir()
            right.mkdir()
            for path in (left, right):
                (path / "identity.cellfn").write_bytes(ARCHIVE)
            native, browser = left / "app-native.json", right / "app-browser.json"
            native.write_bytes(encode(self.native))
            browser.write_bytes(encode(self.browser))
            output = directory / "pair-receipt.json"
            command = [sys.executable, str(SCRIPT), "app-pair", str(native), str(browser), str(output)]
            run = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(run.returncode, 0, run.stderr)
            receipt = json.loads(output.read_text())
            self.assertTrue(receipt["passed"])
            self.assertIn("Fresh remains default", receipt["scope"])
            # An existing receipt must never be replaced by another run.
            original = output.read_bytes()
            self.assertNotEqual(subprocess.run(command, capture_output=True).returncode, 0)
            self.assertEqual(output.read_bytes(), original)
            failed = copy.deepcopy(self.browser)
            failed["rows"][3]["passed"] = False
            browser.write_bytes(encode(failed))
            rejected_output = directory / "must-not-exist.json"
            rejected = subprocess.run(command[:-1] + [str(rejected_output)], capture_output=True)
            self.assertNotEqual(rejected.returncode, 0)
            self.assertFalse(rejected_output.exists())
            e3_native, e3_browser = copy.deepcopy(self.native), copy.deepcopy(self.browser)
            for report, platform in ((e3_native, "Native"), (e3_browser, "Browser")):
                report.update(stage="M6E3-candidate-not-qualified", platform=platform, compile_ms=0.1,
                              instances={"fresh_created": 6, "reuse_created": 1, "reuse_calls": 5})
                for row in report["rows"]:
                    row["output_remaining_bytes"] = 1024 - 8 * (row["index"] + 1)
                    row["instance_id"] = row["index"] + 1 if row["mode"] == "fresh" else 1
            backend_native, backend_browser = left / "native.json", right / "browser.json"
            backend_native.write_bytes(encode(e3_native))
            backend_browser.write_bytes(encode(e3_browser))
            legacy_output = directory / "historical-receipt.json"
            legacy = subprocess.run([sys.executable, str(SCRIPT), str(native), str(backend_native), str(backend_browser), str(legacy_output)], capture_output=True, text=True)
            self.assertEqual(legacy.returncode, 0, legacy.stderr)
            self.assertEqual(json.loads(legacy_output.read_text())["schema_id"], "cell.app_sync_reuse_compare_receipt")


if __name__ == "__main__":
    unittest.main(verbosity=2)
