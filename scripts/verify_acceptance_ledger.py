#!/usr/bin/env python3
"""Read-only consistency checks of an explicitly scoped acceptance evidence ledger."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import sys
from pathlib import Path

import verify_acceptance_candidate as candidate_inputs


InvalidInput = candidate_inputs.InvalidInput
MAX_ITEMS = 4096
MAX_READ_BYTES = 256 * 1024 * 1024
MAX_ARTIFACT_BYTES = 1024 * 1024 * 1024
MAX_ALL_ARTIFACT_BYTES = 2 * MAX_ARTIFACT_BYTES
STATUSES = {"PASS", "FAIL", "BLOCKED", "NOT_RUN"}
CLAIMS = {"inputs", "build", "test", "runtime", "gui"}
SCOPE = (
    "Checks declared ledger structure, recorded receipt consistency and listed file bytes only. "
    "Reported PASS is the evidence author's scoped claim, not independently established product acceptance. "
    "No command is executed. No receipt authorship, signature, complete source/build closure, "
    "source-to-binary provenance or undisclosed failure history is authenticated."
)


def obj(value: object, label: str, required: set[str], optional: set[str] | None = None) -> dict:
    if not isinstance(value, dict):
        raise InvalidInput(f"{label}: expected an object")
    missing = required - value.keys()
    unknown = value.keys() - required - (optional or set())
    if missing or unknown:
        raise InvalidInput(f"{label}: missing keys {sorted(missing)}, unknown keys {sorted(unknown)}")
    return value


def string(value: object, label: str) -> str:
    if not isinstance(value, str) or not value.strip() or any(ord(c) < 32 or ord(c) == 127 for c in value):
        raise InvalidInput(f"{label}: expected nonempty text without control characters")
    return value


def array(value: object, label: str, *, nonempty: bool = True) -> list:
    if not isinstance(value, list) or len(value) > MAX_ITEMS or (nonempty and not value):
        raise InvalidInput(f"{label}: expected {'nonempty ' if nonempty else ''}array of at most {MAX_ITEMS} items")
    return value


def strings(value: object, label: str, *, nonempty: bool = True) -> list[str]:
    values = [string(v, label) for v in array(value, label, nonempty=nonempty)]
    if len(set(values)) != len(values):
        raise InvalidInput(f"{label}: duplicate entries")
    return values


def command(value: object, label: str) -> list[str]:
    # Repeated argv tokens are legitimate; shell text is never interpreted.
    return [string(v, label) for v in array(value, label)]


def integer(value: object, label: str) -> int:
    if type(value) is not int:
        raise InvalidInput(f"{label}: expected integer, not boolean")
    return value


def digest(value: object, label: str) -> str:
    if not isinstance(value, str) or not candidate_inputs.SHA256.fullmatch(value):
        raise InvalidInput(f"{label}: expected lowercase SHA256")
    return value


def enum(value: object, choices: set[str], label: str) -> str:
    if not isinstance(value, str) or value not in choices:
        raise InvalidInput(f"{label}: expected one of {sorted(choices)}")
    return value


class EvidenceReader:
    """An independently supplied root bounds every ledger and evidence file read."""

    def __init__(self, root: Path):
        self.root = root
        self.bytes = 0
        self.artifact_bytes = 0
        self.files: dict[str, str] = {}

    def read(self, path: object, label: str, expected: str | None = None) -> bytes:
        file = candidate_inputs.rooted_file(self.root, path, label)
        size = file.stat().st_size
        limit = min(candidate_inputs.MAX_TEXT_BYTES, MAX_READ_BYTES - self.bytes)
        if size > limit:
            raise InvalidInput(f"{label}: file or cumulative read budget exceeded")
        with file.open("rb") as handle:
            data = handle.read(limit + 1)
        if len(data) > limit:
            raise InvalidInput(f"{label}: file grew beyond read budget")
        self.bytes += len(data)
        actual = hashlib.sha256(data).hexdigest()
        if expected is not None and actual != expected:
            raise InvalidInput(f"{label}: SHA256 mismatch (expected {expected}, actual {actual})")
        name = str(file.relative_to(self.root))
        if name in self.files and self.files[name] != actual:
            raise InvalidInput(f"{label}: evidence changed between reads")
        self.files[name] = actual
        return data

    def reference(self, value: object, label: str) -> bytes:
        ref = obj(value, label, {"path", "sha256"})
        return self.read(ref["path"], label, digest(ref["sha256"], label))

    def json(self, value: object, label: str) -> object:
        return strict_json(self.reference(value, label))

    def artifact(self, value: object, label: str) -> None:
        ref = obj(value, label, {"path", "sha256"})
        expected = digest(ref["sha256"], label)
        file = candidate_inputs.rooted_file(self.root, ref["path"], label)
        size = file.stat().st_size
        if size > MAX_ARTIFACT_BYTES or self.artifact_bytes + size > MAX_ALL_ARTIFACT_BYTES:
            raise InvalidInput(f"{label}: artifact read budget exceeded")
        result = hashlib.sha256()
        count = 0
        with file.open("rb") as handle:
            for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                count += len(chunk)
                if count > MAX_ARTIFACT_BYTES or self.artifact_bytes + count > MAX_ALL_ARTIFACT_BYTES:
                    raise InvalidInput(f"{label}: artifact grew beyond read budget")
                result.update(chunk)
        actual = result.hexdigest()
        if actual != expected:
            raise InvalidInput(f"{label}: artifact SHA256 mismatch")
        name = str(file.relative_to(self.root))
        if name in self.files and self.files[name] != actual:
            raise InvalidInput(f"{label}: evidence changed between reads")
        self.files[name] = actual
        self.artifact_bytes += count


def strict_json(data: bytes) -> object:
    return json.loads(data.decode("utf-8"), object_pairs_hook=candidate_inputs.unique_object,
                      parse_constant=candidate_inputs.reject_constant, parse_float=finite_float)


def finite_float(value: str) -> float:
    result = float(value)
    if not math.isfinite(result):
        raise InvalidInput(f"non-finite JSON number: {value}")
    return result


def receipt_command(data: object, label: str) -> tuple[list[str], int]:
    if not isinstance(data, dict):
        raise InvalidInput(f"{label}: command receipt must be an object")
    if "argv" in data and "exit" in data and not ({"command", "exit_code"} & data.keys()):
        return command(data["argv"], label), integer(data["exit"], label)
    if "command" in data and "exit_code" in data and not ({"argv", "exit"} & data.keys()):
        return command(data["command"], label), integer(data["exit_code"], label)
    raise InvalidInput(f"{label}: expected unambiguous argv/exit or command/exit_code receipt")


def execution(value: object, reader: EvidenceReader, artifacts: dict, label: str) -> tuple[int, str]:
    value = obj(value, label, {"command", "exit_code", "receipt", "logs", "artifact"})
    argv = command(value["command"], label)
    code = integer(value["exit_code"], label)
    receipt = value["receipt"]
    if not isinstance(receipt, dict):
        raise InvalidInput(f"{label}: receipt must be an object")
    if receipt.get("format") == "combined":
        obj(receipt, label, {"format", "file"})
        original_argv, original_code = receipt_command(reader.json(receipt["file"], label), label)
    elif receipt.get("format") == "split":
        obj(receipt, label, {"format", "argv_file", "exit_file"})
        original_argv = command(reader.json(receipt["argv_file"], label), label)
        exit_data = reader.json(receipt["exit_file"], label)
        if isinstance(exit_data, dict):
            # The historical CLI parent and per-command exit records use {exit: int}.
            original_code = integer(exit_data.get("exit"), label)
        else:
            original_code = integer(exit_data, label)
    else:
        raise InvalidInput(f"{label}: receipt format must be combined or split")
    if argv != original_argv or code != original_code:
        raise InvalidInput(f"{label}: declared command/exit differs from original receipt")
    logs = [reader.reference(ref, label).decode("utf-8") for ref in array(value["logs"], label)]
    artifact = value["artifact"]
    if artifact is not None:
        string(artifact, label)
        if artifact not in artifacts or artifacts[artifact]["path"] not in argv:
            raise InvalidInput(f"{label}: execution does not reference its candidate artifact path")
    return code, "\n".join(logs)


def candidate(value: object, reader: EvidenceReader) -> tuple[str, dict]:
    value = obj(value, "candidate", {"id", "source", "configuration", "build", "artifacts"})
    cid = string(value["id"], "candidate.id")
    source = obj(value["source"], cid, {"snapshot", "revision", "scope"})
    string(source["revision"], cid)
    string(source["scope"], cid)
    if not isinstance(reader.json(source["snapshot"], cid), dict):
        raise InvalidInput(f"{cid}: source snapshot must be a JSON object")
    config = obj(value["configuration"], cid, {"target", "profile", "features", "toolchain", "record"})
    for key in ("target", "profile", "toolchain"):
        string(config[key], cid)
    strings(config["features"], cid, nonempty=False)
    reader.reference(config["record"], cid)
    artifacts = {}
    actual_count = 0
    for item in array(value["artifacts"], cid, nonempty=False):
        item = obj(item, cid, {"id", "recorded_sha256", "record", "actual_file"})
        aid = string(item["id"], cid)
        if aid in artifacts:
            raise InvalidInput(f"{cid}: duplicate artifact id {aid}")
        expected = digest(item["recorded_sha256"], cid)
        record = reader.json(item["record"], cid)
        if not isinstance(record, dict) or record.get("sha256") != expected:
            raise InvalidInput(f"{cid}: artifact recorded SHA differs from original metadata")
        path = string(record.get("path"), cid)
        # A recorded historical path is data, never an implicit grant to open it.
        if item["actual_file"] is not None:
            actual = obj(item["actual_file"], cid, {"path", "sha256"})
            if digest(actual["sha256"], cid) != expected:
                raise InvalidInput(f"{cid}: actual artifact digest differs from recorded digest")
            reader.artifact(actual, cid)
            actual_count += 1
        artifacts[aid] = {"path": path, "sha256": expected, "bytesVerified": item["actual_file"] is not None,
                          "record": item["record"], "actualFile": item["actual_file"]}
    build = obj(value["build"], cid, {"status", "executions", "reason"})
    status = enum(build["status"], STATUSES, cid)
    string(build["reason"], cid)
    if status in {"PASS", "FAIL"}:
        for item in array(build["executions"], cid):
            code, _ = execution(item, reader, artifacts, cid)
            if status == "PASS" and code != 0:
                raise InvalidInput(f"{cid}: build PASS requires exit 0")
    elif array(build["executions"], cid, nonempty=False):
        raise InvalidInput(f"{cid}: pending build must not claim an execution")
    return cid, {"source": source, "configuration": config, "build": build,
                 "artifacts": artifacts, "reportedBuildStatus": status,
                 "artifactBytesVerified": bool(artifacts) and actual_count == len(artifacts),
                 "artifactByteCounts": {"recorded": len(artifacts), "verified": actual_count}}


def evidence(value: object, claim: str, status: str, reader: EvidenceReader,
             artifacts: dict, label: str) -> None:
    value = obj(value, label, {"kind", "executions", "observations", "assertion", "reviewer", "test_names"})
    if enum(value["kind"], CLAIMS, label) != claim:
        raise InvalidInput(f"{label}: evidence kind differs from gate claim_type")
    string(value["assertion"], label)
    string(value["reviewer"], label)
    executions = array(value["executions"], label)
    logs = []
    for item in executions:
        code, log = execution(item, reader, artifacts, label)
        if status == "PASS" and code != 0:
            raise InvalidInput(f"{label}: PASS requires every command exit 0")
        if claim in {"test", "runtime", "gui"} and item["artifact"] is None:
            raise InvalidInput(f"{label}: product execution requires a candidate artifact")
        logs.append(log)
    observations = array(value["observations"], label, nonempty=claim in {"runtime", "gui"})
    for ref in observations:
        reader.reference(ref, label)
    names = strings(value["test_names"], label, nonempty=claim == "test")
    if claim != "test" and names:
        raise InvalidInput(f"{label}: test_names belongs only to test claims")
    if claim == "test":
        for name in names:
            if not any(name in item["command"] and "--exact" in item["command"] for item in executions):
                raise InvalidInput(f"{label}: exact test name absent from execution argv")
            if status == "PASS" and not any(re.search(r"^test " + re.escape(name) + r" \.\.\. ok$", log, re.M) for log in logs):
                raise InvalidInput(f"{label}: original log lacks exact test success line")
        if status == "PASS" and any("test result: FAILED" in log or re.search(r"^test .* \.\.\. FAILED$", log, re.M) for log in logs):
            raise InvalidInput(f"{label}: PASS conflicts with original test failure log")
        if status == "PASS" and (not any(re.search(r"test result: ok\. [1-9][0-9]* passed; 0 failed;", log) for log in logs)
                                 or any(re.search(r"test result: ok\. 0 passed;", log) for log in logs)):
            raise InvalidInput(f"{label}: original test log lacks nonzero success summary")


def verify(data: object, evidence_root: Path, *, _reader: EvidenceReader | None = None) -> dict:
    """Validate v1 data under a caller-supplied canonical, real evidence directory."""
    root = candidate_inputs.directory(str(evidence_root), "evidence root")
    reader = _reader if _reader is not None else EvidenceReader(root)
    if reader.root != root:
        raise InvalidInput("reader evidence root mismatch")
    data = obj(data, "ledger", {"version", "title", "history_scope", "target_candidate", "candidates", "gates"})
    if type(data["version"]) is not int or data["version"] != 1:
        raise InvalidInput("ledger: supported version is integer 1")
    string(data["title"], "title")
    string(data["history_scope"], "history_scope")
    target = string(data["target_candidate"], "target_candidate")
    candidates = {}
    for item in array(data["candidates"], "candidates"):
        cid, report = candidate(item, reader)
        if cid in candidates:
            raise InvalidInput(f"duplicate candidate id {cid}")
        candidates[cid] = report
    if target not in candidates:
        raise InvalidInput("unknown target candidate")
    gates = array(data["gates"], "gates")
    gate_ids = [string(g.get("id"), "gate.id") if isinstance(g, dict) else "" for g in gates]
    if len(set(gate_ids)) != len(gate_ids):
        raise InvalidInput("duplicate gate id")
    seen_attempts = set()
    reports = []
    for gate in gates:
        gate = obj(gate, "gate", {"id", "claim_type", "platform", "backend", "scenario", "scope", "required", "attempts"})
        gid = string(gate["id"], "gate.id")
        claim = enum(gate["claim_type"], CLAIMS, gid)
        for key in ("platform", "backend", "scenario", "scope"):
            string(gate[key], gid)
        if type(gate["required"]) is not bool:
            raise InvalidInput(f"{gid}: required must be boolean")
        prior = {}
        attempts = []
        for item in array(gate["attempts"], gid):
            item = obj(item, gid, {"id", "candidate", "mode", "status", "reason", "evidence", "inheritance", "failure_receipts"})
            aid = string(item["id"], gid)
            cid = string(item["candidate"], gid)
            if aid in seen_attempts or cid not in candidates:
                raise InvalidInput(f"{gid}: duplicate attempt id or unknown candidate")
            seen_attempts.add(aid)
            status = enum(item["status"], STATUSES, gid)
            mode = enum(item["mode"], {"executed", "inherited", "pending", "recorded"}, gid)
            string(item["reason"], gid)
            failures = array(item["failure_receipts"], gid, nonempty=mode == "recorded")
            if failures and status != "FAIL":
                raise InvalidInput(f"{gid}: original failure receipts belong to FAIL attempts")
            for ref in failures:
                reader.reference(ref, gid)
            if mode == "executed":
                if status not in {"PASS", "FAIL"} or item["inheritance"] is not None:
                    raise InvalidInput(f"{gid}: executed requires PASS/FAIL and no inheritance")
                evidence(item["evidence"], claim, status, reader, candidates[cid]["artifacts"], gid)
            elif mode == "inherited":
                if status != "PASS" or item["evidence"] is not None:
                    raise InvalidInput(f"{gid}: inheritance is PASS without a new execution")
                inherit = obj(item["inheritance"], gid, {"from_attempt", "from_candidate", "delta_paths", "impact", "reason", "reviewer", "review", "replacement_gates", "uncovered_axes"})
                source = prior.get(string(inherit["from_attempt"], gid))
                if source is None or source["mode"] != "executed" or source["status"] != "PASS" or source["candidate"] != inherit["from_candidate"] or source["candidate"] == cid:
                    raise InvalidInput(f"{gid}: inheritance requires same-gate earlier executed PASS and original candidate")
                for path in strings(inherit["delta_paths"], gid):
                    candidate_inputs.clean_path(path, gid, absolute=False)
                for key in ("impact", "reason", "reviewer"):
                    string(inherit[key], gid)
                reader.reference(inherit["review"], gid)
                if not set(strings(inherit["replacement_gates"], gid, nonempty=False)) <= set(gate_ids):
                    raise InvalidInput(f"{gid}: unknown replacement gate")
                strings(inherit["uncovered_axes"], gid, nonempty=False)
            else:
                allowed = {"FAIL"} if mode == "recorded" else {"BLOCKED", "NOT_RUN"}
                if status not in allowed or item["evidence"] is not None or item["inheritance"] is not None:
                    raise InvalidInput(f"{gid}: recorded is failure-only; pending is BLOCKED/NOT_RUN, without execution")
            prior[aid] = item
            attempts.append({"id": aid, "candidate": cid, "mode": mode, "status": status,
                             "reason": item["reason"], "failureReceipts": failures,
                             "evidence": item["evidence"], "inheritance": item["inheritance"]})
        current = next((a for a in reversed(attempts) if a["candidate"] == target), None)
        reports.append({"id": gid, "claimType": claim, "platform": gate["platform"],
                        "backend": gate["backend"], "scenario": gate["scenario"], "scope": gate["scope"],
                        "required": gate["required"], "reportedStatus": current["status"] if current else "NOT_RUN",
                        "evidenceMode": current["mode"] if current else "pending", "attempts": attempts,
                        "failureHistory": [a for a in attempts if a["status"] == "FAIL"]})
    counts = {status: sum(g["reportedStatus"] == status for g in reports) for status in sorted(STATUSES)}
    required = [g for g in reports if g["required"]]
    return {"ledgerVerified": True, "title": data["title"], "historyScope": data["history_scope"],
            "targetCandidate": target, "candidates": candidates, "gates": reports,
            "reportedStatusCounts": counts,
            "requiredTargetGatesAllReportedPass": bool(required) and all(g["reportedStatus"] == "PASS" for g in required),
            "checkedFiles": reader.files, "bytesRead": reader.bytes,
            "artifactBytesRead": reader.artifact_bytes, "scope": SCOPE}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ledger", help="existing ledger path relative to the independently supplied evidence root")
    parser.add_argument("--evidence-root", required=True, help="canonical absolute real directory; no symlink components")
    args = parser.parse_args(argv)
    try:
        root = candidate_inputs.directory(args.evidence_root, "--evidence-root")
        reader = EvidenceReader(root)
        data = strict_json(reader.read(args.ledger, "ledger"))
        result = verify(data, root, _reader=reader)
        code = 0
    except (InvalidInput, OSError, UnicodeError, ValueError, RecursionError) as error:
        result = {"ledgerVerified": False, "errors": [str(error)], "scope": SCOPE}
        code = 2
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return code


if __name__ == "__main__":
    sys.exit(main())
