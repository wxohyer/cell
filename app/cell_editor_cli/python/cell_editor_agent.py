"""Thin standard-library client for the installed Cell Editor CLI (Python 3.9+).

The CLI owns commands, pagination, effect/durability classification and workflows.
This module only invokes it, validates its output and retains the original evidence.
It never retries, acknowledges, saves, reviews a plan or starts a Host implicitly.
Raw request/batch retain the explicit original protocol, including caller-declared
ACK. The consumed-result guard belongs to the release convenience API; it is not
Host authority, and all requests still pass the original Host authorization.
Native subprocess I/O is supported on macOS/Linux. Foreground ``session serve``
JSONL is deliberately outside this single-invocation client.
"""

import base64
import copy
import json
import math
import os
import selectors
import stat
import subprocess
import time
from dataclasses import dataclass, field
from types import MappingProxyType
from typing import Any, Mapping, Optional, Tuple


MAX_INPUT_BYTES = 4 * 1024 * 1024
MAX_ARGV_BYTES = 64 * 1024
DEFAULT_STDOUT_BYTES = 128 * 1024 * 1024
DEFAULT_STDERR_BYTES = 1024 * 1024
DEFAULT_WATCHDOG_SECONDS = 360.0
MAX_JSON_DEPTH = 128
AGENT_SCHEMA = "cell.agent_reply"
CLI_SCHEMA = "cell.automation_cli_reply"

_ENUMS = {
    "intent": {"read", "prepare", "edit", "save", "control", "observe", "release", "unknown"},
    "completion": {"succeeded", "failed", "pending", "unknown"},
    "effect": {"not_applicable", "none", "accepted_in_session", "published", "unknown"},
    "delivery": {
        "full", "body_unavailable", "acknowledged_summary",
        "release_acknowledgement", "unavailable",
    },
}
_NEXT_ACTIONS = {
    "observe_original", "recover_session", "replan", "readback", "consume_then_release",
}
_AGENT_FIELDS = {
    "schema_id", "schema_version", "intent", "completion", "effect", "delivery",
    "exit_code", "operation", "source", "durability", "next_actions", "result",
}
_UNCERTAIN = {"unknown", "pending", "recovery_required", "faulted_session"}
_UNCERTAIN_DIAGNOSTICS = _UNCERTAIN | {"storage_unavailable", "transport"}


class InputError(ValueError):
    """Invalid local input. No subprocess has been started for this call."""


class ResultError(RuntimeError):
    """An explicit consumption check failed; ``result`` retains all evidence."""

    def __init__(self, message, result):
        super().__init__(message)
        self.result = result


@dataclass(frozen=True)
class InvocationFailure:
    """Local process/delivery failure, not a fabricated Host or Core outcome."""

    kind: str
    message: str
    process_started: bool


def _positive_int(value, name):
    if type(value) is not int or value <= 0:
        raise InputError(f"{name} must be a positive integer")
    return value


def _text(value, name):
    if not isinstance(value, str) or not value or "\0" in value:
        raise InputError(f"{name} must be a nonempty string without NUL")
    return value


def _native_path(value, name):
    try:
        value = os.fspath(value)
    except TypeError as error:
        raise InputError(f"{name} must be a native filesystem path") from error
    if not value or (b"\0" in value if isinstance(value, bytes) else "\0" in value):
        raise InputError(f"{name} must be nonempty and contain no NUL")
    return value


def _unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key: {key[:80]!r}")
        result[key] = value
    return result


def _nonfinite(value):
    raise ValueError(f"non-finite JSON number: {value}")


def _finite_float(value):
    number = float(value)
    if not math.isfinite(number):
        raise ValueError("JSON number exceeds finite floating-point range")
    return number


def _json_bytes(data, *, max_depth=MAX_JSON_DEPTH):
    try:
        result = json.loads(
            data.decode("utf-8"),
            object_pairs_hook=_unique_object,
            parse_constant=_nonfinite,
            parse_float=_finite_float,
        )
        # The JSON decoder can accept a deeper tree than defensive copying can
        # safely traverse. Enforce the original CLI transport depth budget here,
        # before declaring a result decoded; memory is O(depth), not O(nodes).
        stack = [(iter((result,)), 0)]
        while stack:
            iterator, depth = stack[-1]
            try:
                item = next(iterator)
            except StopIteration:
                stack.pop()
                continue
            if isinstance(item, (dict, list)):
                if depth >= max_depth:
                    raise ValueError(f"JSON container depth exceeds {max_depth}")
                stack.append((iter(item.values() if isinstance(item, dict) else item), depth + 1))
        return result
    except (UnicodeError, ValueError, RecursionError, OverflowError) as error:
        raise ValueError(f"invalid strict UTF-8 JSON: {error}") from error


def _read_bytes(path, maximum):
    _positive_int(maximum, "max_bytes")
    path = _native_path(path, "path")
    # O_NONBLOCK prevents a user-selected FIFO from blocking before fstat.
    descriptor = os.open(path, os.O_RDONLY | getattr(os, "O_NONBLOCK", 0))
    with os.fdopen(descriptor, "rb") as source:
        metadata = os.fstat(source.fileno())
        if not stat.S_ISREG(metadata.st_mode):
            raise InputError("JSON input must be a regular file")
        if metadata.st_size > maximum:
            raise InputError(f"JSON file exceeds {maximum} bytes")
        data = source.read(maximum + 1)
        if len(data) > maximum:
            raise InputError(f"JSON file exceeds {maximum} bytes")
        return data


