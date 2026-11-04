#!/usr/bin/env python3
"""Compare unchanged final-cold S0 tests on byte-identical, disposable projects.

prepare binds a clean checkout and actual Cargo output to a copied executable.
With --gate-root it freezes the existing successful gate binary without rebuilding.
compare uses the candidate gate's final projects, then runs ABBA BAAB per size.
Rust open_ms measures open_project only. wait4 CPU/RSS/I/O counters cover the
whole child, including the original frozen-body verification and process teardown.
This is new-process cold recovery with uncontrolled OS caches, not a cold-disk test.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import signal
import stat
import statistics
import subprocess
import sys
import tarfile
import time

from run_blueprint_cold_gate import lifecycle_evidence


SCHEMA = "cell.cold-comparison-binary.v1"
FINAL_TEST = "s0_cold_final_reopen_child"
HARNESS = "editor/blueprint/tests/blueprint_storage_s0.rs"
GATE = "scripts/run_blueprint_cold_gate.py"
BUILD_COMMAND = [
    "cargo", "test", "--locked", "--release", "-j2", "-p", "blueprint_editor",
    "--features", "memory-first-authoring", "--test", "blueprint_storage_s0",
    "--no-run", "--message-format=json",
]
ORDER = ("baseline", "candidate", "candidate", "baseline",
         "candidate", "baseline", "baseline", "candidate")
AXES = ("visits", "logical_io", "work", "stage", "resident")
COLD_LIMITS = (1_000_000, 2_147_483_648, 17_179_869_184,
               2_147_483_648, 268_435_456)
CHILD_TIMEOUT = 120
MAX_PROJECT_BYTES = 128 * 1024 * 1024
MAX_PROJECT_FILES = 100_000
BUDGET_LINE = re.compile(
    r"^COLD_OPEN_BUDGET_OK axes=\[visits,logical_io,work,stage,resident\] "
    r"remaining=\[(\d+),\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+)\]$"
)
TEST_RESULT = re.compile(
    r"^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured; "
    r"[0-9]+ filtered out; finished in [0-9]+(?:\.[0-9]+)?s$"
)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def finite_number(value):
    return type(value) in (int, float) and math.isfinite(value)


def reject_constant(value):
    raise ValueError(f"Non-finite JSON number: {value}")


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"Duplicate JSON key: {key}")
        result[key] = value
    return result


def parse_json(text):
    return json.loads(text, parse_constant=reject_constant,
                      object_pairs_hook=unique_object)


def load_json(path):
    return parse_json(Path(path).read_text(encoding="utf-8"))


def write_json(path, value):
    Path(path).write_text(json.dumps(value, ensure_ascii=False, indent=2,
                                   allow_nan=False) + "\n", encoding="utf-8")


def digest(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def file_receipt(path):
    path = Path(path).resolve(strict=True)
    require(path.is_file(), f"Not a regular evidence file: {path}")
    return {"path": str(path), "bytes": path.stat().st_size,
            "sha256": digest(path)}


def verify_file_receipt(receipt):
    actual = file_receipt(receipt["path"])
    require(actual == receipt, f"Evidence changed: {receipt['path']}")
    return Path(receipt["path"])


def source_snapshot(root, expected_head):
    root = Path(root).resolve(strict=True)
    require(re.fullmatch(r"[0-9a-f]{40}", expected_head) is not None,
            "Expected source must be a full commit SHA")

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=root, text=True,
                                       timeout=30).strip()

    head = git("rev-parse", "HEAD")
    changes = git("status", "--porcelain", "--untracked-files=no")
    require(head == expected_head and not changes,
            f"Source is not clean expected HEAD: {root}")
    return {
        "root": str(root), "commit": head, "tracked_changes": changes,
        "cargo_lock_sha256": digest(root / "Cargo.lock"),
        "toolchain_sha256": digest(root / "rust-toolchain.toml"),
        "harness_sha256": digest(root / HARNESS),
        "gate_sha256": digest(root / GATE),
    }


def run_child(command, cwd, output, prefix, timeout, env=None):
    """wait4 one exact direct child; never use cumulative RUSAGE_CHILDREN."""
    require(sys.platform.startswith("linux") and hasattr(os, "wait4"),
            "Physical comparison requires Linux wait4; no guessed RSS units")
    output = Path(output)
    receipt = {"command": [str(item) for item in command], "cwd": str(cwd),
               "timeout_seconds": timeout, "timed_out": False}
    started = time.monotonic()
    process = None
    try:
        receipt["observer_rss_before_spawn_bytes"] = (
            int(Path("/proc/self/statm").read_text().split()[1]) * os.sysconf("SC_PAGE_SIZE"))
        with (output / f"{prefix}.stdout.log").open("xb") as stdout:
            with (output / f"{prefix}.stderr.log").open("xb") as stderr:
                process = subprocess.Popen(command, cwd=cwd, env=env,
                                           stdout=stdout, stderr=stderr,
                                           start_new_session=True)
                receipt["pid"] = process.pid
                write_json(output / f"{prefix}.started.json", process_identity(process.pid))
                while True:
                    waited, status, usage = os.wait4(process.pid, os.WNOHANG)
                    if waited:
                        break
                    if time.monotonic() - started >= timeout:
                        receipt["timed_out"] = True
                        try:
                            os.killpg(process.pid, signal.SIGKILL)
                        except ProcessLookupError:
                            pass
                        waited, status, usage = os.wait4(process.pid, 0)
                        break
                    time.sleep(0.01)
                require(waited == process.pid, "wait4 returned another process")
                process.returncode = os.waitstatus_to_exitcode(status)
                receipt.update(exit_code=process.returncode, wait4_pid=waited,
                               os_wait_status=status)
                receipt["resources"] = {
                    "scope": "entire child, including open, oracle verification and teardown",
                    "user_cpu_seconds": usage.ru_utime,
                    "system_cpu_seconds": usage.ru_stime,
                    "max_rss_bytes": usage.ru_maxrss * 1024,
                    "max_rss_native_unit": "Linux KiB",
                    "minor_page_faults": usage.ru_minflt,
                    "major_page_faults": usage.ru_majflt,
                    "block_inputs": usage.ru_inblock,
                    "block_outputs": usage.ru_oublock,
                    "voluntary_context_switches": usage.ru_nvcsw,
                    "involuntary_context_switches": usage.ru_nivcsw,
                    "io_scope": "raw OS rusage block counters; not bytes or read/write call counts",
                }
    except Exception as error:
        receipt.update(exit_code=None, error=f"{type(error).__name__}: {error}")
    finally:
        if process is not None and process.returncode is None:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            try:
                _, status, _ = os.wait4(process.pid, 0)
                process.returncode = os.waitstatus_to_exitcode(status)
            except ChildProcessError:
                pass
        receipt["wall_seconds"] = time.monotonic() - started
        write_json(output / f"{prefix}.receipt.json", receipt)
    return receipt


def process_identity(pid):
    # /proc may be mounted in an ancestor PID namespace (as in managed runners).
    # pidfd_open takes our namespace's PID; fdinfo names it in /proc's namespace.
    descriptor = os.pidfd_open(pid)
    try:
        fields = dict(line.split(":", 1) for line in
                      Path(f"/proc/self/fdinfo/{descriptor}").read_text().splitlines()
                      if ":" in line)
        proc_pid = int(fields["Pid"].strip())
        if proc_pid < 1:
            raise ProcessLookupError(f"Process {pid} already exited")
        text = Path(f"/proc/{proc_pid}/stat").read_text()
        pgid = os.getpgid(pid)
    finally:
        os.close(descriptor)
    fields = text[text.rindex(")") + 2:].split()
    return {"pid": pid, "proc_pid": proc_pid, "pgid": pgid, "start_ticks": fields[19]}


def terminate_started_child(path):
    """Fallback only for an observer failure; reject reused/foreign process IDs."""
    if not Path(path).exists():
        return
    expected = load_json(path)
    try:
        actual = process_identity(expected["pid"])
    except (FileNotFoundError, ProcessLookupError):
        return
    require(actual == expected and actual["pgid"] == actual["pid"],
            "Refusing to terminate a changed/unowned process identity")
    os.killpg(actual["pid"], signal.SIGKILL)


def measured_child(command, cwd, output, timeout, env=None):
    """An exec'ed light observer forks the target, avoiding our manifest RSS floor.

    Linux carries pre-exec high-water RSS into the child. A comparator which has
    read large manifests/JSON must not directly launch the measured program.
    The light observer's own inherited high-water is ignored; its exact target's
    wait4 record is the measurement. Its current RSS floor is recorded separately.
    """
    output = Path(output)
    observed = [sys.executable, str(Path(__file__).resolve()), "observe",
                "--cwd", str(cwd), "--output-root", str(output),
                "--timeout-seconds", str(timeout), "--", *map(str, command)]
    started = time.monotonic()
    observer_receipt = {"command": observed, "timed_out": False}
    with (output / "observer.stdout.log").open("xb") as stdout:
        with (output / "observer.stderr.log").open("xb") as stderr:
            process = subprocess.Popen(observed, cwd=cwd, env=env, stdout=stdout,
                                       stderr=stderr, start_new_session=True)
            observer_receipt["pid"] = process.pid
            try:
                observer_receipt["exit_code"] = process.wait(timeout=timeout + 10)
            except subprocess.TimeoutExpired:
                observer_receipt["timed_out"] = True
                process.terminate()  # observer handler enters target cleanup
                try:
                    observer_receipt["exit_code"] = process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    terminate_started_child(output / "child.started.json")
                    os.killpg(process.pid, signal.SIGKILL)
                    observer_receipt["exit_code"] = process.wait()
            except BaseException:
                terminate_started_child(output / "child.started.json")
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
                raise
    observer_receipt["wall_seconds"] = time.monotonic() - started
    write_json(output / "observer.receipt.json", observer_receipt)
    if (observer_receipt.get("exit_code") not in (0, 1)
            or not (output / "child.receipt.json").exists()):
        terminate_started_child(output / "child.started.json")
    require(not observer_receipt["timed_out"], "Observer did not finish its bounded child")
    receipt = load_json(output / "child.receipt.json")
    require(observer_receipt["exit_code"] == (0 if successful(receipt) else 1),
            "Observer exit disagrees with exact measured child result")
    receipt["observer_receipt"] = file_receipt(output / "observer.receipt.json")
    return receipt


def successful(receipt):
    return (type(receipt.get("exit_code")) is int and receipt["exit_code"] == 0
            and receipt.get("timed_out") is False
            and receipt.get("error") is None)


def cargo_executable(stdout):
    artifacts = {}
    for line in Path(stdout).read_text().splitlines():
        try:
            row = parse_json(line)
        except (ValueError, TypeError):
            continue
        if (row.get("reason") == "compiler-artifact"
                and row.get("target", {}).get("name") == "blueprint_storage_s0"
                and row.get("profile", {}).get("test") is True
                and row.get("executable")):
            artifacts[row["executable"]] = row
    require(len(artifacts) == 1, "Need one actual Cargo S0 test executable")
    path, artifact = next(iter(artifacts.items()))
    return Path(path).resolve(), artifact


def validate_build(receipt, stdout):
    require(successful(receipt), "Cargo build did not complete successfully")
    require(receipt.get("command") == BUILD_COMMAND,
            "Comparison requires the unchanged locked Release gate build command")
    return cargo_executable(stdout)


def gate_summary(path, expected_head):
    summary = load_json(Path(path) / "summary.json")
    require(summary.get("status") == "passed", "Candidate gate is not passed")
    require(summary.get("construction") == "formal" and summary.get("edits") == 12
            and summary.get("cold_processes_per_sample") == 4
            and summary.get("cold_child_timeout_seconds") == CHILD_TIMEOUT,
            "Candidate gate changed the formal workload or cold-child boundary")
    require(summary.get("provenance", {}).get("commit") == expected_head
            and summary["provenance"].get("tracked_changes") == "",
            "Candidate gate is not the exact clean candidate HEAD")
    require(summary.get("binary", {}).get("origin") == "Cargo artifact built in this invocation",
            "Explicit binary without build correspondence is not a gate build")
    return summary


def copy_new(source, target):
    source, target = Path(source), Path(target)
    require(stat.S_ISREG(source.lstat().st_mode), f"Source is not a regular file: {source}")
    with source.open("rb") as incoming, target.open("xb") as outgoing:
        shutil.copyfileobj(incoming, outgoing, 1024 * 1024)
    shutil.copystat(source, target)
    require(digest(source) == digest(target), "Copied file differs from source")


def prepare(args):
    output = args.output_root.absolute()
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    before = source_snapshot(args.source_root, args.expected_head)
    write_json(output / "source-before.json", before)
    if args.gate_root:
        gate = args.gate_root.resolve(strict=True)
        summary = gate_summary(gate, args.expected_head)
        for key in ("commit", "tracked_changes", "cargo_lock_sha256", "toolchain_sha256"):
            require(summary["provenance"].get(key) == before[key],
                    f"Gate/source provenance differs: {key}")
        for name in ("build.receipt.json", "build.stdout.log", "build.stderr.log"):
            copy_new(gate / name, output / name)
        build = load_json(output / "build.receipt.json")
        binary, cargo = validate_build(build, output / "build.stdout.log")
        require(str(binary) == summary["binary"]["path"]
                and digest(binary) == summary["binary"]["sha256"],
                "Gate executable changed before freezing")
        origin = {"kind": "existing_candidate_gate", "summary": file_receipt(gate / "summary.json")}
    else:
        build = run_child(BUILD_COMMAND, before["root"], output, "build",
                          args.build_timeout_seconds)
        binary, cargo = validate_build(build, output / "build.stdout.log")
        origin = {"kind": "built_in_this_invocation"}
    after = source_snapshot(args.source_root, args.expected_head)
    require(before == after, "Source changed during the build/freeze")
    write_json(output / "source-after.json", after)
    target = args.binary_output.absolute()
    target.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    copy_new(binary, target)
    os.chmod(target, target.stat().st_mode | stat.S_IXUSR)
    listing = run_child([str(target), "--list"], before["root"], output, "test-list", 30)
    require(successful(listing), "Frozen binary test listing failed")
    require(f"{FINAL_TEST}: test" in (output / "test-list.stdout.log").read_text().splitlines(),
            "Frozen binary has no exact final-cold test")
    binding = {
        "schema": SCHEMA, "source_before": before, "source_after": after,
        "binary": file_receipt(target), "cargo_executable": str(binary),
        "cargo_artifact": cargo, "origin": origin,
        "build_receipt": file_receipt(output / "build.receipt.json"),
        "build_stdout": file_receipt(output / "build.stdout.log"),
        "build_stderr": file_receipt(output / "build.stderr.log"),
        "test_list_receipt": file_receipt(output / "test-list.receipt.json"),
        "test_list_stdout": file_receipt(output / "test-list.stdout.log"),
    }
    write_json(output / "binary.json", binding)
    print(f"Frozen {args.expected_head}: {target} ({binding['binary']['sha256']})", flush=True)


def validate_binding(path):
    binding = load_json(path)
    require(binding.get("schema") == SCHEMA, "Unknown binary proof schema")
    before, after = binding["source_before"], binding["source_after"]
    require(before == after, "Binary proof records changing source")
    require(source_snapshot(before["root"], before["commit"]) == before,
            "Bound source changed after build")
    for key in ("binary", "build_receipt", "build_stdout", "build_stderr",
                "test_list_receipt", "test_list_stdout"):
        verify_file_receipt(binding[key])
    receipt = load_json(binding["build_receipt"]["path"])
    require(successful(receipt) and receipt.get("command") == BUILD_COMMAND,
            "Invalid bound Cargo build receipt")
    _, artifact = cargo_executable(binding["build_stdout"]["path"])
    require(artifact == binding["cargo_artifact"]
            and artifact["executable"] == binding["cargo_executable"],
            "Cargo artifact and binary binding differ")
    listing = load_json(binding["test_list_receipt"]["path"])
    require(successful(listing)
            and listing.get("command") == [binding["binary"]["path"], "--list"],
            "Invalid bound test-list receipt")
    require(f"{FINAL_TEST}: test" in Path(binding["test_list_stdout"]["path"]).read_text().splitlines(),
            "Bound executable did not list the actual final-cold test")
    return binding


def matching_inputs(baseline, candidate):
    for key in ("cargo_lock_sha256", "toolchain_sha256", "harness_sha256", "gate_sha256"):
        require(baseline["source_before"][key] == candidate["source_before"][key],
                f"Baseline/candidate changed the comparison contract: {key}")
    require(baseline["source_before"]["commit"] != candidate["source_before"]["commit"],
            "Baseline and candidate must identify different source commits")


def tree_manifest(root, max_bytes=MAX_PROJECT_BYTES):
    root = Path(root)
    require(stat.S_ISDIR(root.lstat().st_mode), f"Not a real directory: {root}")
    files, total = [], 0
    for folder, dirs, names in os.walk(root, followlinks=False):
        dirs.sort()
        names.sort()
        for name in dirs:
            require(stat.S_ISDIR((Path(folder) / name).lstat().st_mode),
                    "Input contains a linked/non-directory path")
        for name in names:
            path = Path(folder) / name
            info = path.lstat()
            require(stat.S_ISREG(info.st_mode), "Input contains a link or special file")
            total += info.st_size
            require(total <= max_bytes and len(files) < MAX_PROJECT_FILES,
                    "Input exceeds bounded comparison size/file count")
            files.append({"path": path.relative_to(root).as_posix(), "bytes": info.st_size,
                          "mode": stat.S_IMODE(info.st_mode), "sha256": digest(path)})
    files.sort(key=lambda row: row["path"])
    require(files, "Empty comparison input")
    return {"files": files, "file_count": len(files), "file_bytes": total}


def manifest_digest(manifest):
    raw = json.dumps(manifest, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(raw).hexdigest()


def oracle_names(request):
    names = {"recipe.json", "cold-final-request.json"}
    for key in ("expected_author_file", "expected_saved_file"):
        name = request.get(key)
        require(isinstance(name, str) and name not in ("", ".", "..")
                and Path(name).name == name and "/" not in name and "\\" not in name,
                "Frozen oracle must use one local filename")
        names.add(name)
    return sorted(names)


def validate_oracle(sample, request):
    require(request.get("phase") == "final" and request.get("expected_dirty") is False,
            "Need the original clean final-cold request")
    require(all(request.get(key) == 13 for key in
                ("undo_steps", "redo_steps", "undo_completed", "redo_completed")),
            "Final request did not complete all original history steps")
    require(type(request.get("source_pid")) is int and request["source_pid"] > 0,
            "Missing source process identity")
    oracle_names(request)
    for file_key, digest_key in (("expected_author_file", "expected_digest"),
                                 ("expected_saved_file", "expected_saved_digest")):
        path = Path(sample) / request[file_key]
        require(stat.S_ISREG(path.lstat().st_mode), "Linked/non-file frozen oracle")
        require("blob:" + digest(path) == request[digest_key], "Frozen body digest differs")
    require(request["expected_history_counts"]["redo_len"] == 0,
            "Final request does not have restored history")


def selected_case(summary, nodes):
    matches = [row for row in summary.get("cases", []) if row.get("nodes") == nodes]
    require(len(matches) == 1, f"Need one completed gate case for {nodes}")
    case = matches[0]
    require(case.get("status") == "passed" and case.get("classification") == "cold PASS"
            and case.get("source_unchanged") is True and successful(case.get("process", {})),
            f"Gate case {nodes} is not proven passed")
    return case


def freeze_input(source, gate_raw, destination, output, nodes, case):
    source, gate_raw = Path(source), Path(gate_raw)
    request = load_json(source / "cold-final-request.json")
    validate_oracle(source, request)
    recipe = load_json(source / "recipe.json")
    require(recipe.get("requested_nodes") == nodes and recipe.get("edits") == 12
            and recipe.get("construction_mode") == "formal", "Wrong formal input recipe")
    events_path = source / "events.jsonl"
    require(digest(events_path) == digest(gate_raw / "events.jsonl"),
            "Candidate work events no longer match the passed gate")
    events = [parse_json(line) for line in events_path.read_text().splitlines()]
    proof = lifecycle_evidence(events, case["process"]["pid"], 12)
    require(proof["passed"], f"Input did not complete the original lifecycle: {proof['issues']}")
    for name in oracle_names(request):
        require(digest(source / name) == digest(gate_raw / name),
                f"Frozen gate oracle changed: {name}")
    original_project = tree_manifest(source / "project.cell")
    destination.mkdir(mode=0o700, parents=True, exist_ok=False)
    shutil.copytree(source / "project.cell", destination / "project.cell")
    require(tree_manifest(destination / "project.cell") == original_project,
            "Copied project differs from the completed gate project")
    require(tree_manifest(source / "project.cell") == original_project,
            "Source project changed while freezing")
    for name in oracle_names(request):
        copy_new(source / name, destination / name)
        copy_new(source / name, output / name)
    manifest = tree_manifest(destination)
    write_json(output / "input-manifest.json", manifest)
    with tarfile.open(output / "input-project.tar.gz", "w:gz", compresslevel=3) as archive:
        archive.add(destination, arcname="sample", recursive=True)
    require(tree_manifest(destination) == manifest, "Frozen input changed while archiving")
    info = {"source_sample": str(source), "gate_events": file_receipt(gate_raw / "events.jsonl"),
            "source_project_manifest_sha256": manifest_digest(original_project),
            "manifest_sha256": manifest_digest(manifest),
            "manifest_file": file_receipt(output / "input-manifest.json"),
            "archive": file_receipt(output / "input-project.tar.gz"),
            "file_count": manifest["file_count"], "file_bytes": manifest["file_bytes"],
            "request": request}
    write_json(output / "input.json", info)
    return manifest, request, info


def parse_budget(stderr):
    lines = [line for line in stderr.splitlines() if line.startswith("COLD_OPEN_BUDGET_OK")]
    require(len(lines) == 1, "Need exactly one current cold budget receipt")
    matched = BUDGET_LINE.fullmatch(lines[0])
    require(matched is not None, "Malformed current cold budget receipt")
    values = [int(value) for value in matched.groups()]
    require(all(0 <= value <= limit for value, limit in zip(values, COLD_LIMITS)),
            "Current budget receipt exceeds the original cold axes")
    return dict(zip(AXES, values))


def parse_final_stdout(stdout):
    """Accept the two actual libtest layouts, each with one named test only.

    Default libtest prints the complete named result after uncaptured S0 rows.
    With --test-threads=1 it prints the name before the first S0 row and finishes
    with a standalone ok. Keep those exact boundaries; do not search arbitrary
    prefixes for events or accept extra tests, completions, or summaries.
    """
    lines = [line for line in stdout.splitlines() if line]
    require(len(lines) == 5 and lines[0] == "running 1 test"
            and TEST_RESULT.fullmatch(lines[-1]) is not None,
            "Need one complete final-cold Rust test with one successful summary")
    name = f"test {FINAL_TEST} ... "
    if lines[1].startswith("S0 "):
        require(lines[3] == name + "ok", "Wrong or incomplete named final-cold test")
        first = lines[1][3:]
    else:
        prefix = name + "S0 "
        require(lines[1].startswith(prefix) and lines[3] == "ok",
                "Wrong or incomplete serial final-cold test")
        first = lines[1][len(prefix):]
    require(lines[2].startswith("S0 "), "Missing second final-cold stdout event")
    return [parse_json(first), parse_json(lines[2][3:])]


def validate_final_events(events, stdout, stderr, receipt, request):
    require(successful(receipt), "Final-cold child failed, timed out or did not run")
    pid = receipt.get("pid")
    require(type(pid) is int and pid > 0 and receipt.get("wait4_pid") == pid
            and pid != request["source_pid"], "Not the exact new child process")
    require([row.get("stage") for row in events] ==
            ["cold_final_reopen_open", "cold_final_reopen_checked"],
            "Missing, duplicate, reordered or extra final-cold events")
    stdout_events = parse_final_stdout(stdout)
    def exact(left, right):
        return json.dumps(left, sort_keys=True, allow_nan=False) == json.dumps(
            right, sort_keys=True, allow_nan=False)

    require(exact(stdout_events, events), "stdout and file events disagree")
    opened, checked = events
    for row in events:
        require(row.get("pid") == pid and row.get("phase") == "final"
                and row.get("error") is None, "Final event process/phase/error mismatch")
        require(finite_number(row.get("open_ms")) and row["open_ms"] > 0,
                "Invalid open timing")
    require(opened["open_ms"] == checked["open_ms"], "Contradictory open timing")
    require(checked.get("success") is True and checked.get("author_bytes_equal") is True
            and checked.get("saved_bytes_equal") is True, "Missing original full-body oracle")
    require(finite_number(checked.get("read_and_verify_ms"))
            and checked["read_and_verify_ms"] >= 0, "Missing verification boundary timing")
    actual = {
        "author_revision": "expected_author_revision", "project_revision": "expected_project_revision",
        "cursor": "expected_cursor", "history_counts": "expected_history_counts", "dirty": "expected_dirty",
        "actual_author_digest": "expected_digest", "expected_author_digest": "expected_digest",
        "actual_saved_digest": "expected_saved_digest", "saved_digest": "expected_saved_digest",
        "saved_revision": "expected_saved_revision", "actual_saved_revision": "expected_saved_revision",
        "expected_saved_digest": "expected_saved_digest", "source_pid": "source_pid",
    }
    for event_key, request_key in actual.items():
        require(event_key in checked and exact(checked[event_key], request[request_key]),
                f"Final result differs from frozen request: {event_key}")
    for key in ("expected_author_revision", "expected_project_revision", "expected_cursor",
                "expected_history_counts", "expected_dirty", "expected_saved_revision",
                "undo_steps", "redo_steps", "undo_completed", "redo_completed"):
        require(key in checked and exact(checked[key], request[key]), f"Final expectation drift: {key}")
    counters = checked.get("counters_cumulative", {}).get("after_open")
    require(isinstance(counters, dict) and "codec" in counters and "definition" in counters,
            "Missing original after-open work counters")
    return {"passed": True, "pid": pid, "open_ms": opened["open_ms"],
            "read_and_verify_ms": checked["read_and_verify_ms"],
            "remaining_budget": parse_budget(stderr), "after_open_counters": counters,
            "checked": checked}


def remove_owned(path, owner):
    path, owner = Path(path), Path(owner).resolve(strict=True)
    require(path.parent.resolve(strict=True) == owner and path.name not in ("", ".", "..")
            and stat.S_ISDIR(path.lstat().st_mode), "Refusing removal outside an owned direct child")
    shutil.rmtree(path)


def archive_failure(clone, output):
    try:
        manifest = tree_manifest(clone)
        target = output / "failed-project.tar.gz"
        with tarfile.open(target, "w:gz", compresslevel=3) as archive:
            archive.add(clone, arcname="sample", recursive=True)
        return {"status": "archived", "file_bytes": manifest["file_bytes"],
                "archive": file_receipt(target)}
    except (OSError, ValueError, tarfile.TarError) as error:
        return {"status": "omitted_bounded_or_invalid_input", "reason": str(error),
                "max_file_bytes": MAX_PROJECT_BYTES}


def metric_stats(values):
    require(values and all(finite_number(value) for value in values), "Missing/nonfinite performance data")
    return {"samples": values, "count": len(values), "min": min(values),
            "median": statistics.median(values), "max": max(values)}


def comparison_stats(trials):
    fields = ("open_ms", "child_wall_seconds", "user_cpu_seconds", "system_cpu_seconds",
              "max_rss_bytes", "minor_page_faults", "major_page_faults", "block_inputs", "block_outputs")
    metrics = {}
    for field in fields:
        values = {}
        for side in ("baseline", "candidate"):
            rows = [trial for trial in trials if trial["side"] == side]
            require(len(rows) == 4 and all(row["status"] == "passed" for row in rows),
                    "Comparison needs all four successful runs for both binaries")
            values[side] = metric_stats([row["metrics"][field] for row in rows])
        baseline, candidate = values["baseline"]["median"], values["candidate"]["median"]
        values["candidate_minus_baseline"] = candidate - baseline
        values["reduction_percent"] = (baseline - candidate) * 100 / baseline if baseline else None
        metrics[field] = values
    return metrics


def compare(args):
    require(sys.platform.startswith("linux"), "Comparison resource units are defined for Linux")
    output, work = args.output_root.absolute(), args.work_root.absolute()
    require(output != work and not output.is_relative_to(work) and not work.is_relative_to(output),
            "Output and disposable work roots must be separate")
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    work.mkdir(mode=0o700, parents=True, exist_ok=False)
    summary = {"schema": "cell.cold-comparison.v1", "status": "running", "cases": [],
               "order": ORDER, "runs_per_binary_per_size": 4, "cold_child_timeout_seconds": CHILD_TIMEOUT,
               "scope": "same-byte final-state new-process cold recovery; OS caches uncontrolled",
               "resource_scope": "wait4 exact child; includes verification/teardown, unlike Rust open_ms",
               "io_scope": "OS rusage block counters, not logical budget, bytes or syscall counts",
               "allocation_scope": "no full-process allocator instrumentation; budgets are not heap measurements"}
    write_json(output / "summary.json", summary)
    try:
        bindings = {"baseline": validate_binding(args.baseline_build),
                    "candidate": validate_binding(args.candidate_build)}
        matching_inputs(bindings["baseline"], bindings["candidate"])
        gate = args.gate_root.resolve(strict=True)
        head = bindings["candidate"]["source_before"]["commit"]
        gate_data = gate_summary(gate, head)
        require(gate_data["binary"]["sha256"] == bindings["candidate"]["binary"]["sha256"],
                "Candidate comparison binary differs from the passed gate")
        summary["binaries"] = bindings
        summary["binding_files"] = {"baseline": file_receipt(args.baseline_build),
                                    "candidate": file_receipt(args.candidate_build)}
        seen_pids = set()
        for nodes in args.nodes:
            case = selected_case(gate_data, nodes)
            source = args.sample_work_root.resolve(strict=True) / f"case-{nodes}" / str(nodes)
            case_output = output / f"case-{nodes}"
            case_output.mkdir(mode=0o700)
            frozen = work / f"frozen-{nodes}"
            manifest, request, input_info = freeze_input(
                source, gate / f"case-{nodes}" / "raw" / str(nodes), frozen, case_output, nodes, case)
            result = {"nodes": nodes, "status": "running", "input": input_info, "trials": []}
            summary["cases"].append(result)
            write_json(output / "summary.json", summary)
            for index, side in enumerate(ORDER, 1):
                binding = bindings[side]
                verify_file_receipt(binding["binary"])
                trial_output = case_output / f"trial-{index:02}-{side}"
                trial_output.mkdir(mode=0o700)
                clone = work / f"trial-{nodes}-{index:02}"
                trial = {"index": index, "side": side, "status": "running",
                         "input_manifest_sha256": input_info["manifest_sha256"],
                         "binary_sha256": binding["binary"]["sha256"]}
                result["trials"].append(trial)
                try:
                    shutil.copytree(frozen, clone)
                    require(tree_manifest(clone) == manifest, "Trial clone is not the exact frozen input")
                    env = os.environ.copy()
                    env.update(CELL_S0_ROOT=str(work), CELL_S0_COLD_DIR=str(clone),
                               CELL_REFERENCE_BUDGET_TRACE="1")
                    command = [binding["binary"]["path"], "--ignored", "--exact", FINAL_TEST,
                               "--nocapture", "--test-threads=1"]
                    receipt = measured_child(command, binding["source_before"]["root"],
                                             trial_output, CHILD_TIMEOUT, env)
                    events_path = clone / "events.jsonl"
                    if events_path.exists():
                        copy_new(events_path, trial_output / "events.jsonl")
                    events = [parse_json(line) for line in events_path.read_text().splitlines()] if events_path.exists() else []
                    verification = validate_final_events(
                        events, (trial_output / "child.stdout.log").read_text(),
                        (trial_output / "child.stderr.log").read_text(), receipt, request)
                    require(receipt["pid"] not in seen_pids, "Comparison did not use distinct child PIDs")
                    seen_pids.add(receipt["pid"])
                    for name in oracle_names(request):
                        require(digest(clone / name) == digest(frozen / name),
                                f"Child changed its frozen expectation: {name}")
                    resources = receipt["resources"]
                    metrics = {"open_ms": verification["open_ms"],
                               "child_wall_seconds": receipt["wall_seconds"]}
                    for key in ("user_cpu_seconds", "system_cpu_seconds", "max_rss_bytes",
                                "minor_page_faults", "major_page_faults", "block_inputs", "block_outputs"):
                        metrics[key] = resources[key]
                    trial.update(status="passed", process=receipt, metrics=metrics, verification=verification,
                                 input_verified_files=manifest["file_count"], input_verified_bytes=manifest["file_bytes"])
                except Exception as error:
                    trial.update(status="failed", error=f"{type(error).__name__}: {error}")
                    if clone.exists():
                        trial["failure_project"] = archive_failure(clone, trial_output)
                    raise
                finally:
                    if clone.exists():
                        remove_owned(clone, work)
                        trial["owned_clone_removed"] = True
                    write_json(trial_output / "result.json", trial)
                    write_json(output / "summary.json", summary)
                print(f"Comparison {nodes} {index}/{len(ORDER)} {side}: "
                      f"open={trial['metrics']['open_ms']:.3f} ms, "
                      f"RSS={trial['metrics']['max_rss_bytes']} B", flush=True)
            require(tree_manifest(frozen) == manifest, "Frozen input changed during trials")
            require(manifest_digest(tree_manifest(source / "project.cell")) ==
                    input_info["source_project_manifest_sha256"], "Original gate project changed")
            result.update(status="passed", metrics=comparison_stats(result["trials"]))
            remove_owned(frozen, work)
            result["frozen_work_copy_removed"] = True
            write_json(case_output / "summary.json", result)
            write_json(output / "summary.json", summary)
        for binding in bindings.values():
            before = binding["source_before"]
            require(source_snapshot(before["root"], before["commit"]) == before,
                    "Source changed during comparison")
            verify_file_receipt(binding["binary"])
        summary["status"] = "passed"
    except Exception as error:
        summary.update(status="failed", error=f"{type(error).__name__}: {error}")
        print(summary["error"], file=sys.stderr, flush=True)
    write_json(output / "summary.json", summary)
    return 0 if summary["status"] == "passed" else 1


def node_sizes(value):
    try:
        sizes = [int(part) for part in value.split(",")]
    except ValueError as error:
        raise argparse.ArgumentTypeError("Use positive distinct comma-separated node counts") from error
    if not sizes or any(size < 1 for size in sizes) or len(set(sizes)) != len(sizes):
        raise argparse.ArgumentTypeError("Use positive distinct comma-separated node counts")
    return sizes


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    build = commands.add_parser("prepare", help="Build/freeze an exact clean source binary")
    build.add_argument("--source-root", type=Path, required=True)
    build.add_argument("--expected-head", required=True)
    build.add_argument("--output-root", type=Path, required=True)
    build.add_argument("--binary-output", type=Path, required=True)
    build.add_argument("--gate-root", type=Path)
    build.add_argument("--build-timeout-seconds", type=int, default=1200)
    measure = commands.add_parser("compare", help="Run original final-cold oracle on identical inputs")
    measure.add_argument("--baseline-build", type=Path, required=True)
    measure.add_argument("--candidate-build", type=Path, required=True)
    measure.add_argument("--gate-root", type=Path, required=True)
    measure.add_argument("--sample-work-root", type=Path, required=True)
    measure.add_argument("--work-root", type=Path, required=True)
    measure.add_argument("--output-root", type=Path, required=True)
    measure.add_argument("--nodes", type=node_sizes, default=[600, 800])
    observer = commands.add_parser("observe", help=argparse.SUPPRESS)
    observer.add_argument("--cwd", type=Path, required=True)
    observer.add_argument("--output-root", type=Path, required=True)
    observer.add_argument("--timeout-seconds", type=float, required=True)
    observer.add_argument("child_command", nargs=argparse.REMAINDER)
    args = parser.parse_args(argv)
    if args.command == "observe":
        command = args.child_command[1:] if args.child_command[:1] == ["--"] else args.child_command
        require(command and args.timeout_seconds > 0, "Observer requires a bounded command")

        def interrupted(_signum, _frame):
            raise RuntimeError("Observer interrupted; terminate only its exact child")

        signal.signal(signal.SIGTERM, interrupted)
        receipt = run_child(command, args.cwd, args.output_root, "child", args.timeout_seconds)
        return 0 if successful(receipt) else 1
    if args.command == "prepare":
        if args.build_timeout_seconds < 1:
            parser.error("Build timeout must be positive")
        try:
            prepare(args)
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            print(f"Binary preparation failed: {type(error).__name__}: {error}", file=sys.stderr)
            return 1
        return 0
    return compare(args)


if __name__ == "__main__":
    raise SystemExit(main())
