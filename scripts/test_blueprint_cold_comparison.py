#!/usr/bin/env python3
"""Protect same-input performance evidence, exact-child resources and cleanup."""

from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest

import run_blueprint_cold_comparison as comparison


def original_request():
    digest = "blob:" + hashlib.sha256(b"frozen author\n").hexdigest()
    return {
        "phase": "final", "source_pid": 111, "asset": "asset:fixture",
        "expected_author_file": "expected.bp", "expected_saved_file": "expected.bp",
        "expected_digest": digest, "expected_saved_digest": digest,
        "expected_author_revision": 812, "expected_project_revision": 4,
        "expected_cursor": {"session": "projectedit:fixture", "seq": 838},
        "expected_history_counts": {"undo_len": 812, "redo_len": 0,
                                    "can_undo": True, "can_redo": False},
        "expected_dirty": False, "expected_saved_revision": "revision:frozen",
        "undo_steps": 13, "redo_steps": 13, "undo_completed": 13, "redo_completed": 13,
    }


def complete_events(request):
    checked = {
        "stage": "cold_final_reopen_checked", "phase": "final", "pid": 222,
        "open_ms": 50.0, "read_and_verify_ms": 2.0, "success": True,
        "author_bytes_equal": True, "saved_bytes_equal": True,
        "author_revision": request["expected_author_revision"],
        "project_revision": request["expected_project_revision"],
        "cursor": deepcopy(request["expected_cursor"]),
        "history_counts": deepcopy(request["expected_history_counts"]),
        "dirty": request["expected_dirty"], "source_pid": request["source_pid"],
        "actual_author_digest": request["expected_digest"],
        "expected_author_digest": request["expected_digest"],
        "actual_saved_digest": request["expected_saved_digest"],
        "saved_digest": request["expected_saved_digest"],
        "saved_revision": request["expected_saved_revision"],
        "actual_saved_revision": request["expected_saved_revision"],
        "counters_cumulative": {"after_open": {
            "codec": {"capture_id": 1, "document_decodes": 24},
            "definition": {"capture_id": 1, "full_validate_calls": 68}}},
    }
    for key in ("expected_author_revision", "expected_project_revision", "expected_cursor",
                "expected_history_counts", "expected_dirty", "expected_saved_revision",
                "expected_saved_digest", "undo_steps", "redo_steps", "undo_completed", "redo_completed"):
        checked[key] = deepcopy(request[key])
    return [{"stage": "cold_final_reopen_open", "phase": "final", "pid": 222,
             "open_ms": 50.0}, checked]


def final_stdout(events):
    return ("running 1 test\n" + "".join("S0 " + json.dumps(row) + "\n" for row in events)
            + f"test {comparison.FINAL_TEST} ... ok\n"
            + "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 0.1s\n")


def serial_final_stdout(events):
    return ("\nrunning 1 test\n"
            + f"test {comparison.FINAL_TEST} ... S0 " + json.dumps(events[0]) + "\n"
            + "S0 " + json.dumps(events[1]) + "\nok\n\n"
            + "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 0.1s\n\n")


def budget_line(values=None):
    values = values or [value - 100 for value in comparison.COLD_LIMITS]
    return ("COLD_OPEN_BUDGET_OK axes=[visits,logical_io,work,stage,resident] remaining=["
            + ", ".join(map(str, values)) + "]\n")


def live_process(pid):
    try:
        identity = comparison.process_identity(pid)
        text = Path(f"/proc/{identity['proc_pid']}/stat").read_text()
        return text[text.rindex(")") + 2:].split()[0] != "Z"
    except (FileNotFoundError, ProcessLookupError):
        return False


class ColdComparisonEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.request = original_request()
        self.events = complete_events(self.request)
        self.receipt = {"pid": 222, "wait4_pid": 222, "exit_code": 0, "timed_out": False}

    def verify(self, events=None, stdout=None, stderr=None, receipt=None):
        events = self.events if events is None else events
        return comparison.validate_final_events(
            events, final_stdout(events) if stdout is None else stdout,
            budget_line() if stderr is None else stderr,
            self.receipt if receipt is None else receipt, self.request)

    def test_complete_frozen_final_oracle_preserves_counters_and_distinct_budget(self):
        result = self.verify()
        self.assertTrue(result["passed"])
        self.assertEqual(result["open_ms"], 50.0)
        self.assertEqual(result["remaining_budget"]["resident"], 268435356)
        self.assertEqual(result["after_open_counters"]["codec"]["document_decodes"], 24)

    def test_actual_serial_libtest_layout_preserves_the_complete_oracle(self):
        # Literal header/first event/footer from 7257a1d trial-01-baseline.
        # The full unmodified CI request/logs are also replayed independently;
        # this portable fixture does not depend on downloaded artifacts.
        events = deepcopy(self.events)
        for row in events:
            row.update(pid=6583, open_ms=6329.595421)
        text = ('\nrunning 1 test\n'
                'test s0_cold_final_reopen_child ... S0 {"open_ms":6329.595421,"phase":"final","pid":6583,"stage":"cold_final_reopen_open"}\n'
                + 'S0 ' + json.dumps(events[1]) + '\nok\n\n'
                'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out; finished in 6.38s\n\n')
        receipt = {**self.receipt, "pid": 6583, "wait4_pid": 6583}
        serial = self.verify(events=events, stdout=text, receipt=receipt)
        default = self.verify(events=events, stdout=final_stdout(events), receipt=receipt)
        self.assertEqual(serial, default)
        self.assertTrue(serial["passed"])
        self.assertEqual(serial["open_ms"], 6329.595421)

    def test_libtest_rejects_wrong_extra_and_duplicate_named_tests(self):
        for build in (final_stdout, serial_final_stdout):
            text = build(self.events)
            cases = [text.replace(comparison.FINAL_TEST, "other_test"),
                     text.replace(comparison.FINAL_TEST, comparison.FINAL_TEST + "_suffix"),
                     text + "test other_test ... ok\n",
                     text + f"test {comparison.FINAL_TEST} ... ok\n",
                     f"test {comparison.FINAL_TEST} ... \n" + text]
            for altered in cases:
                with self.subTest(layout=build.__name__, text=altered[-140:]), self.assertRaises(ValueError):
                    self.verify(stdout=altered)

    def test_libtest_requires_one_legal_completion_header_and_summary(self):
        for build in (final_stdout, serial_final_stdout):
            text = build(self.events)
            lines = [line for line in text.splitlines() if line]
            cases = [text + "ok\n", "ok\n" + text, text + lines[-1] + "\n",
                     text.replace("running 1 test", "running 2 tests"),
                     text.replace("running 1 test", "prefix running 1 test"),
                     "running 1 test\n" + text,
                     text.replace("1 passed; 0 failed; 0 ignored", "0 passed; 0 failed; 1 ignored"),
                     text.replace("finished in 0.1s", "finished in 0..1s"),
                     text.replace("finished in 0.1s", "finished in NaNs"),
                     text.replace(lines[-1], lines[-1] + " trailing")]
            for end in ("FAILED", "ignored", "ok trailing", "", lines[3] + " ok"):
                changed = lines.copy()
                changed[3] = end
                cases.append("\n".join(changed) + "\n")
            changed = lines.copy()
            changed[3] = "ok" if build is final_stdout else f"test {comparison.FINAL_TEST} ... ok"
            cases.append("\n".join(changed) + "\n")
            for altered in cases:
                with self.subTest(layout=build.__name__, text=altered[-140:]), self.assertRaises(ValueError):
                    self.verify(stdout=altered)

    def test_libtest_rejects_missing_duplicate_and_reordered_stdout_events(self):
        for build in (final_stdout, serial_final_stdout):
            text = build(self.events)
            lines = [line for line in text.splitlines() if line]
            cases = [build(self.events[::-1]),
                     "\n".join(lines[:2] + lines[3:]) + "\n",
                     "\n".join(lines[:1] + lines[2:]) + "\n",
                     "\n".join(lines[:3] + [lines[2]] + lines[3:]) + "\n"]
            changed = lines.copy()
            changed[2] = "S0 " + json.dumps(self.events[0])
            cases.append("\n".join(changed) + "\n")
            for altered in cases:
                with self.subTest(layout=build.__name__), self.assertRaises(ValueError):
                    self.verify(stdout=altered)

    def test_libtest_rejects_forged_event_prefixes_and_trailing_payloads(self):
        for build in (final_stdout, serial_final_stdout):
            lines = [line for line in build(self.events).splitlines() if line]
            for index in (1, 2):
                for replacement in ("prefix " + lines[index], " " + lines[index],
                                    lines[index].replace("S0 ", "fake S0 ", 1),
                                    lines[index].replace("S0 ", "S0S0 ", 1),
                                    lines[index] + " trailing", lines[index] + " S0 {}"):
                    changed = lines.copy()
                    changed[index] = replacement
                    with self.subTest(layout=build.__name__, index=index), self.assertRaises(ValueError):
                        self.verify(stdout="\n".join(changed) + "\n")

    def test_serial_layout_preserves_body_identity_source_and_budget_refusals(self):
        for field, value in (("success", False), ("author_bytes_equal", False),
                             ("saved_bytes_equal", False), ("source_pid", 333),
                             ("author_revision", 811), ("actual_saved_digest", "blob:other"),
                             ("expected_cursor", {"session": "other", "seq": 838}),
                             ("dirty", 0), ("undo_completed", 12)):
            events = deepcopy(self.events)
            events[-1][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.verify(events=events, stdout=serial_final_stdout(events))
        with self.assertRaises(ValueError):
            self.verify(stdout=serial_final_stdout(self.events), stderr=budget_line() * 2)

    def test_zero_test_exit_zero_and_wrong_rust_test_are_rejected(self):
        for text in ("test result: ok. 0 passed; 0 failed; 0 ignored; 5 filtered out;\n",
                     final_stdout(self.events).replace(comparison.FINAL_TEST, "other_test"),
                     final_stdout(self.events).replace("1 passed; 0 failed; 0 ignored", "0 passed; 0 failed; 1 ignored")):
            with self.subTest(text=text[-120:]), self.assertRaises(ValueError):
                self.verify(stdout=text)

    def test_missing_duplicate_reordered_and_extra_events_are_rejected(self):
        for events in ([], self.events[:1], self.events + [self.events[-1]],
                       self.events[::-1], self.events + [{"stage": "invented"}]):
            with self.subTest(events=len(events)), self.assertRaises(ValueError):
                self.verify(events=events)

    def test_wrong_process_phase_or_source_cannot_supply_observations(self):
        for field, value in (("pid", 333), ("phase", "history"), ("source_pid", 444)):
            events = deepcopy(self.events)
            events[-1][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.verify(events=events)
        receipt = {**self.receipt, "pid": 111, "wait4_pid": 111}
        with self.assertRaises(ValueError):
            self.verify(receipt=receipt)

    def test_changed_author_saved_cursor_history_and_boolean_types_are_rejected(self):
        changes = {"author_revision": 811, "project_revision": 5,
                   "cursor": {"session": "projectedit:fixture", "seq": 839},
                   "history_counts": {**self.request["expected_history_counts"], "redo_len": False},
                   "dirty": 0, "actual_author_digest": "blob:wrong", "actual_saved_digest": "blob:wrong",
                   "saved_revision": "revision:other", "undo_completed": 12}
        for field, value in changes.items():
            events = deepcopy(self.events)
            events[-1][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.verify(events=events)

    def test_nonzero_exit_timeout_and_missing_exact_wait4_are_rejected(self):
        for field, value in (("exit_code", 1), ("exit_code", False), ("timed_out", True),
                             ("wait4_pid", 333), ("wait4_pid", None)):
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                self.verify(receipt={**self.receipt, field: value})

    def test_budget_requires_one_current_receipt_and_original_five_axes(self):
        for text in ("", budget_line() * 2, budget_line().replace("visits,logical_io", "logical_io,visits"),
                     budget_line([*comparison.COLD_LIMITS[:-1], comparison.COLD_LIMITS[-1] + 1]),
                     budget_line().replace("999900,", "-1,")):
            with self.subTest(text=text[:80]), self.assertRaises(ValueError):
                self.verify(stderr=text)

    def test_current_budget_parses_literal_rust_debug_array_format(self):
        # Actual 5f48b02 first 800 final child stderr; Rust Debug inserts spaces.
        text = ("COLD_OPEN_BUDGET_OK axes=[visits,logical_io,work,stage,resident] "
                "remaining=[264639, 1436520314, 10470662533, 91784679, 9971126]\n")
        self.assertEqual(comparison.parse_budget(text),
                         dict(zip(comparison.AXES, [264639, 1436520314, 10470662533, 91784679, 9971126])))

    def test_nonfinite_zero_and_contradictory_open_timing_are_rejected(self):
        for value in (float("nan"), float("inf"), 0, -1, False, 51.0):
            events = deepcopy(self.events)
            events[-1]["open_ms"] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                self.verify(events=events)

    def test_stdout_and_full_body_oracle_must_match_actual_event_file(self):
        changed = deepcopy(self.events)
        changed[-1]["author_revision"] = 999
        with self.assertRaises(ValueError):
            self.verify(stdout=final_stdout(changed))
        # Python dict equality alone treats False == 0 and True == 1. The two
        # independently captured JSON streams must agree on their actual types.
        for field, value in (("dirty", 0), ("success", 1),
                             ("author_bytes_equal", 1), ("saved_bytes_equal", 1)):
            changed = deepcopy(self.events)
            changed[-1][field] = value
            for build in (final_stdout, serial_final_stdout):
                with self.subTest(field=field, layout=build.__name__), self.assertRaises(ValueError):
                    self.verify(stdout=build(changed))
        for field in ("success", "author_bytes_equal", "saved_bytes_equal"):
            changed = deepcopy(self.events)
            changed[-1][field] = False
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.verify(events=changed)

    def test_oracle_digest_and_local_regular_filename_are_required(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "expected.bp").write_bytes(b"frozen author\n")
            comparison.validate_oracle(root, self.request)
            (root / "expected.bp").write_bytes(b"altered body\n")
            with self.assertRaises(ValueError):
                comparison.validate_oracle(root, self.request)
            for name in ("../outside", "/tmp/absolute", "..", "sub/file", "sub\\file"):
                with self.subTest(name=name), self.assertRaises(ValueError):
                    comparison.oracle_names({**self.request, "expected_author_file": name})

    def test_manifest_detects_same_length_mutation_additions_and_special_paths(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            file = root / "one"
            file.write_bytes(b"abc")
            before = comparison.tree_manifest(root)
            file.write_bytes(b"xyz")
            self.assertNotEqual(comparison.manifest_digest(before),
                                comparison.manifest_digest(comparison.tree_manifest(root)))
            (root / "extra").write_bytes(b"x")
            self.assertNotEqual(before, comparison.tree_manifest(root))
            (root / "link").symlink_to(file)
            with self.assertRaises(ValueError):
                comparison.tree_manifest(root)
            (root / "link").unlink()
            if hasattr(os, "mkfifo"):
                os.mkfifo(root / "pipe")
                with self.assertRaises(ValueError):
                    comparison.tree_manifest(root)

    def test_cleanup_refuses_external_or_linked_directory(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            owned, outside = root / "owned", root / "outside"
            owned.mkdir()
            outside.mkdir()
            (outside / "keep").write_text("keep")
            with self.assertRaises(ValueError):
                comparison.remove_owned(outside, owned)
            link = owned / "link"
            link.symlink_to(outside, target_is_directory=True)
            with self.assertRaises(ValueError):
                comparison.remove_owned(link, owned)
            self.assertTrue((outside / "keep").exists())
            clone = owned / "clone"
            clone.mkdir()
            comparison.remove_owned(clone, owned)
            self.assertFalse(clone.exists())

    def test_build_binding_requires_exact_release_command_and_actual_cargo_artifact(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            log = root / "build.log"
            artifact = {"reason": "compiler-artifact", "target": {"name": "blueprint_storage_s0"},
                        "profile": {"test": True}, "executable": str(root / "binary")}
            log.write_text(json.dumps(artifact) + "\n")
            good = {"exit_code": 0, "timed_out": False, "command": comparison.BUILD_COMMAND}
            binary, actual = comparison.validate_build(good, log)
            self.assertEqual(binary, root / "binary")
            self.assertEqual(actual, artifact)
            for change in ({"exit_code": 1}, {"timed_out": True},
                           {"command": ["cargo", "test", "--no-run"]}):
                with self.subTest(change=change), self.assertRaises(ValueError):
                    comparison.validate_build({**good, **change}, log)
            log.write_text("")
            with self.assertRaises(ValueError):
                comparison.validate_build(good, log)
            log.write_text(json.dumps(artifact) + "\n" + json.dumps({**artifact, "executable": "/other"}))
            with self.assertRaises(ValueError):
                comparison.validate_build(good, log)

    def test_changed_harness_lock_toolchain_and_gate_contract_are_rejected(self):
        source = {key: "same" for key in ("cargo_lock_sha256", "toolchain_sha256", "harness_sha256", "gate_sha256")}
        baseline = {"source_before": {**source, "commit": "a" * 40}}
        candidate = {"source_before": {**source, "commit": "b" * 40}}
        comparison.matching_inputs(baseline, candidate)
        for key in source:
            changed = deepcopy(candidate)
            changed["source_before"][key] = "different"
            with self.subTest(key=key), self.assertRaises(ValueError):
                comparison.matching_inputs(baseline, changed)
        with self.assertRaises(ValueError):
            comparison.matching_inputs(baseline, baseline)

    def test_gate_rejects_wrong_head_unproven_binary_and_unpassed_case(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            head = "a" * 40
            summary = {"status": "passed", "construction": "formal", "edits": 12,
                       "cold_processes_per_sample": 4, "cold_child_timeout_seconds": 120,
                       "provenance": {"commit": head, "tracked_changes": ""},
                       "binary": {"origin": "Cargo artifact built in this invocation"}}
            comparison.write_json(root / "summary.json", summary)
            comparison.gate_summary(root, head)
            for change in ({"status": "failed"}, {"edits": 0},
                           {"provenance": {"commit": "b" * 40, "tracked_changes": ""}},
                           {"binary": {"origin": "explicit prebuilt; correspondence unproved"}}):
                comparison.write_json(root / "summary.json", {**summary, **change})
                with self.subTest(change=change), self.assertRaises(ValueError):
                    comparison.gate_summary(root, head)
            with self.assertRaises(ValueError):
                comparison.selected_case({"cases": [{"nodes": 800, "status": "failed"}]}, 800)

    def test_interleaved_summary_requires_every_trial_and_keeps_units_separate(self):
        fields = ("open_ms", "child_wall_seconds", "user_cpu_seconds", "system_cpu_seconds",
                  "max_rss_bytes", "minor_page_faults", "major_page_faults", "block_inputs", "block_outputs")
        trials = []
        for side in comparison.ORDER:
            metrics = {key: (100 if side == "baseline" else 50) for key in fields}
            metrics["block_inputs"] = 0
            trials.append({"side": side, "status": "passed", "metrics": metrics})
        result = comparison.comparison_stats(trials)
        self.assertEqual(result["open_ms"]["reduction_percent"], 50)
        self.assertEqual(result["max_rss_bytes"]["candidate"]["median"], 50)
        self.assertIsNone(result["block_inputs"]["reduction_percent"])
        with self.assertRaises(ValueError):
            comparison.comparison_stats(trials[:-1])
        trials[-1]["status"] = "failed"
        with self.assertRaises(ValueError):
            comparison.comparison_stats(trials)

    @unittest.skipUnless(sys.platform.startswith("linux") and hasattr(os, "wait4"), "Linux resource contract")
    def test_wait4_measures_exact_pid_cpu_rss_and_nonzero_exit(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            command = [sys.executable, "-c", "import sys; sum(i*i for i in range(50000)); print('ran'); sys.exit(3)"]
            receipt = comparison.run_child(command, root, root, "actual", 5)
            self.assertEqual(receipt["pid"], receipt["wait4_pid"])
            self.assertEqual(receipt["exit_code"], 3)
            self.assertFalse(receipt["timed_out"])
            self.assertGreater(receipt["resources"]["max_rss_bytes"], 0)
            self.assertGreater(receipt["resources"]["user_cpu_seconds"], 0)
            self.assertEqual((root / "actual.stdout.log").read_text().strip(), "ran")

    @unittest.skipUnless(sys.platform.startswith("linux") and hasattr(os, "wait4"), "Linux resource contract")
    def test_light_observer_avoids_large_comparator_rss_inheritance(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            script = """import json,pathlib,resource,sys
sys.path.insert(0,sys.argv[1])
import run_blueprint_cold_comparison as c
padding=bytearray(96*1024*1024)
root=pathlib.Path(sys.argv[2])
r=c.measured_child([sys.executable,'-c','print("light")'],root,root,5)
print(json.dumps({'parent_rss':resource.getrusage(resource.RUSAGE_SELF).ru_maxrss*1024,'child':r}))
"""
            result = subprocess.run([sys.executable, "-c", script,
                                     str(Path(comparison.__file__).parent), str(root)],
                                    capture_output=True, text=True, timeout=20, check=True)
            record = json.loads(result.stdout)
            receipt = record["child"]
            self.assertTrue(comparison.successful(receipt))
            self.assertEqual(receipt["wait4_pid"], receipt["pid"])
            self.assertLess(receipt["resources"]["max_rss_bytes"], record["parent_rss"] / 2)
            observer = comparison.load_json(root / "observer.receipt.json")
            self.assertNotEqual(receipt["pid"], observer["pid"])

    @unittest.skipUnless(sys.platform.startswith("linux") and hasattr(os, "wait4"), "Linux process contract")
    def test_timeout_kills_owned_group_and_preserves_unrelated_process(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            sentinel = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(10)"], start_new_session=True)
            try:
                script = ("import pathlib,subprocess,sys,time; "
                          "p=subprocess.Popen([sys.executable,'-c','import time;time.sleep(10)']); "
                          "pathlib.Path(sys.argv[1]).write_text(str(p.pid)); time.sleep(10)")
                receipt = comparison.measured_child(
                    [sys.executable, "-c", script, str(root / "grandchild.pid")], root, root, 0.6)
                self.assertTrue(receipt["timed_out"])
                self.assertEqual(receipt["exit_code"], -signal.SIGKILL)
                grandchild = int((root / "grandchild.pid").read_text())
                self.assertFalse(live_process(grandchild))
                self.assertIsNone(sentinel.poll())
            finally:
                sentinel.terminate()
                sentinel.wait(timeout=5)

    @unittest.skipUnless(sys.platform.startswith("linux") and hasattr(os, "wait4"), "Linux process contract")
    def test_abrupt_observer_failure_terminates_its_identified_target(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            script = ("import os,signal,time; time.sleep(0.1); "
                      "os.kill(os.getppid(),signal.SIGKILL); time.sleep(10)")
            with self.assertRaises((ValueError, FileNotFoundError)):
                comparison.measured_child([sys.executable, "-c", script], root, root, 5)
            identity = comparison.load_json(root / "child.started.json")
            for _ in range(20):
                if not live_process(identity["pid"]):
                    break
                time.sleep(0.01)
            self.assertFalse(live_process(identity["pid"]))


if __name__ == "__main__":
    unittest.main()
