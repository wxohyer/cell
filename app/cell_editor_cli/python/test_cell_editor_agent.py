#!/usr/bin/env python3
"""Pure Python/subprocess adapter checks, not GUI/Headless or Core acceptance.

Run with PYTHONDONTWRITEBYTECODE=1. All controllable files are created under the
Codex A5 directory. Fixture children only emulate CLI process I/O; they are not
alternative Project executors.
"""

import base64
import copy
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest

from cell_editor_agent import (
    AGENT_SCHEMA,
    CLI_SCHEMA,
    MAX_INPUT_BYTES,
    Client,
    InputError,
    ResultError,
    Target,
    read_json,
)


ARTIFACTS = Path("/Volumes/App/codex/Cell-editor-cli/agent/a5/python-tests")
HOST = "00000000-0000-4000-8000-000000000001"
OPERATION = "00000000-0000-4000-8000-000000000002"
SECOND_OPERATION = "00000000-0000-4000-8000-000000000003"
PREPARED = "00000000-0000-4000-8000-000000000004"


def context(seq=7):
    return {
        "host_startup": HOST,
        "project": "project:00000000-0000-4000-8000-000000000005",
        "session_generation": 3,
        "published_revision": 4,
        "author_cursor": {
            "session": "projectedit:00000000-0000-4000-8000-000000000006",
            "seq": seq,
        },
    }


def completed(payload, operation=OPERATION):
    return {"operation": operation, "receipt": {"state": "completed", "result": payload}}


def agent(value=None, *, code=0, completion="succeeded", effect="not_applicable",
          delivery="full", intent="read", operation=None):
    if value is None:
        value = {"ok": True}
    return {
        "schema_id": AGENT_SCHEMA,
        "schema_version": 1,
        "intent": intent,
        "completion": completion,
        "effect": effect,
        "delivery": delivery,
        "exit_code": code,
        "operation": operation,
        "source": None,
        "durability": {
            "fully_published": None, "saved_through": None, "recovery_synced": None,
            "published_revision": None, "scope": "original_result_only",
        },
        "next_actions": [],
        "result": value,
    }


def legacy(value):
    return {"schema_id": CLI_SCHEMA, "schema_version": 1, "value": value}


def encode(value):
    return json.dumps(value, ensure_ascii=True, separators=(",", ":")).encode("utf-8") + b"\n"


FIXTURE = r'''
import base64, json, os, signal, subprocess, sys, time
data = sys.stdin.buffer.read()
record = {"argv":sys.argv[1:], "stdin":base64.b64encode(data).decode("ascii"),
          "probe":os.environ.get("CELL_SDK_PROBE")}
with open(os.environ["CELL_SDK_LOG"], "ab") as log:
    log.write((json.dumps(record, ensure_ascii=True) + "\n").encode())
mode = os.environ.get("CELL_SDK_MODE", "reply")
if mode == "sleep":
    sys.stdout.buffer.write(b'{"operation":"partial-original"')
    sys.stdout.buffer.flush()
    sys.stderr.buffer.write(b"still waiting on original request\n")
    sys.stderr.buffer.flush()
    time.sleep(30)
elif mode in ("stdout_flood", "stderr_flood"):
    stream = sys.stdout.buffer if mode == "stdout_flood" else sys.stderr.buffer
    while True:
        stream.write(b"x" * 65536)
        stream.flush()
elif mode == "signal":
    sys.stdout.buffer.write(b"partial before signal")
    sys.stdout.buffer.flush()
    os.kill(os.getpid(), signal.SIGKILL)
elif mode == "inherited_pipe":
    child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"])
    with open(os.environ["CELL_SDK_CHILD_PID"], "w") as output:
        output.write(str(child.pid))
    sys.stdout.buffer.write(base64.b64decode(os.environ["CELL_SDK_REPLY"]))
    sys.stdout.buffer.flush()
elif mode == "echo":
    value = {
        "schema_id":"cell.agent_reply", "schema_version":1, "intent":"read",
        "completion":"succeeded", "effect":"not_applicable", "delivery":"full",
        "exit_code":0, "operation":None, "source":None,
        "durability":{"scope":"original_result_only"},
        "next_actions":[], "result":{"argv":sys.argv[1:],
            "input":json.loads(data) if data else None,
            "probe":os.environ.get("CELL_SDK_PROBE")}
    }
    sys.stdout.buffer.write((json.dumps(value, ensure_ascii=True) + "\n").encode())
else:
    sys.stderr.buffer.write(base64.b64decode(os.environ.get("CELL_SDK_STDERR", "")))
    sys.stdout.buffer.write(base64.b64decode(os.environ["CELL_SDK_REPLY"]))
sys.exit(int(os.environ.get("CELL_SDK_EXIT", "0")))
'''


