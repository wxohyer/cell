#!/usr/bin/env python3
"""Reject incomplete or contradictory cold lifecycle evidence before CI can pass."""

from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

from run_blueprint_cold_gate import classify, lifecycle_evidence, read_outcome


def cursor(sequence):
    return {"session": "projectedit:fixture", "seq": sequence}


def complete_events(edits=2, retained=None):
    workload_steps = edits + 1
    count = workload_steps if retained is None else retained
    evicted = workload_steps - count
    sequence = 100 + workload_steps
    initial_undo = sequence if retained is None else retained
    def state(seq, revision, undo, redo, dirty):
        return {"cursor": cursor(seq), "author_revision": revision,
                "history_counts": {"undo_len": undo, "redo_len": redo}, "dirty": dirty}

    result = [
        {"stage": "cold_open", "pid": 11},
        {"stage": "cold_continue_title", "pid": 11},
        {"stage": "cold_continue_save", "pid": 11, "success": True,
         **state(sequence, sequence, initial_undo, 0, False)},
        {"stage": "cold_child_exit", "pid": 11, "success": True, "exit_code": 0},
        {"stage": "cold_reopen_open", "pid": 12},
        {"stage": "cold_reopen_checked", "pid": 12, "success": True,
         **state(sequence, sequence, initial_undo, 0, False)},
    ]
    undo_len, redo_len = initial_undo, 0
    author_revision = sequence
    for direction, phase, pid, delta in [("undo", "history", 12, -1), ("redo", "redo", 13, 1)]:
        if direction == "redo":
            result.extend([
                {"stage": "cold_history_child_exit", "pid": 12, "success": True, "exit_code": 0},
                {"stage": "cold_redo_reopen_open", "pid": 13},
                {"stage": "cold_redo_reopen_checked", "pid": 13, "success": True,
                 **state(sequence, author_revision, undo_len, redo_len, True)},
            ])
        for step in range(1, count + 1):
            revision = author_revision + delta
            result.append({
                "stage": "cold_history_" + direction, "phase": phase, "pid": pid,
                "step": step, "steps": count, "success": True, "saved_unchanged": True,
                "state_index": workload_steps - step if direction == "undo" else evicted + step,
                "before_cursor": cursor(sequence), "after_cursor": cursor(sequence + 1),
                "before_revision": author_revision, "after_revision": revision,
                "expected_author_revision": revision,
                "expected_author_digest": f"blob:state-{revision}",
                "actual_author_digest": f"blob:state-{revision}", "flush_seq": sequence + 1,
                "before_history_counts": {"undo_len": undo_len, "redo_len": redo_len},
                "after_history_counts": {"undo_len": undo_len + delta, "redo_len": redo_len - delta},
            })
            author_revision = revision
            sequence += 1
            undo_len += delta
            redo_len -= delta
    result.extend([
        {"stage": "cold_history_roundtrip", "pid": 13, "success": True},
        {"stage": "cold_history_save", "pid": 13, "success": True,
         **state(sequence, author_revision, undo_len, redo_len, False)},
        {"stage": "cold_redo_child_exit", "pid": 13, "success": True, "exit_code": 0},
        {"stage": "cold_final_reopen_open", "pid": 14},
        {"stage": "cold_final_reopen_checked", "pid": 14, "success": True,
         **state(sequence, author_revision, undo_len, redo_len, False)},
        {"stage": "cold_final_child_exit", "pid": 14, "success": True, "exit_code": 0},
        {"stage": "cold_lifecycle_complete", "initial_pid": 11, "history_pid": 12,
         "redo_pid": 13, "final_pid": 14, "undo_steps": count, "redo_steps": count,
         "evicted_workload_steps": evicted, "success": True},
        {"stage": "sample_complete"},
    ])
    return result


class ColdLifecycleEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.events = complete_events()

    def event(self, stage):
        return next(event for event in self.events if event["stage"] == stage)

    def rejected(self):
        proof = lifecycle_evidence(self.events, 10, 2)
        self.assertFalse(proof["passed"], proof)
        self.assertTrue(proof["issues"])

    def test_complete_four_process_protocol_and_restored_revisions_pass(self):
        proof = lifecycle_evidence(self.events, 10, 2)
        self.assertTrue(proof["passed"], proof)
        self.assertEqual(proof["expected_undo_steps"], 3)

    def test_zero_original_edits_still_roundtrips_the_continuation(self):
        proof = lifecycle_evidence(complete_events(0), 10, 0)
        self.assertTrue(proof["passed"], proof)

    def test_evicted_prefix_is_reported_and_exact_retained_suffix_roundtrips(self):
        self.events = complete_events(edits=1000, retained=999)
        proof = lifecycle_evidence(self.events, 10, 1000)
        self.assertTrue(proof["passed"], proof)
        self.assertEqual(proof["expected_undo_steps"], 999)
        self.assertEqual(proof["evicted_workload_steps"], 2)
        self.event("cold_history_redo")["state_index"] = 1
        proof = lifecycle_evidence(self.events, 10, 1000)
        self.assertFalse(proof["passed"], proof)
        self.assertTrue(any("exact retained workload snapshot" in issue for issue in proof["issues"]))

    def test_old_single_cold_pass_is_insufficient(self):
        self.events = self.events[:4] + [{"stage": "sample_complete"}]
        self.rejected()

    def test_missing_initial_save_cannot_imply_history_eviction(self):
        self.events.remove(self.event("cold_continue_save"))
        proof = lifecycle_evidence(self.events, 10, 2)
        self.assertFalse(proof["passed"], proof)
        self.assertIsNone(proof["expected_undo_steps"])
        self.assertIsNone(proof["expected_redo_steps"])
        self.assertIsNone(proof["evicted_workload_steps"])

    def test_missing_child_check_or_exit_is_rejected(self):
        original = deepcopy(self.events)
        for stage in ["cold_reopen_checked", "cold_redo_reopen_checked",
                      "cold_final_reopen_checked", "cold_final_child_exit"]:
            with self.subTest(stage=stage):
                self.events = [event for event in original if event["stage"] != stage]
                self.rejected()

    def test_same_process_cannot_substitute_for_reopen(self):
        self.event("cold_lifecycle_complete")["final_pid"] = 13
        self.rejected()

    def test_nonzero_child_exit_overrides_pass_markers(self):
        self.event("cold_redo_child_exit")["exit_code"] = 1
        self.rejected()

    def test_missing_duplicate_and_reordered_history_steps_are_rejected(self):
        original = deepcopy(self.events)
        first = next(i for i, e in enumerate(original) if e["stage"] == "cold_history_undo")
        for mode in ["missing", "duplicate", "reordered"]:
            with self.subTest(mode=mode):
                self.events = deepcopy(original)
                if mode == "missing":
                    del self.events[first]
                elif mode == "duplicate":
                    self.events[first + 1] = deepcopy(self.events[first])
                else:
                    self.events[first], self.events[first + 1] = self.events[first + 1], self.events[first]
                self.rejected()

    def test_history_receipt_cannot_run_before_reopen_validation(self):
        step = self.event("cold_history_undo")
        self.events.remove(step)
        self.events.insert(0, step)
        self.rejected()

    def test_wrong_snapshot_revision_digest_or_saved_mutation_is_rejected(self):
        original = deepcopy(self.events)
        for key, value in [("actual_author_digest", "blob:wrong"),
                           ("after_revision", 999), ("saved_unchanged", False)]:
            with self.subTest(key=key):
                self.events = deepcopy(original)
                self.event("cold_history_redo")[key] = value
                self.rejected()

    def test_missing_flush_or_cursor_gap_is_rejected(self):
        original = deepcopy(self.events)
        for key, value in [("flush_seq", 0), ("before_cursor", cursor(1))]:
            with self.subTest(key=key):
                self.events = deepcopy(original)
                self.event("cold_history_redo")[key] = value
                self.rejected()

    def test_history_count_change_must_move_one_entry(self):
        self.event("cold_history_undo")["after_history_counts"]["redo_len"] = 0
        self.rejected()

    def test_consistently_negative_history_counts_are_rejected(self):
        for event in self.events:
            for key in ["history_counts", "before_history_counts", "after_history_counts"]:
                if key in event:
                    event[key]["redo_len"] -= 100
        self.rejected()

    def test_success_markers_cannot_precede_actual_redo_steps(self):
        markers = [self.event(stage) for stage in ["cold_history_roundtrip", "cold_history_save"]]
        for marker in markers:
            self.events.remove(marker)
        index = self.events.index(self.event("cold_redo_reopen_checked")) + 1
        self.events[index:index] = markers
        self.rejected()

    def test_each_step_must_continue_the_previous_history_and_revision(self):
        original = deepcopy(self.events)
        for boundary in ["undo", "redo"]:
            for field in ["history", "revision"]:
                with self.subTest(boundary=boundary, field=field):
                    self.events = deepcopy(original)
                    event = self.event("cold_history_" + boundary)
                    if field == "history":
                        event["before_history_counts"]["undo_len"] += 100
                        event["after_history_counts"]["undo_len"] += 100
                    else:
                        event["before_revision"] += 100
                    self.rejected()

    def test_reopened_redo_branch_and_final_saved_state_are_bound(self):
        original = deepcopy(self.events)
        for stage, key, value in [
            ("cold_redo_reopen_checked", "dirty", False),
            ("cold_redo_reopen_checked", "history_counts", {"undo_len": 0, "redo_len": 0}),
            ("cold_final_reopen_checked", "author_revision", 999),
            ("cold_history_save", "cursor", cursor(999)),
        ]:
            with self.subTest(stage=stage, key=key):
                self.events = deepcopy(original)
                self.event(stage)[key] = value
                self.rejected()

    def test_sample_complete_cannot_precede_final_cold_proof(self):
        self.events.insert(0, self.events.pop())
        self.rejected()

    def test_recorded_error_or_timeout_cannot_be_hidden_by_completion(self):
        for event in [{"stage": "cold_redo_reopen_open", "error": "resident budget"},
                      {"stage": "cold_history_child_timeout", "timeout_seconds": 120}]:
            with self.subTest(event=event):
                self.events = complete_events() + [event]
                self.rejected()

    def test_launcher_classifies_incomplete_success_as_infrastructure_error(self):
        with tempfile.TemporaryDirectory(prefix="cell-cold-evidence-") as temporary:
            sample = Path(temporary)
            (sample / "outcome.json").write_text(json.dumps({
                "requested_nodes": 600, "edits": 2, "construction_mode": "formal",
                "passed_headless_sample": True,
            }))
            old_events = self.events[:4] + [{"stage": "sample_complete"}]
            (sample / "events.jsonl").write_text("\n".join(map(json.dumps, old_events)))
            passed, proof = read_outcome(sample, 10, 600, 2)
            self.assertFalse(passed)
            self.assertEqual(classify({"exit_code": 0, "timed_out": False}, proof, passed, True),
                             "test infrastructure ERROR")


if __name__ == "__main__":
    unittest.main()