def read_json(path, max_bytes=MAX_INPUT_BYTES):
    """Read one bounded strict JSON document; never silently accept duplicates/NaN."""
    try:
        return _json_bytes(_read_bytes(path, max_bytes))
    except (OSError, ValueError) as error:
        raise InputError(str(error)) from error


def _encode_input(body):
    if body is None:
        return b""
    if not isinstance(body, dict):
        raise InputError("CLI input must be a JSON object")
    try:
        # Round-trip our actual bytes as well: JSON keys must be strings, and
        # Python's mixed int/string mapping keys must not create duplicate keys.
        data = json.dumps(body, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode("utf-8")
        if len(data) > MAX_INPUT_BYTES:
            raise InputError("CLI stdin exceeds the 4 MiB input budget")
        _json_bytes(data)
        return data
    except (TypeError, ValueError, UnicodeError, RecursionError, OverflowError) as error:
        raise InputError(f"invalid CLI JSON input: {error}") from error


@dataclass(frozen=True)
class Target:
    """An explicit immutable selector. No discovery, mode fallback or writer launch."""

    instance: Optional[str] = None
    session: Optional[str] = None
    project: Any = None
    source: Optional[str] = None

    def __post_init__(self):
        if sum(value is not None for value in (self.instance, self.session, self.project)) != 1:
            raise InputError("select exactly one instance, session or project")
        if self.instance is not None:
            _text(self.instance, "instance")
        if self.session is not None:
            _text(self.session, "session")
        if self.project is not None:
            object.__setattr__(self, "project", _native_path(self.project, "project"))
        if self.source is not None and (self.project is None or self.source not in ("author", "saved")):
            raise InputError("source author/saved is only valid with a project path")

    @property
    def host(self):
        return self.instance if self.instance is not None else self.session

    def arguments(self):
        if self.instance is not None:
            return ["--instance", self.instance]
        if self.session is not None:
            return ["--session", self.session]
        result = ["--project", self.project]
        if self.source is not None:
            result += ["--source", self.source]
        return result


def _exit(value):
    return type(value) is int and 0 <= value <= 255


def _validate_agent(value, *, nested=False):
    if not isinstance(value, dict):
        raise ValueError("Agent reply must be an object")
    expected = _AGENT_FIELDS - ({"result"} if nested else set())
    if set(value) != expected:
        raise ValueError("Agent reply fields do not match v1")
    if value["schema_id"] != AGENT_SCHEMA or type(value["schema_version"]) is not int or value["schema_version"] != 1:
        raise ValueError("unsupported Agent reply schema/version")
    for key, allowed in _ENUMS.items():
        if not isinstance(value[key], str) or value[key] not in allowed:
            raise ValueError(f"invalid Agent {key}")
    if not _exit(value["exit_code"]):
        raise ValueError("invalid Agent exit_code")
    if value["operation"] is not None and (not isinstance(value["operation"], str) or not value["operation"]):
        raise ValueError("invalid Agent operation")
    if value["source"] is not None and not isinstance(value["source"], dict):
        raise ValueError("Agent source must be an object or null")
    if not isinstance(value["durability"], dict):
        raise ValueError("Agent durability must be an object")
    if not isinstance(value["next_actions"], list) or any(
        not isinstance(action, str) or action not in _NEXT_ACTIONS for action in value["next_actions"]
    ):
        raise ValueError("invalid Agent next_actions")


def _validate_aggregate(value, returncode):
    if not isinstance(value, dict):
        return
    if "event" in value:
        raise ValueError("serve lifecycle JSONL is not a single-result invocation")
    for name in ("workflow", "batch"):
        if name not in value:
            continue
        aggregate = value[name]
        if (
            not isinstance(aggregate, dict)
            or not isinstance(aggregate.get("status"), str)
            or aggregate["status"] not in {"completed", "stopped", "rejected", "reconciliation_required"}
        ):
            raise ValueError(f"invalid {name} aggregate")
        if "exit_code" in aggregate:
            if not _exit(aggregate["exit_code"]) or (
                returncode is not None and aggregate["exit_code"] != returncode
            ):
                raise ValueError(f"{name} exit_code differs from process status")
        steps = aggregate.get("steps", [])
        if not isinstance(steps, list) or len(steps) > 64:
            raise ValueError(f"invalid {name} step collection")
        for step in steps:
            if not isinstance(step, dict) or not _exit(step.get("exit_code")):
                raise ValueError(f"invalid {name} step")
            if "agent" in step:
                _validate_agent(step["agent"], nested=True)


def _decode(data, returncode, expected_profile=None):
    value = _json_bytes(data)
    if not isinstance(value, dict):
        raise ValueError("CLI reply must be one JSON object")
    if value.get("schema_id") == AGENT_SCHEMA:
        _validate_agent(value)
        profile = "agent"
        if returncode is not None and value["exit_code"] != returncode:
            raise ValueError("Agent exit_code differs from process status")
    elif value.get("schema_id") == CLI_SCHEMA:
        if set(value) != {"schema_id", "schema_version", "value"} or (
            type(value["schema_version"]) is not int or value["schema_version"] != 1
        ):
            raise ValueError("CLI reply fields/version do not match v1")
        profile = "legacy"
        _validate_aggregate(value["value"], returncode)
    else:
        raise ValueError("unsupported CLI output schema")
    if expected_profile is not None and profile != expected_profile:
        raise ValueError("CLI returned a different output profile than requested")
    return value, profile


def _same_json(left, right):
    """JSON value equality with bool/int and int/float types kept distinct."""
    if type(left) is not type(right):
        return False
    if isinstance(left, dict):
        return left.keys() == right.keys() and all(_same_json(left[key], right[key]) for key in left)
    if isinstance(left, list):
        return len(left) == len(right) and all(_same_json(a, b) for a, b in zip(left, right))
    return left == right


def _record_bytes(value, name, maximum):
    encoded = value.get(name)
    if not isinstance(encoded, str) or len(encoded) > ((maximum + 2) // 3) * 4:
        raise InputError(f"record {name} exceeds its byte budget or is not base64 text")
    try:
        data = base64.b64decode(encoded.encode("ascii"), validate=True)
    except (UnicodeError, ValueError) as error:
        raise InputError(f"invalid record {name}") from error
    if len(data) > maximum or base64.b64encode(data).decode("ascii") != encoded:
        raise InputError(f"record {name} exceeds its budget or is noncanonical base64")
    return data


def _operation(value):
    if not isinstance(value, dict):
        return None
    operation = value.get("operation")
    if operation is None and isinstance(value.get("error"), dict):
        operation = value["error"].get("operation")
    return operation if isinstance(operation, str) and operation else None


def _receipt_payload(value):
    if isinstance(value, dict) and "receipt" in value:
        receipt = value["receipt"]
        if not isinstance(receipt, dict) or receipt.get("state") != "completed" or "result" not in receipt:
            raise ValueError("no complete original receipt payload")
        return receipt["result"]
    return value


def _incomplete_markers(value):
    """Inspect protocol result positions only, never nested author properties."""
    if not isinstance(value, dict):
        return False
    candidates = [value]
    receipt = value.get("receipt")
    if isinstance(receipt, dict) and isinstance(receipt.get("result"), dict):
        candidates.append(receipt["result"])
    for item in tuple(candidates):
        if isinstance(item.get("command"), dict):
            candidates.append(item["command"])
    for item in candidates:
        if (
            item.get("result_body_omitted") is True
            or item.get("wire_error") == "result_body_unavailable"
            or item.get("complete_diff") is False
        ):
            return True
        status = item.get("status")
        if isinstance(status, str) and status in _UNCERTAIN:
            return True
        diagnostics = item.get("diagnostics")
        if isinstance(diagnostics, list) and any(
            isinstance(diagnostic, dict) and isinstance(diagnostic.get("code"), str)
            and diagnostic["code"] in _UNCERTAIN_DIAGNOSTICS
            for diagnostic in diagnostics
        ):
            return True
    return False


def _operation_evidence(value):
    if not isinstance(value, dict) or "operation_evidence" not in value:
        return None
    evidence = value["operation_evidence"]
    if not isinstance(evidence, dict) or set(evidence) != {
        "completion", "effect", "delivery", "exit_code", "operation", "scope",
    }:
        raise ValueError("invalid original-operation evidence")
    for key in ("completion", "effect", "delivery"):
        if not isinstance(evidence[key], str) or evidence[key] not in _ENUMS[key]:
            raise ValueError("invalid original-operation evidence enum")
    if not _exit(evidence["exit_code"]) or evidence["operation"] != _operation(value):
        raise ValueError("original-operation evidence does not match its original operation")
    if evidence["scope"] != "original operation only; independent of task assertions":
        raise ValueError("unknown original-operation evidence scope")
    return evidence


@dataclass(frozen=True)
class OriginalResult:
    """One original operation, including errors; no synthesized Agent classification."""

    _value: Any = field(repr=False)
    _parent: Any = field(repr=False)
    location: str = ""
    _evidence: Any = field(default=None, repr=False)

    @property
    def value(self):
        return copy.deepcopy(self._value)

    @property
    def operation(self):
        return _operation(self._value)

    @property
    def evidence(self):
        return copy.deepcopy(self._evidence)

    def require_complete(self):
        self._parent._require_decoded()
        if _incomplete_markers(self._value):
            raise ResultError("original operation has unavailable or uncertain result evidence", self)
        receipt = self._value.get("receipt") if isinstance(self._value, dict) else None
        if not isinstance(receipt, dict):
            raise ResultError("original operation has no complete receipt", self)
        if self._evidence is not None:
            if (
                self._evidence.get("completion") not in ("succeeded", "failed")
                or self._evidence.get("delivery") != "full"
                or self._evidence.get("operation") != self.operation
                or receipt.get("state") not in ("completed", "failed")
            ):
                raise ResultError("original operation evidence is not known and complete", self)
        elif receipt.get("state") != "completed" or "result" not in receipt or "error" in self._value:
            raise ResultError("consume a full classified original receipt before releasing it", self)
        if receipt.get("state") == "completed" and "result" not in receipt:
            raise ResultError("completed receipt is missing its original result", self)
        if receipt.get("state") == "failed" and not isinstance(receipt.get("error"), dict):
            raise ResultError("failed receipt is missing its original error", self)
        return self

    def payload(self):
        self.require_complete()
        try:
            return copy.deepcopy(_receipt_payload(self._value))
        except ValueError as error:
            raise ResultError(str(error), self) from error

    receipt_payload = payload


@dataclass(frozen=True)
class Result:
    """Immutable invocation evidence; JSON properties return defensive copies.

    ``failure`` describes local delivery, never a replacement Core result.
    Imported result files have ``returncode=None`` and cannot authorize ACK.
    ``require_complete`` checks original result delivery; ``require_success``
    additionally checks the task outcome. A4 task failure does not erase its
    independently complete original operation evidence.
    """

    stdout: bytes
    stderr: bytes
    returncode: Optional[int]
    failure: Optional[InvocationFailure]
    target: Optional[Target]
    duration_seconds: float
    stdout_truncated: bool = False
    stderr_truncated: bool = False
    imported: bool = False
    recorded_process_returncode: Optional[int] = None
    profile: Optional[str] = None
    _envelope: Any = field(default=None, repr=False)
    _owner: Any = field(default=None, repr=False, compare=False)
    # Supplied to this adapter, not proof that the CLI/Host received the bytes.
    # A bare imported output envelope has no input evidence (None).
    stdin: Optional[bytes] = field(default=None, repr=False)
    argv: Optional[Tuple[bytes, ...]] = field(default=None, repr=False)

    @property
    def envelope(self):
        return copy.deepcopy(self._envelope)

    @property
    def reply(self):
        return self.envelope if self.profile == "agent" else None

    @property
    def value(self):
        if self._envelope is None:
            return None
        return copy.deepcopy(self._envelope["result" if self.profile == "agent" else "value"])

    @property
    def process_returncode(self):
        return self.returncode

    def as_record(self):
        """Losslessly retain three-stream invocation evidence, including local failures.

        This is a caller-owned record, not another protocol envelope, trusted
        receipt, replay permission or durable deduplication journal.
        """
        return {
            "envelope": self.envelope,
            "process_returncode": self.returncode,
            "recorded_process_returncode": self.recorded_process_returncode,
            "local_failure": None if self.failure is None else {
                "kind": self.failure.kind,
                "message": self.failure.message,
                "process_started": self.failure.process_started,
            },
            "stdout_base64": base64.b64encode(self.stdout).decode("ascii"),
            "stderr_base64": base64.b64encode(self.stderr).decode("ascii"),
            "stdin_base64": None if self.stdin is None else base64.b64encode(self.stdin).decode("ascii"),
            "argv_base64": None if self.argv is None else [
                base64.b64encode(arg).decode("ascii") for arg in self.argv
            ],
            "stdout_truncated": self.stdout_truncated,
            "stderr_truncated": self.stderr_truncated,
            "imported": self.imported,
            "profile": self.profile,
            "duration_seconds": self.duration_seconds,
        }

    @property
    def declared_exit_code(self):
        if self.profile == "agent":
            return self._envelope["exit_code"]
        value = self._value()
        if isinstance(value, dict):
            for name in ("workflow", "batch"):
                if isinstance(value.get(name), dict):
                    return value[name].get("exit_code")
        return None

    @property
    def operation(self):
        if self.profile == "agent":
            return self._envelope["operation"]
        return _operation(self._value())

    @property
    def source(self):
        return copy.deepcopy(self._envelope["source"]) if self.profile == "agent" else None

    def _value(self):
        if self._envelope is None:
            return None
        return self._envelope["result" if self.profile == "agent" else "value"]

    def _require_decoded(self):
        if self.failure is not None or self._envelope is None:
            reason = self.failure.message if self.failure else "missing valid CLI output"
            raise ResultError(reason, self)

    def require_complete(self):
        self._require_decoded()
        value = self._value()
        try:
            evidence = _operation_evidence(value)
        except ValueError as error:
            raise ResultError(str(error), self) from error
        if evidence is not None:
            OriginalResult(value, self, "result", evidence).require_complete()
            return self
        if _incomplete_markers(value):
            raise ResultError("full original result is unavailable or uncertain", self)
        if self.profile == "agent":
            if self._envelope["completion"] not in ("succeeded", "failed") or self._envelope["delivery"] != "full":
                raise ResultError("Agent result delivery is not known and complete", self)
        else:
            originals = self.original_results()
            if any(
                isinstance(value, dict)
                and isinstance(value.get(name), dict)
                and value[name].get("status") == "reconciliation_required"
                for name in ("workflow", "batch")
            ):
                raise ResultError("workflow reconciliation does not authorize continuation", self)
            for original in originals:
                original.require_complete()
        return self

    def require_success(self):
        self._require_decoded()
        declared = self.declared_exit_code if self.imported else self.returncode
        if declared != 0:
            raise ResultError("task did not report successful completion", self)
        if self.profile == "agent" and (
            self._envelope["completion"] != "succeeded"
            or self._envelope["delivery"] in ("body_unavailable", "unavailable")
        ):
            raise ResultError("task did not report complete success", self)
        value = self._value()
        if isinstance(value, dict):
            for name in ("workflow", "batch"):
                if isinstance(value.get(name), dict) and value[name].get("status") != "completed":
                    raise ResultError("aggregate task did not complete", self)
        return self

    def payload(self):
        self.require_complete()
        try:
            return copy.deepcopy(_receipt_payload(self._value()))
        except ValueError as error:
            raise ResultError(str(error), self) from error

    receipt_payload = payload

    def context(self):
        """Return an original context, never refresh or construct one."""
        payload = self.payload()
        context = payload.get("context") if isinstance(payload, dict) else None
        if not isinstance(context, dict):
            raise ResultError("this result does not carry an original context", self)
        return copy.deepcopy(context)

    def continuation_context(self):
        """Return only the CLI's actual hint; operation get may have no such hint."""
        self.require_complete()
        value = self._value()
        context = value.get("continuation_context") if isinstance(value, dict) else None
        if not isinstance(context, dict):
            raise ResultError("no original continuation_context; SDK will not derive one", self)
        return copy.deepcopy(context)

    def query_pages(self):
        """Return complete page payloads without issuing requests or changing source."""
        self.require_success()
        value = self._value()
        if isinstance(value, dict) and isinstance(value.get("pages"), list):
            result = []
            for index, page in enumerate(value["pages"]):
                if isinstance(page, dict) and "receipt" in page:
                    payload = OriginalResult(page, self, f"pages/{index}").payload()
                elif isinstance(page, dict) and "error" not in page and not _incomplete_markers(page):
                    # Local read-only transport may return the formal projected
                    # view directly, with no long-lived operation to release.
                    payload = copy.deepcopy(page)
                else:
                    raise ResultError("query contains an incomplete original page", self)
                if not isinstance(payload, dict) or not isinstance(payload.get("nodes"), list):
                    raise ResultError("query page lacks its original nodes", self)
                result.append(payload)
            return tuple(result)
        payload = self.payload()
        if not isinstance(payload, dict) or not isinstance(payload.get("nodes"), list):
            raise ResultError("result is not an Agent node query", self)
        return (payload,)

    def query_nodes(self, require_complete=True):
        """Flatten existing CLI pages, retaining all source/coverage in ``value``."""
        if type(require_complete) is not bool:
            raise InputError("require_complete must be a bool")
        pages = self.query_pages()
        value = self._value()
        if require_complete:
            if isinstance(value, dict) and "pages" in value:
                coverage = value.get("coverage")
                complete = isinstance(coverage, dict) and coverage.get("complete") is True
            else:
                coverage = pages[0].get("coverage") if pages else None
                complete = isinstance(coverage, dict) and coverage.get("nodes_complete") is True
            if not complete:
                raise ResultError("CLI query coverage is incomplete; no unique/absent claim is permitted", self)
        nodes = []
        for page in pages:
            if not isinstance(page, dict) or not isinstance(page.get("nodes"), list):
                raise ResultError("a query page lacks its original nodes", self)
            nodes.extend(page["nodes"])
        return tuple(nodes)

    def original_results(self):
        """Expose explicit protocol receipt positions, never arbitrary recursive JSON.

        A4 observations, A1 pages/selector reads and workflow/batch step values
        remain separately consumable. This method neither ACKs nor classifies
        their effects; incomplete/unknown entries remain inspectable.
        """
        self._require_decoded()
        value = self._value()
        records = []
        if not isinstance(value, dict):
            return ()
        try:
            evidence = _operation_evidence(value)
        except ValueError as error:
            raise ResultError(str(error), self) from error
        if evidence is None and self.profile == "agent":
            evidence = self._envelope
        if _operation(value) is not None:
            records.append(OriginalResult(value, self, "result", evidence))
        for name in ("observations", "pages", "selection_pages"):
            entries = value.get(name)
            if isinstance(entries, list):
                records.extend(
                    OriginalResult(entry, self, f"{name}/{index}")
                    for index, entry in enumerate(entries) if _operation(entry) is not None
                )
        for name in ("workflow", "batch"):
            aggregate = value.get(name)
            if not isinstance(aggregate, dict):
                continue
            for index, step in enumerate(aggregate.get("steps", [])):
                if isinstance(step, dict) and _operation(step.get("value")) is not None:
                    records.append(OriginalResult(
                        step["value"], self, f"{name}/steps/{index}", step.get("agent")
                    ))
            for index, observation in enumerate(aggregate.get("observations", [])):
                if isinstance(observation, dict) and _operation(observation.get("original")) is not None:
                    records.append(OriginalResult(
                        observation["original"], self, f"{name}/observations/{index}"
                    ))
        return tuple(records)

    def derived_operations(self):
        """Unique original IDs in observed order; no implicit consumption or release."""
        return tuple(dict.fromkeys(item.operation for item in self.original_results()))


def _capture(argv, body, environment, watchdog, stdout_limit, stderr_limit):
    """Bounded POSIX pipe I/O. Signals target only the CLI PID, never its Host."""
    started = time.monotonic()
    stdout, stderr = bytearray(), bytearray()
    truncated = {"stdout": False, "stderr": False}
    failure = None
    process = None
    selector = selectors.DefaultSelector()
    streams = {}
    position = 0

    def close_stream(stream):
        try:
            selector.unregister(stream)
        except (KeyError, ValueError):
            pass
        streams.pop(stream, None)
        stream.close()

    def collect(stream, name):
        nonlocal failure
        try:
            chunk = os.read(stream.fileno(), 65536)
        except BlockingIOError:
            return
        if not chunk:
            close_stream(stream)
            return
        buffer, limit = (stdout, stdout_limit) if name == "stdout" else (stderr, stderr_limit)
        remaining = limit - len(buffer)
        buffer.extend(chunk[:remaining])
        if len(chunk) > remaining:
            truncated[name] = True
            if failure is None:
                failure = InvocationFailure(
                    f"{name}_limit", f"CLI {name} exceeded its {limit}-byte delivery budget", True
                )

    try:
        if os.name != "posix":
            return b"", b"", None, InvocationFailure(
                "unsupported_platform", "bounded Native CLI pipe adapter currently supports macOS/Linux", False
            ), truncated, time.monotonic() - started
        try:
            process = subprocess.Popen(
                argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                env=environment, shell=False, close_fds=True, bufsize=0,
            )
        except (OSError, ValueError) as error:
            failure = InvocationFailure("launch_failed", str(error), False)
            return b"", b"", None, failure, truncated, time.monotonic() - started
        for stream, name in ((process.stdout, "stdout"), (process.stderr, "stderr")):
            os.set_blocking(stream.fileno(), False)
            streams[stream] = name
            selector.register(stream, selectors.EVENT_READ, name)
        if body:
            os.set_blocking(process.stdin.fileno(), False)
            streams[process.stdin] = "stdin"
            selector.register(process.stdin, selectors.EVENT_WRITE, "stdin")
        else:
            process.stdin.close()
        deadline = started + watchdog
        while streams or process.poll() is None:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                failure = InvocationFailure(
                    "timeout", "CLI watchdog expired; original request may have been dispatched", True
                )
                break
            for key, _ in selector.select(min(remaining, 0.05)):
                if key.data == "stdin":
                    try:
                        position += os.write(key.fileobj.fileno(), memoryview(body)[position:position + 65536])
                    except BrokenPipeError:
                        close_stream(key.fileobj)
                    except BlockingIOError:
                        continue
                    else:
                        if position == len(body):
                            close_stream(key.fileobj)
                else:
                    collect(key.fileobj, key.data)
                if failure is not None:
                    break
            if failure is not None:
                break
    except KeyboardInterrupt:
        failure = InvocationFailure("interrupted", "client wait interrupted; never replay the original request", process is not None)
    except (OSError, ValueError) as error:
        failure = InvocationFailure("pipe_failed", str(error), process is not None)
    finally:
        if process is not None:
            if failure is not None and process.poll() is None:
                try:
                    process.terminate()
                    process.wait(timeout=0.25)
                except subprocess.TimeoutExpired:
                    try:
                        process.kill()
                        process.wait(timeout=1.0)
                    except (OSError, subprocess.TimeoutExpired):
                        # No process-group signal or Host termination fallback.
                        # A missing exit status remains local uncertainty.
                        pass
                except OSError:
                    pass
            # Drain the immediately available suffix after termination, within
            # the same byte caps. An inherited pipe cannot extend this deadline.
            if failure is not None:
                drain_until = time.monotonic() + 0.25
                while streams and time.monotonic() < drain_until:
                    events = selector.select(min(0.02, max(0, drain_until - time.monotonic())))
                    if not events:
                        if process.poll() is not None:
                            break
                        continue
                    for key, _ in events:
                        if key.data == "stdin":
                            close_stream(key.fileobj)
                        else:
                            try:
                                collect(key.fileobj, key.data)
                            except OSError:
                                close_stream(key.fileobj)
            for stream in tuple(streams):
                close_stream(stream)
            for stream in (process.stdin, process.stdout, process.stderr):
                if stream is not None and not stream.closed:
                    stream.close()
        selector.close()
    return (
        bytes(stdout), bytes(stderr), process.poll() if process else None, failure,
        truncated, time.monotonic() - started,
    )


@dataclass(frozen=True)
class Client:
    executable: Any
    target: Optional[Target] = None
    env: Optional[Mapping[str, str]] = field(default=None, repr=False)
    watchdog_seconds: float = DEFAULT_WATCHDOG_SECONDS
    max_stdout_bytes: int = DEFAULT_STDOUT_BYTES
    max_stderr_bytes: int = DEFAULT_STDERR_BYTES
    _owner: Any = field(default_factory=object, init=False, repr=False, compare=False)

    def __post_init__(self):
        object.__setattr__(self, "executable", _native_path(self.executable, "executable"))
        if self.target is not None and not isinstance(self.target, Target):
            raise InputError("target must be a Target")
        if (
            isinstance(self.watchdog_seconds, bool)
            or not isinstance(self.watchdog_seconds, (int, float))
            or not math.isfinite(self.watchdog_seconds)
            or self.watchdog_seconds <= 0
        ):
            raise InputError("watchdog_seconds must be finite and positive")
        _positive_int(self.max_stdout_bytes, "max_stdout_bytes")
        _positive_int(self.max_stderr_bytes, "max_stderr_bytes")
        environment = dict(os.environ)
        if self.env is not None:
            environment.update(self.env)
        if any(
            not isinstance(key, str) or not key or "=" in key or "\0" in key
            or not isinstance(value, str) or "\0" in value
            for key, value in environment.items()
        ):
            raise InputError("environment must contain valid string key/value pairs")
        object.__setattr__(self, "env", MappingProxyType(environment))

    def _invoke(self, command, body=None, *, offline=False, legacy=False, no_wait=False, timeout_ms=None):
        if type(no_wait) is not bool:
            raise InputError("no_wait must be a bool")
        if timeout_ms is not None and (type(timeout_ms) is not int or not 0 <= timeout_ms <= 30000):
            raise InputError("timeout_ms must be an integer from 0 to 30000")
        if no_wait and timeout_ms is not None:
            raise InputError("no_wait and timeout_ms are mutually exclusive")
        if not offline and self.target is None:
            raise InputError("a connected/query call requires an explicit Target")
        data = _encode_input(body)
        argv = [self.executable, "--json" if legacy else "--agent"]
        if not offline:
            argv.extend(self.target.arguments())
        argv.extend(command)
        if body is not None:
            argv += ["--file", "-"]
        if no_wait:
            argv.append("--no-wait")
        if timeout_ms is not None:
            argv += ["--timeout-ms", str(timeout_ms)]
        native_argv = tuple(os.fsencode(arg) for arg in argv)
        if sum(len(arg) + 1 for arg in native_argv) > MAX_ARGV_BYTES:
            raise InputError("CLI argv exceeds the 64 KiB adapter budget")
        stdout, stderr, returncode, failure, truncated, elapsed = _capture(
            argv, data, dict(self.env), self.watchdog_seconds,
            self.max_stdout_bytes, self.max_stderr_bytes,
        )
        envelope, profile = None, None
        if failure is None:
            try:
                if not _exit(returncode):
                    raise ValueError("CLI process did not exit normally")
                envelope, profile = _decode(stdout, returncode, "legacy" if legacy else "agent")
            except (ValueError, UnicodeError, RecursionError, OverflowError) as error:
                failure = InvocationFailure("invalid_output", str(error), True)
        return Result(
            stdout, stderr, returncode, failure, None if offline else self.target, elapsed,
            stdout_truncated=truncated["stdout"], stderr_truncated=truncated["stderr"],
            profile=profile, _envelope=envelope, _owner=self._owner,
            stdin=data, argv=native_argv,
        )

    def _host(self):
        if self.target is None or self.target.host is None:
            raise InputError("this operation requires an explicit instance/session, not an ephemeral project reader")

    def contract(self):
        return self._invoke(["agent", "contract"], offline=True)

    def capabilities(self):
        return self._invoke(["agent", "capabilities"])

    def project_info(self):
        return self._invoke(["project", "info"])

    def session_status(self):
        self._host()
        return self._invoke(["session", "status"])

    status = session_status

    def schema(self, body, *, timeout_ms=None):
        return self._invoke(["agent", "schema"], body, timeout_ms=timeout_ms)

    def query(self, body, *, no_wait=False, timeout_ms=None):
        return self._invoke(["agent", "query"], body, no_wait=no_wait, timeout_ms=timeout_ms)

    def plan(self, body, *, no_wait=False, timeout_ms=None):
        self._host()
        return self._invoke(["agent", "edit", "plan"], body, no_wait=no_wait, timeout_ms=timeout_ms)

    def apply(self, prepared, context, *, no_wait=False, timeout_ms=None):
        self._host()
        _text(prepared, "prepared")
        if not isinstance(context, dict):
            raise InputError("apply requires the original context object")
        return self._invoke(
            ["agent", "edit", "apply", prepared], {"expected_context": context},
            no_wait=no_wait, timeout_ms=timeout_ms,
        )

    def cancel(self, prepared):
        self._host()
        return self._invoke(["agent", "edit", "cancel", _text(prepared, "prepared")])

    def save(self, context, *, scope="project", no_wait=False, timeout_ms=None):
        self._host()
        if scope != "project" or not isinstance(context, dict):
            raise InputError("agent save requires original context and explicit project scope")
        return self._invoke(
            ["agent", "save"], {"expected_context": context, "scope": scope},
            no_wait=no_wait, timeout_ms=timeout_ms,
        )

    def request(self, body, *, no_wait=False, timeout_ms=None):
        return self._invoke(["request"], body, no_wait=no_wait, timeout_ms=timeout_ms)

    def get_operation(self, operation):
        self._host()
        return self._invoke(["operation", "get", _text(operation, "operation")])

    def wait_operation(self, operation, *, timeout_ms=30000):
        self._host()
        return self._invoke(
            ["operation", "wait", _text(operation, "operation")], timeout_ms=timeout_ms
        )

    get = get_operation
    wait = wait_operation

    def release(self, result, *, consumed=False):
        if not isinstance(result, Result):
            raise InputError("release requires this client's original Result")
        originals = result.original_results()
        primary = next((original for original in originals if original.location == "result"), None)
        if primary is None:
            raise ResultError("no primary original operation; explicitly consume/release individual originals", result)
        return self.release_operation(primary, consumed=consumed)

    ack = release

    def release_operation(self, original, *, consumed=False):
        self._host()
        if consumed is not True:
            raise InputError("ACK requires consumed=True after consuming the complete original result")
        if not isinstance(original, OriginalResult):
            raise InputError("release_operation requires an OriginalResult from original_results()")
        parent = original._parent
        if parent.imported or parent._owner is not self._owner or parent.target != self.target:
            raise ResultError("ACK requires a live result from this exact client/target; imported files cannot authorize release", original)
        original.require_complete()
        operation = original.operation
        if operation is None:
            raise ResultError("original result carries no operation ID", original)
        return self._invoke(["operation", "ack", operation])

    def workflow_validate(self, body):
        return self._invoke(["agent", "workflow", "validate"], body, offline=True)

    def workflow_explain(self, body):
        return self._invoke(["agent", "workflow", "explain"], body, offline=True)

    def workflow_run(self, body, *, timeout_ms=None):
        self._host()
        return self._invoke(["agent", "workflow", "run"], body, legacy=True, timeout_ms=timeout_ms)

    def workflow_recover(self, body, *, timeout_ms=None):
        self._host()
        return self._invoke(["agent", "workflow", "recover"], body, legacy=True, timeout_ms=timeout_ms)

    def batch(self, body, *, no_wait=False, timeout_ms=None):
        self._host()
        return self._invoke(["batch"], body, legacy=True, no_wait=no_wait, timeout_ms=timeout_ms)

    def observe(self, body, *, timeout_ms=None):
        self._host()
        return self._invoke(["agent", "observe"], body, timeout_ms=timeout_ms)

    def check(self, body, *, timeout_ms=None):
        self._host()
        return self._invoke(["agent", "run", "check"], body, timeout_ms=timeout_ms)

    run_check = check

    def read_result(self, path):
        """Import a raw reply or ``as_record`` archive without claiming live authority.

        The archive budget accounts for the complete envelope plus base64 streams
        (and ASCII-escaped JSON). Decoded streams still obey this Client's original
        stdout/stderr caps. Claimed process status is retained separately; it is
        never evidence that this import launched or observed a process.
        """
        maximum = (
            5 * self.max_stdout_bytes + 2 * self.max_stderr_bytes
            + 2 * MAX_INPUT_BYTES + 2 * MAX_ARGV_BYTES + 65536
        )
        data = _read_bytes(path, maximum)
        # An archive adds exactly one envelope container around original JSON.
        decoded = _json_bytes(data, max_depth=MAX_JSON_DEPTH + 1)
        if isinstance(decoded, dict) and "envelope" in decoded and "stdout_base64" in decoded:
            required = {
                "envelope", "process_returncode", "local_failure", "stdout_base64",
                "stderr_base64", "stdout_truncated", "stderr_truncated", "imported",
                "profile", "duration_seconds", "stdin_base64", "argv_base64",
            }
            if set(decoded) not in (required, required | {"recorded_process_returncode"}):
                raise InputError("record fields do not match the SDK invocation record")
            for flag in ("stdout_truncated", "stderr_truncated", "imported"):
                if type(decoded[flag]) is not bool:
                    raise InputError(f"record {flag} must be a bool")
            duration = decoded["duration_seconds"]
            if type(duration) not in (int, float) or not math.isfinite(duration) or duration < 0:
                raise InputError("invalid recorded invocation duration")
            observed = decoded["process_returncode"]
            previous = decoded.get("recorded_process_returncode")
            for code in (observed, previous):
                if code is not None and (type(code) is not int or not -255 <= code <= 255):
                    raise InputError("invalid recorded process status")
            if observed is not None and previous is not None and observed != previous:
                raise InputError("conflicting recorded process statuses")
            claimed = observed if observed is not None else previous
            stdout = _record_bytes(decoded, "stdout_base64", self.max_stdout_bytes)
            stderr = _record_bytes(decoded, "stderr_base64", self.max_stderr_bytes)
            stdin = None if decoded["stdin_base64"] is None else _record_bytes(
                decoded, "stdin_base64", MAX_INPUT_BYTES
            )
            argv = decoded["argv_base64"]
            if argv is not None:
                if not isinstance(argv, list) or not 1 <= len(argv) <= 64:
                    raise InputError("record argv must contain 1..64 bounded native arguments")
                argv = tuple(_record_bytes({"argument": arg}, "argument", MAX_ARGV_BYTES) for arg in argv)
                if any(b"\0" in arg for arg in argv) or sum(len(arg) + 1 for arg in argv) > MAX_ARGV_BYTES:
                    raise InputError("record argv exceeds its 64 KiB budget or contains NUL")
            failure = decoded["local_failure"]
            envelope, profile = None, None
            if failure is not None:
                if (
                    not isinstance(failure, dict)
                    or set(failure) != {"kind", "message", "process_started"}
                    or not isinstance(failure["kind"], str) or not failure["kind"]
                    or not isinstance(failure["message"], str)
                    or type(failure["process_started"]) is not bool
                    or decoded["envelope"] is not None or decoded["profile"] is not None
                ):
                    raise InputError("invalid local-failure archive; no trusted envelope is available")
                failure = InvocationFailure(
                    failure["kind"], failure["message"], failure["process_started"]
                )
            else:
                if decoded["stdout_truncated"] or decoded["stderr_truncated"]:
                    raise InputError("truncated streams cannot be a complete invocation")
                if claimed is not None and not _exit(claimed):
                    raise InputError("abnormal process exit lacks its local failure")
                envelope, profile = _decode(stdout, claimed)
                if profile != decoded["profile"] or not _same_json(envelope, decoded["envelope"]):
                    raise InputError("record envelope/profile does not match its original stdout")
            return Result(
                stdout, stderr, None, failure, None, float(duration),
                stdout_truncated=decoded["stdout_truncated"],
                stderr_truncated=decoded["stderr_truncated"], imported=True,
                recorded_process_returncode=claimed, profile=profile, _envelope=envelope,
                stdin=stdin, argv=argv,
            )
        if len(data) > self.max_stdout_bytes:
            raise InputError("raw reply file exceeds the stdout budget")
        envelope, profile = _decode(data, None)
        return Result(
            data, b"", None, None, None, 0.0, imported=True,
            profile=profile, _envelope=envelope,
        )

    def apply_reviewed_plan(self, result, *, explicit_reviewed=False, no_wait=False, timeout_ms=None):
        self._host()
        if explicit_reviewed is not True:
            raise InputError("apply_reviewed_plan requires explicit_reviewed=True after reviewing the full original Diff")
        if not isinstance(result, Result):
            raise InputError("provide the original Result or Client.read_result review record")
        result.require_success().require_complete()
        if result.profile != "agent" or result._envelope["intent"] != "prepare":
            raise ResultError("review record is not an original Agent preparation", result)
        payload = result.payload()
        if not isinstance(payload, dict) or not isinstance(payload.get("context"), dict):
            raise ResultError("reviewed preparation lacks its exact original context", result)
        if not isinstance(payload.get("review"), dict) or _incomplete_markers(payload["review"]):
            raise ResultError("reviewed preparation lacks its complete original review", result)
        context = payload["context"]
        if context.get("host_startup") != self.target.host:
            raise ResultError("reviewed plan belongs to a different Host startup", result)
        prepared = payload.get("prepared")
        if not isinstance(prepared, str) or not prepared:
            raise ResultError("reviewed preparation lacks its original prepared handle", result)
        # The original opaque plan is still held and revalidated by the Host.
        # Neither this file nor explicit_reviewed grants permission or freshness.
        return self.apply(prepared, context, no_wait=no_wait, timeout_ms=timeout_ms)