@unittest.skipUnless(os.name == "posix", "current bounded Native CLI adapter is POSIX")
class ClientTests(unittest.TestCase):
    def setUp(self):
        ARTIFACTS.mkdir(parents=True, exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(prefix="adapter-", dir=ARTIFACTS)
        self.root = Path(self.temporary.name)
        # Shell metacharacters and spaces are an ordinary executable path.
        self.cli = self.root / "fixture CLI ; no shell"
        self.cli.write_text(f"#!{sys.executable}\n" + FIXTURE, encoding="utf-8")
        self.cli.chmod(0o755)
        self.log = self.root / "invocations.jsonl"

    def tearDown(self):
        self.temporary.cleanup()

    def client(self, reply=None, *, code=0, mode="reply", target=None, stderr=b"", **options):
        raw = encode(agent()) if reply is None else (reply if isinstance(reply, bytes) else encode(reply))
        supplied_env = options.pop("env", {})
        environment = {
            "CELL_SDK_LOG": str(self.log),
            "CELL_SDK_REPLY": base64.b64encode(raw).decode("ascii"),
            "CELL_SDK_STDERR": base64.b64encode(stderr).decode("ascii"),
            "CELL_SDK_EXIT": str(code),
            "CELL_SDK_MODE": mode,
            **supplied_env,
        }
        return Client(
            self.cli, Target(session=HOST) if target is None else target,
            env=environment, **options,
        )

    def calls(self):
        if not self.log.exists():
            return []
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def test_target_and_environment_are_snapshots_and_paths_do_not_use_shell(self):
        environment = {"CELL_SDK_PROBE": "before"}
        native_project = os.fsencode(self.root) + b"/\xff project $(touch NOT_CREATED).cell"
        target = Target(project=native_project, source="saved")
        client = self.client(mode="echo", target=target, env=environment)
        environment["CELL_SDK_PROBE"] = "after"
        result = client.query({"asset": "test", "pagination": {"max_pages": 2}})
        payload = result.require_success().payload()
        self.assertEqual(payload["probe"], "before")
        self.assertEqual(
            payload["argv"],
            ["--agent", "--project", os.fsdecode(native_project), "--source", "saved",
             "agent", "query", "--file", "-"],
        )
        self.assertEqual(payload["input"]["pagination"], {"max_pages": 2})
        self.assertIn(native_project, result.argv)
        self.assertEqual(json.loads(result.stdin), {"asset": "test", "pagination": {"max_pages": 2}})
        self.assertEqual(
            [base64.b64decode(arg) for arg in result.as_record()["argv_base64"]],
            list(result.argv),
        )
        path = self.root / "native-argv-record.json"
        path.write_bytes(encode(result.as_record()))
        imported = client.read_result(path)
        self.assertEqual(imported.argv, result.argv)
        self.assertEqual(imported.stdin, result.stdin)
        self.assertIsNone(imported.returncode)
        self.assertFalse((self.root / "NOT_CREATED").exists())
        with self.assertRaises((AttributeError, TypeError)):
            target.source = "author"
        with self.assertRaises(TypeError):
            client.env["CELL_SDK_PROBE"] = "changed"
        self.assertEqual(len(self.calls()), 1)

    def test_offline_and_explicit_methods_have_no_hidden_calls(self):
        client = self.client(mode="echo")
        self.assertEqual(client.contract().payload()["argv"], ["--agent", "agent", "contract"])
        self.assertEqual(
            client.workflow_validate({}).payload()["argv"],
            ["--agent", "agent", "workflow", "validate", "--file", "-"],
        )
        self.assertEqual(
            client.workflow_explain({}).payload()["argv"],
            ["--agent", "agent", "workflow", "explain", "--file", "-"],
        )
        result = client.apply(PREPARED, context(), no_wait=True)
        payload = result.payload()
        self.assertEqual(payload["input"], {"expected_context": context()})
        self.assertEqual(payload["argv"][-1], "--no-wait")
        self.assertEqual(client.save(context()).payload()["input"]["scope"], "project")
        self.assertEqual(client.get_operation(OPERATION).payload()["argv"][-3:], ["operation", "get", OPERATION])
        self.assertEqual(
            client.wait_operation(OPERATION, timeout_ms=0).payload()["argv"][-5:],
            ["operation", "wait", OPERATION, "--timeout-ms", "0"],
        )
        self.assertEqual(len(self.calls()), 7)
        self.assertFalse(any("ack" in call["argv"] for call in self.calls()))

    def test_invalid_inputs_fail_before_process_start(self):
        client = self.client()
        for body in ({"number": float("nan")}, {"number": float("inf")}, {"large": "x" * MAX_INPUT_BYTES}, []):
            with self.subTest(body_type=type(body).__name__), self.assertRaises(InputError):
                client.request(body)
        for keywords in ({"timeout_ms": True}, {"timeout_ms": -1}, {"timeout_ms": 30001},
                         {"no_wait": True, "timeout_ms": 1}):
            with self.subTest(keywords=keywords), self.assertRaises(InputError):
                client.request({}, **keywords)
        with self.assertRaises(InputError):
            Target(instance=HOST, session=HOST)
        with self.assertRaises(InputError):
            Target(session=HOST, source="saved")
        with self.assertRaises(InputError):
            self.client(target=Target(project="/literal.cell")).apply(PREPARED, context())
        self.assertEqual(self.calls(), [])

    def test_read_json_rejects_duplicate_nonfinite_invalid_utf8_and_non_regular(self):
        path = self.root / "request.json"
        for data in (b'{"x":1,"x":2}', b'{"x":NaN}', b'{"x":1e9999}', b'{"x":"\xff"}', b'{}{}'):
            path.write_bytes(data)
            with self.subTest(data=data), self.assertRaises(InputError):
                read_json(path)
        path.write_bytes(b'{"x":1}')
        with self.assertRaises(InputError):
            read_json(path, max_bytes=2)
        self.assertEqual(read_json(path), {"x": 1})
        fifo = self.root / "input.fifo"
        os.mkfifo(fifo)
        with self.assertRaises(InputError):
            read_json(fifo)
        self.assertEqual(self.calls(), [])

    def test_strict_output_validation_retains_bytes_and_diagnostics(self):
        invalid = [
            b'{"schema_id":"cell.agent_reply","schema_id":"cell.agent_reply"}',
            b'{"value":NaN}', b'{"value":1e9999}', b"\xff", b"{}\n{}",
            encode({"schema_id": "unknown", "schema_version": 1}),
        ]
        for field, value in (
            ("schema_version", True), ("schema_version", 1.0), ("schema_version", 2),
            ("completion", "okay"), ("effect", []), ("delivery", "summary"),
            ("exit_code", True), ("exit_code", 1), ("next_actions", ["retry_write"]),
            ("source", "newest"),
        ):
            reply = agent()
            reply[field] = value
            invalid.append(encode(reply))
        extra = agent()
        extra["added"] = True
        invalid.append(encode(extra))
        for raw in invalid:
            with self.subTest(raw=raw[:100]):
                result = self.client(raw, stderr=b"\xff diagnostic preserved").request({})
                self.assertEqual(result.failure.kind, "invalid_output")
                self.assertEqual(result.stdout, raw)
                self.assertEqual(result.stderr, b"\xff diagnostic preserved")
                self.assertIsNone(result.reply)
                with self.assertRaises(ResultError):
                    result.require_complete()

    def test_deep_json_fails_before_result_copying_and_preserves_all_streams(self):
        raw = encode(agent()).replace(b'{"ok":true}', b'{"deep":' + b"[" * 600 + b"0" + b"]" * 600 + b"}")
        result = self.client(raw, stderr=b"original stderr").request({})
        self.assertEqual(result.failure.kind, "invalid_output")
        self.assertIn("depth", result.failure.message)
        record = result.as_record()
        self.assertIsNone(record["envelope"])
        self.assertEqual(base64.b64decode(record["stdout_base64"]), raw)
        self.assertEqual(base64.b64decode(record["stderr_base64"]), b"original stderr")
        self.assertEqual(record["process_returncode"], 0)
        path = self.root / "deep-failure-record.json"
        path.write_bytes(encode(record))
        imported = self.client().read_result(path)
        self.assertIsNone(imported.returncode)
        self.assertEqual(imported.recorded_process_returncode, 0)
        self.assertEqual(imported.stdout, raw)
        self.assertEqual(imported.failure, result.failure)

    def test_full_receipt_classifications_and_nonzero_exits_are_not_rewritten(self):
        accepted_raw = completed({
            "command_id": "projectcmd:original", "status": "accepted_in_session",
            "changes": [{"retain": "full Diff"}], "from": context(6)["author_cursor"],
            "to": context()["author_cursor"], "published_revision": 4,
        })
        variants = [
            agent(accepted_raw, effect="accepted_in_session", intent="edit", operation=OPERATION),
            agent(
                completed({"command_id": "projectcmd:save", "status": "applied",
                           "result_body_omitted": True, "wire_error": "result_body_unavailable"}),
                code=1, completion="failed", effect="published", delivery="body_unavailable",
                intent="save", operation=OPERATION,
            ),
            agent(
                {"operation": OPERATION, "receipt": {"state": "pending"}},
                code=7, completion="pending", effect="unknown", delivery="unavailable",
                intent="edit", operation=OPERATION,
            ),
            agent(
                {"error": {"code": "transport", "message": "lost without operation"}},
                code=6, completion="unknown", effect="unknown", delivery="unavailable", intent="edit",
            ),
            agent(
                {"operation": OPERATION, "receipt": {"state": "acknowledged", "summary": {"status": "applied"}}},
                effect="published", delivery="acknowledged_summary", intent="observe", operation=OPERATION,
            ),
            agent(
                {"operation": OPERATION, "acknowledged": True},
                delivery="release_acknowledgement", intent="release", operation=OPERATION,
            ),
        ]
        for reply in variants:
            with self.subTest(delivery=reply["delivery"], completion=reply["completion"]):
                result = self.client(reply, code=reply["exit_code"]).request({})
                self.assertIsNone(result.failure)
                self.assertEqual(result.reply, reply)
                self.assertEqual(result.value, reply["result"])
                self.assertEqual(result.returncode, reply["exit_code"])
                if reply["delivery"] != "full":
                    with self.assertRaises(ResultError):
                        result.require_complete()
        successful = self.client(variants[0]).request({})
        self.assertEqual(successful.require_complete().payload(), accepted_raw["receipt"]["result"])
        with self.assertRaises(ResultError):
            successful.continuation_context()
        mutated = successful.value
        mutated["receipt"]["result"]["changes"].clear()
        self.assertEqual(successful.value["receipt"]["result"]["changes"], [{"retain": "full Diff"}])

    def test_original_failed_receipt_is_complete_but_task_is_not_successful(self):
        raw = {"operation": OPERATION, "receipt": {
            "state": "failed", "error": {"code": "permission_denied", "message": "denied"},
        }}
        client = self.client(agent(raw, code=3, completion="failed", operation=OPERATION), code=3)
        result = client.get_operation(OPERATION)
        result.require_complete()
        with self.assertRaises(ResultError):
            result.require_success()
        with self.assertRaises(ResultError):
            result.payload()
        original = result.original_results()[0]
        original.require_complete()
        self.assertEqual(original.value, raw)

    def test_legacy_aggregates_preserve_successful_prefix_and_step_profiles(self):
        accepted = completed({"command_id": "projectcmd:a", "status": "accepted_in_session"})
        step_agent = agent(accepted, intent="edit", effect="accepted_in_session", operation=OPERATION)
        del step_agent["result"]
        value = {"workflow": {
            "status": "stopped", "successful_prefix": 1, "stopped_at": 1,
            "not_started": [{"index": 2, "id": "not-sent"}], "exit_code": 7,
            "steps": [
                {"index": 0, "id": "edit", "dispatched": True, "exit_code": 0,
                 "value": accepted, "agent": step_agent},
                {"index": 1, "id": "save", "dispatched": True, "exit_code": 7,
                 "value": {"operation": SECOND_OPERATION, "receipt": {"state": "pending"}}},
            ],
        }}
        result = self.client(legacy(value), code=7).workflow_run({})
        self.assertIsNone(result.failure)
        self.assertEqual(result.value, value)
        self.assertEqual(result.derived_operations(), (OPERATION, SECOND_OPERATION))
        result.original_results()[0].require_complete()
        with self.assertRaises(ResultError):
            result.require_complete()
        with self.assertRaises(ResultError):
            result.require_success()
        recovery = {"workflow": {
            "status": "reconciliation_required", "observations": [
                {"operation": OPERATION, "exit_code": 0, "original": accepted},
            ], "continuation_allowed": False, "replay_safe": False, "not_observed": 0,
        }}
        recovered = self.client(legacy(recovery), code=7).workflow_recover({"operations": [OPERATION]})
        self.assertIsNone(recovered.failure)
        self.assertFalse(recovered.value["workflow"]["continuation_allowed"])
        with self.assertRaises(ResultError):
            recovered.require_complete()
        batch = {"batch": {"status": "completed", "exit_code": 0, "steps": []}}
        self.client(legacy(batch)).batch({}).require_success()
        wrong = copy.deepcopy(value)
        wrong["workflow"]["exit_code"] = 0
        self.assertEqual(self.client(legacy(wrong), code=7).workflow_run({}).failure.kind, "invalid_output")

    def test_serve_stream_and_wrong_profile_are_rejected_without_autodetection(self):
        event = encode(legacy({"event": "session_started", "session": {"instance": HOST}}))
        for raw in (event, event + encode(legacy({"event": "session_stopped"}))):
            result = self.client(raw).batch({})
            self.assertEqual(result.failure.kind, "invalid_output")
            self.assertEqual(result.stdout, raw)
        self.assertEqual(self.client(legacy({"ok": True})).request({}).failure.kind, "invalid_output")
        self.assertEqual(self.client(agent()).workflow_run({}).failure.kind, "invalid_output")

    def test_query_helpers_use_existing_coverage_and_never_fetch_more_pages(self):
        first = {
            "context": context(), "document_revision": 9, "nodes": [{"label": "first"}],
            "coverage": {"nodes_complete": False}, "next_cursor": "cursor-1",
        }
        second = {
            "context": context(), "document_revision": 9, "nodes": [{"label": "second"}],
            "coverage": {"nodes_complete": False}, "next_cursor": None,
        }
        raw = {"pages": [completed(first), completed(second, SECOND_OPERATION)],
               "context": context(), "coverage": {"complete": True}, "continuation_cursor": None}
        result = self.client(agent(raw)).query({"pagination": {"max_pages": 16}})
        self.assertEqual(result.query_pages(), (first, second))
        self.assertEqual(result.query_nodes(), ({"label": "first"}, {"label": "second"}))
        self.assertEqual(result.value, raw)
        self.assertEqual(len(self.calls()), 1)
        partial = copy.deepcopy(raw)
        partial["coverage"]["complete"] = False
        partial["continuation_cursor"] = "still-more"
        result = self.client(agent(partial)).query({})
        with self.assertRaises(ResultError):
            result.query_nodes()
        self.assertEqual(len(result.query_nodes(require_complete=False)), 2)
        local = copy.deepcopy(raw)
        local["pages"] = [first, second]
        local_result = self.client(agent(local), target=Target(project="/explicit.cell")).query({})
        self.assertEqual(len(local_result.query_nodes()), 2)

    def test_ack_requires_consumption_complete_result_and_exact_client(self):
        raw = completed({"ok": True})
        client = self.client(agent(raw, operation=OPERATION))
        result = client.query({})
        with self.assertRaises(InputError):
            client.release(result)
        other = self.client(agent(raw, operation=OPERATION))
        with self.assertRaises(ResultError):
            other.release(result, consumed=True)
        count = len(self.calls())
        client.release(result, consumed=True)
        self.assertEqual(len(self.calls()), count + 1)
        self.assertEqual(self.calls()[-1]["argv"][-3:], ["operation", "ack", OPERATION])
        for completion, delivery in (("pending", "unavailable"), ("unknown", "unavailable"),
                                     ("succeeded", "acknowledged_summary"), ("failed", "body_unavailable")):
            reply = agent(raw, code=7 if completion in ("pending", "unknown") else 1,
                          completion=completion, delivery=delivery, operation=OPERATION)
            scoped = self.client(reply, code=reply["exit_code"])
            unsafe = scoped.get_operation(OPERATION)
            count = len(self.calls())
            with self.assertRaises(ResultError):
                scoped.release(unsafe, consumed=True)
            self.assertEqual(len(self.calls()), count)

    def test_a4_task_unknown_retains_primary_and_secondary_operation_delivery(self):
        primary = completed({"run": "run:original", "state": "running", "author_history_changed": False})
        secondary = completed({"run": "run:original", "state": "running"}, SECOND_OPERATION)
        primary.update({
            "operation_evidence": {
                "completion": "succeeded", "effect": "not_applicable", "delivery": "full",
                "exit_code": 0, "operation": OPERATION,
                "scope": "original operation only; independent of task assertions",
            },
            "observations": [secondary],
            "run_observation": {"cursor": {"next_output": 10}, "complete": False,
                                "output": [{"channel": "screen", "text": "same"},
                                           {"channel": "console", "text": "same"}]},
            "run_check": {"assertions_met": False, "runtime_healthy": True},
            "error": {"code": "unknown", "message": "observation budget expired"},
        })
        client = self.client(agent(primary, code=7, completion="unknown", effect="unknown",
                                   delivery="unavailable", operation=OPERATION, intent="observe"), code=7)
        result = client.check({"run": "run:original", "assertions": []})
        result.require_complete()
        with self.assertRaises(ResultError):
            result.require_success()
        self.assertEqual(result.payload()["run"], "run:original")
        self.assertEqual(result.value["run_check"], {"assertions_met": False, "runtime_healthy": True})
        self.assertEqual(len(result.value["run_observation"]["output"]), 2)
        originals = result.original_results()
        self.assertEqual([item.operation for item in originals], [OPERATION, SECOND_OPERATION])
        for original in originals:
            original.require_complete()
            client.release_operation(original, consumed=True)
        self.assertEqual([call["argv"][-1] for call in self.calls()[1:]], [OPERATION, SECOND_OPERATION])
        wrong = copy.deepcopy(primary)
        wrong["operation_evidence"]["operation"] = SECOND_OPERATION
        invalid = self.client(agent(wrong, code=7, completion="unknown", delivery="unavailable"), code=7).check({})
        with self.assertRaises(ResultError):
            invalid.require_complete()

    def test_review_import_is_not_live_ack_authority_and_never_implicitly_applies(self):
        original = completed({
            "prepared": PREPARED, "context": context(),
            "review": {"complete_diff": True, "changes": [{"original": "full"}]},
        })
        path = self.root / "reviewed-plan.json"
        path.write_bytes(encode(agent(original, intent="prepare", operation=OPERATION)))
        client = self.client(mode="echo")
        reviewed = client.read_result(path)
        self.assertTrue(reviewed.imported)
        self.assertIsNone(reviewed.returncode)
        self.assertEqual(reviewed.payload()["review"]["changes"], [{"original": "full"}])
        self.assertEqual(self.calls(), [])
        with self.assertRaises(InputError):
            client.apply_reviewed_plan(reviewed)
        with self.assertRaises(ResultError):
            client.release(reviewed, consumed=True)
        other = self.client(mode="echo", target=Target(session="different-host"))
        with self.assertRaises(ResultError):
            other.apply_reviewed_plan(reviewed, explicit_reviewed=True)
        self.assertEqual(self.calls(), [])
        result = client.apply_reviewed_plan(reviewed, explicit_reviewed=True, no_wait=True)
        self.assertEqual(result.payload()["input"], {"expected_context": context()})
        self.assertIn(PREPARED, result.payload()["argv"])
        self.assertEqual(result.payload()["argv"][-1], "--no-wait")
        self.assertEqual(len(self.calls()), 1)

    def test_record_roundtrip_validates_streams_and_keeps_imported_authority_separate(self):
        original = completed({
            "prepared": PREPARED, "context": context(),
            "review": {"complete_diff": True, "changes": [{"text": "中文 retained"}]},
        })
        client = self.client(agent(original, intent="prepare", operation=OPERATION), stderr=b"\xffdiagnostic")
        live = client.plan({})
        path = self.root / "plan-record.json"
        path.write_bytes(encode(live.as_record()))
        imported = client.read_result(path)
        self.assertEqual(imported.envelope, live.envelope)
        self.assertEqual(imported.stdout, live.stdout)
        self.assertEqual(imported.stderr, live.stderr)
        self.assertEqual(imported.stdin, live.stdin)
        self.assertEqual(imported.argv, live.argv)
        self.assertIsNone(imported.returncode)
        self.assertEqual(imported.recorded_process_returncode, 0)
        self.assertTrue(imported.imported)
        with self.assertRaises(ResultError):
            client.release(imported, consumed=True)
        path.write_bytes(encode(imported.as_record()))
        again = client.read_result(path)
        self.assertEqual(again.recorded_process_returncode, 0)
        self.assertEqual(again.stdout, live.stdout)
        self.assertEqual(len(self.calls()), 1)
        # Imported original records remain suitable for an explicitly reviewed,
        # Host-checked apply; importing alone grants neither freshness nor ACK.
        client.apply_reviewed_plan(again, explicit_reviewed=True)
        self.assertEqual(len(self.calls()), 2)
        self.assertIn("apply", self.calls()[-1]["argv"])

    def test_record_tampering_and_claimed_process_mismatch_are_rejected(self):
        client = self.client(agent(completed({"value": 1}), operation=OPERATION))
        original = client.query({}).as_record()
        mutations = []
        for key, value in (
            ("stdout_base64", "%%%"), ("stderr_base64", "字"), ("process_returncode", 1),
            ("recorded_process_returncode", 7), ("stdout_truncated", True),
            ("imported", 1), ("profile", "legacy"), ("duration_seconds", -1),
            ("stdin_base64", "%%%"), ("argv_base64", []),
            ("argv_base64", ["AA=="]),
        ):
            changed = copy.deepcopy(original)
            changed[key] = value
            mutations.append(changed)
        changed = copy.deepcopy(original)
        changed["envelope"]["result"]["receipt"]["result"]["value"] = True
        mutations.append(changed)
        changed = copy.deepcopy(original)
        changed["envelope"]["result"]["receipt"]["result"]["value"] = 1.0
        mutations.append(changed)
        changed = copy.deepcopy(original)
        changed["extra"] = "unmanaged"
        mutations.append(changed)
        path = self.root / "tampered.json"
        for record in mutations:
            path.write_bytes(encode(record))
            with self.subTest(keys=record.keys()), self.assertRaises((InputError, ValueError)):
                client.read_result(path)
        self.assertEqual(len(self.calls()), 1)

    def test_stdin_and_argv_archive_budgets_are_not_dispatch_proofs(self):
        client = self.client()
        result = client.request({"method": "apply", "already_reviewed": "caller-data"}, no_wait=True)
        record = result.as_record()
        self.assertEqual(
            json.loads(base64.b64decode(record["stdin_base64"])),
            {"method": "apply", "already_reviewed": "caller-data"},
        )
        self.assertEqual(len(self.calls()), 1, "client must never replay a request or emit implicit ACK")
        path = self.root / "input-budget-record.json"
        for key, value in (
            ("stdin_base64", base64.b64encode(b"x" * (MAX_INPUT_BYTES + 1)).decode()),
            ("argv_base64", [base64.b64encode(b"x" * 65536).decode()]),
        ):
            changed = copy.deepcopy(record)
            changed[key] = value
            path.write_bytes(encode(changed))
            with self.subTest(field=key), self.assertRaises(InputError):
                client.read_result(path)
        path.write_bytes(encode(record))
        imported = client.read_result(path)
        self.assertTrue(imported.imported)
        self.assertIsNone(imported.returncode)
        self.assertEqual(imported.stdin, result.stdin)
        self.assertEqual(len(self.calls()), 1)

    def test_record_file_budget_accounts_for_base64_and_envelope_expansion(self):
        raw = encode(agent(completed({
            "prepared": PREPARED, "context": context(),
            "review": {"complete_diff": True, "text": "x" * 1800},
        }), intent="prepare", operation=OPERATION))
        client = self.client(raw, max_stdout_bytes=len(raw), max_stderr_bytes=128)
        result = client.plan({})
        result.require_complete()
        path = self.root / "larger-than-stdout-record.json"
        path.write_bytes(encode(result.as_record()))
        self.assertGreater(path.stat().st_size, len(raw))
        self.assertEqual(client.read_result(path).stdout, raw)
        smaller = self.client(max_stdout_bytes=len(raw) - 1, max_stderr_bytes=128)
        with self.assertRaises(InputError):
            smaller.read_result(path)

    def test_watchdog_preserves_partial_bytes_and_does_not_terminate_a_host(self):
        host = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(30)"])
        try:
            result = self.client(mode="sleep", watchdog_seconds=0.15).request({"method": "apply"}, no_wait=True)
            self.assertEqual(result.failure.kind, "timeout")
            self.assertTrue(result.failure.process_started)
            self.assertEqual(result.stdout, b'{"operation":"partial-original"')
            self.assertEqual(result.stderr, b"still waiting on original request\n")
            self.assertIsNone(result.envelope)
            self.assertLess(result.duration_seconds, 3.0)
            self.assertIsNone(host.poll(), "SDK must signal only the CLI subprocess")
            self.assertEqual(len(self.calls()), 1)
        finally:
            host.terminate()
            host.wait(timeout=5)

    def test_both_output_limits_stop_only_one_invocation_and_keep_exact_prefixes(self):
        for name in ("stdout", "stderr"):
            with self.subTest(stream=name):
                result = self.client(
                    mode=f"{name}_flood", max_stdout_bytes=4096,
                    max_stderr_bytes=2048, watchdog_seconds=3,
                ).request({})
                self.assertEqual(result.failure.kind, f"{name}_limit")
                self.assertEqual(getattr(result, name), b"x" * (4096 if name == "stdout" else 2048))
                self.assertTrue(getattr(result, f"{name}_truncated"))
                self.assertIsNone(result.reply)
                self.assertLess(result.duration_seconds, 3)
        self.assertEqual(len(self.calls()), 2)

    def test_signal_and_launch_failures_preserve_local_uncertainty_without_fake_reply(self):
        signalled = self.client(mode="signal").request({})
        self.assertEqual(signalled.failure.kind, "invalid_output")
        self.assertEqual(signalled.returncode, -signal.SIGKILL)
        self.assertEqual(signalled.stdout, b"partial before signal")
        self.assertIsNone(signalled.reply)
        missing = Client(self.root / "does-not-exist", Target(session=HOST)).request({})
        self.assertEqual(missing.failure.kind, "launch_failed")
        self.assertFalse(missing.failure.process_started)
        self.assertIsNone(missing.returncode)

    def test_inherited_pipe_cannot_extend_watchdog_or_authorize_child_tree_signals(self):
        pid_file = self.root / "descendant.pid"
        child_pid = None
        try:
            result = self.client(
                mode="inherited_pipe", watchdog_seconds=0.3,
                env={"CELL_SDK_CHILD_PID": str(pid_file)},
            ).request({})
            child_pid = int(pid_file.read_text())
            self.assertEqual(result.failure.kind, "timeout")
            self.assertEqual(result.returncode, 0)
            self.assertEqual(result.stdout, encode(agent()))
            self.assertLess(result.duration_seconds, 3)
            os.kill(child_pid, 0)
        finally:
            if child_pid is not None:
                try:
                    os.kill(child_pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass


if __name__ == "__main__":
    unittest.main()
