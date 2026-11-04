#!/usr/bin/env python3
"""Run unchanged formal S0 workloads independently and retain red evidence.

The Rust harness owns the recipe and assertions. Cold children default to 120 seconds.
This launcher builds one Release test executable, isolates each size, and cannot
turn a missing outcome or a successful zero-test invocation into a pass.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import signal
import subprocess
import tarfile
import time
import tomllib


ROOT = Path(__file__).resolve().parent.parent
TEST = "blueprint_storage_s0_native_baseline"
RETAINED_HISTORY_LIMIT = 1000
CHILDREN = (
    "s0_cold_child", "s0_cold_reopen_history_child",
    "s0_cold_redo_child", "s0_cold_final_reopen_child",
)


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n")


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def source_state():
    return {
        "commit": git("rev-parse", "HEAD"),
        "tracked_changes": git("status", "--porcelain", "--untracked-files=no"),
        "cargo_lock_sha256": digest(ROOT / "Cargo.lock"),
        "toolchain_sha256": digest(ROOT / "rust-toolchain.toml"),
    }


def execute(command, output, prefix, timeout, env=None):
    """Only terminate our process group, including an owned cold child."""
    started = time.monotonic()
    receipt = {"command": [str(p) for p in command], "timeout_seconds": timeout}
    with (output / f"{prefix}.stdout.log").open("wb") as stdout:
        with (output / f"{prefix}.stderr.log").open("wb") as stderr:
            try:
                process = subprocess.Popen(
                    command, cwd=ROOT, env=env, stdout=stdout, stderr=stderr,
                    start_new_session=True,
                )
                receipt["pid"] = process.pid
                try:
                    receipt["exit_code"] = process.wait(timeout=timeout)
                    receipt["timed_out"] = False
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    receipt["exit_code"] = process.wait()
                    receipt["timed_out"] = True
            except OSError as error:
                receipt.update(exit_code=None, timed_out=False, error=str(error))
    receipt["seconds"] = time.monotonic() - started
    write_json(output / f"{prefix}.receipt.json", receipt)
    return receipt


def build(output, timeout):
    command = [
        "cargo", "test", "--locked", "--release", "-j2", "-p",
        "blueprint_editor", "--features", "memory-first-authoring", "--test",
        "blueprint_storage_s0", "--no-run", "--message-format=json",
    ]
    result = execute(command, output, "build", timeout)
    if result["exit_code"] != 0 or result["timed_out"]:
        raise RuntimeError("Release build failed; see build receipt and raw logs")
    binaries = set()
    for line in (output / "build.stdout.log").read_text().splitlines():
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if (event.get("reason") == "compiler-artifact"
                and event.get("target", {}).get("name") == "blueprint_storage_s0"
                and event.get("profile", {}).get("test")
                and event.get("executable")):
            binaries.add(Path(event["executable"]).resolve())
    if len(binaries) != 1:
        raise RuntimeError(f"Expected one exact S0 test executable, got {len(binaries)}")
    return binaries.pop()


def retain_evidence(run_dir, sample_dir, output, failed, archive_limit):
    """Keep raw logs/expected data; archive small failing QA projects separately."""
    if run_dir.exists():
        shutil.copytree(
            run_dir, output / "raw", ignore=shutil.ignore_patterns("project.cell"),
            symlinks=True,
        )
    project = sample_dir / "project.cell"
    archive = {"status": "not_present", "max_uncompressed_bytes": archive_limit}
    if project.is_dir():
        files = [p for p in project.rglob("*") if p.is_file() and not p.is_symlink()]
        total = sum(p.stat().st_size for p in files)
        archive.update(files=len(files), uncompressed_bytes=total)
        if failed and total <= archive_limit:
            destination = output / "failed-project.tar.gz"
            with tarfile.open(destination, "w:gz", compresslevel=3) as bundle:
                bundle.add(project, arcname="project.cell")
            archive.update(status="archived", sha256=digest(destination),
                           compressed_bytes=destination.stat().st_size)
        else:
            archive["status"] = "omitted_passed_project" if not failed else "omitted_size_limit"
    write_json(output / "project-archive.json", archive)


def lifecycle_evidence(events, parent_pid, edits):
    """Require the complete ordered multi-process protocol, not a lone PASS flag.

    Rust compares full author/Saved bytes against independently frozen snapshots.
    Here we additionally reject missing phases, skipped history steps, same-process
    substitutes and contradictory receipts before accepting the product outcome.
    """
    issues = []

    def require(condition, message):
        if not condition:
            issues.append(message)

    def one(stage):
        rows = [(index, event) for index, event in enumerate(events)
                if event.get("stage") == stage]
        require(len(rows) == 1, f"Expected exactly one {stage}, got {len(rows)}")
        return rows[0] if len(rows) == 1 else (-1, {})

    def positive_int(value):
        return type(value) is int and value > 0

    complete_index, complete = one("cold_lifecycle_complete")
    require(complete.get("success") is True, "Lifecycle completion is not successful")
    phases = (
        ("initial", "initial_pid", "cold_open", "cold_continue_save", "cold_child_exit"),
        ("history", "history_pid", "cold_reopen_open", "cold_reopen_checked", "cold_history_child_exit"),
        ("redo", "redo_pid", "cold_redo_reopen_open", "cold_redo_reopen_checked", "cold_redo_child_exit"),
        ("final", "final_pid", "cold_final_reopen_open", "cold_final_reopen_checked", "cold_final_child_exit"),
    )
    pids = [parent_pid] + [complete.get(key) for _, key, *_ in phases]
    require(all(positive_int(pid) for pid in pids), "Missing real parent/child PID")
    require(len(set(pid for pid in pids if positive_int(pid))) == len(pids),
            "Parent and four cold children must be distinct processes")
    receipts = {}
    verified_states = {}
    previous_exit = -1
    for phase, pid_key, opening, checked, exited in phases:
        pid = complete.get(pid_key)
        open_index, opened = one(opening)
        checked_index, verified = one(checked)
        exit_index, exit_event = one(exited)
        require(previous_exit < open_index < checked_index < exit_index < complete_index,
                f"{phase}: open/check/exit order is incomplete or inconsistent")
        for label, event in [(opening, opened), (checked, verified), (exited, exit_event)]:
            require(event.get("pid") == pid and positive_int(pid), f"{label}: PID mismatch")
            require(event.get("error") is None, f"{label}: contains an error")
        require(verified.get("success") is True, f"{checked}: not successful")
        require(exit_event.get("success") is True and exit_event.get("exit_code") == 0,
                f"{exited}: child did not actually exit successfully")
        receipts[phase] = {"pid": pid, "open_index": open_index,
                           "checked_index": checked_index, "exit_index": exit_index}
        verified_states[phase] = verified
        previous_exit = exit_index

    initial = verified_states["initial"]
    last_cursor = initial.get("cursor")
    last_revision = initial.get("author_revision")
    last_history = initial.get("history_counts")
    require(isinstance(last_cursor, dict) and type(last_revision) is int
            and isinstance(last_history, dict), "Initial Save lacks its exact author/history state")
    initial_undo = last_history.get("undo_len") if isinstance(last_history, dict) else None
    valid_stack = (positive_int(initial_undo) and initial_undo <= RETAINED_HISTORY_LIMIT
                   and last_history.get("redo_len") == 0)
    require(valid_stack, "Initial Save lacks a valid retained Undo window")
    count = min(edits + 1, initial_undo) if valid_stack else 0
    evicted = edits + 1 - count
    require(complete.get("undo_steps") == complete.get("redo_steps") == count,
            "Lifecycle does not cover the continuation and exact retained workload suffix")
    require(complete.get("evicted_workload_steps", 0) == evicted,
            "Lifecycle reports an unexpected workload eviction count")

    def matches_state(event, label):
        require(event.get("cursor") == last_cursor
                and event.get("author_revision") == last_revision
                and event.get("history_counts") == last_history,
                f"{label}: author/cursor/history state differs across the lifecycle boundary")

    last_redo_index = -1
    for direction, phase, delta in [("undo", "history", -1), ("redo", "redo", 1)]:
        rows = [(index, event) for index, event in enumerate(events)
                if event.get("stage") == f"cold_history_{direction}"]
        require(len(rows) == count, f"{direction}: expected {count} actual history steps")
        require([event.get("step") for _, event in rows] == list(range(1, count + 1)),
                f"{direction}: missing, duplicate or reordered step")
        receipt = receipts[phase]
        matches_state(verified_states[phase], f"{phase} reopen")
        require(verified_states[phase].get("dirty") is (phase == "redo"),
                f"{phase} reopen: wrong Saved/author dirty state")
        for index, event in rows:
            require(receipt["checked_index"] < index < receipt["exit_index"],
                    f"{direction}: step outside its verified cold process")
            require(event.get("pid") == receipt["pid"] and event.get("phase") == phase,
                    f"{direction}: step from the wrong process or phase")
            require(event.get("success") is True and event.get("error") is None,
                    f"{direction}: unsuccessful history step")
            step = event.get("step")
            if type(step) is int:
                expected_index = edits + 1 - step if direction == "undo" else evicted + step
                require(event.get("state_index", expected_index if evicted == 0 else None) == expected_index,
                        f"{direction}: step does not use the exact retained workload snapshot")
            require(event.get("steps") == count and event.get("saved_unchanged") is True,
                    f"{direction}: incomplete history coverage or changed Saved")
            before, after = event.get("before_cursor", {}), event.get("after_cursor", {})
            before_seq, after_seq = before.get("seq"), after.get("seq")
            require(type(before_seq) is int and type(after_seq) is int
                    and after_seq == before_seq + 1
                    and before.get("session") is not None
                    and before.get("session") == after.get("session"),
                    f"{direction}: history command did not advance its exact cursor once")
            require(before == last_cursor,
                    f"{direction}: history cursor has a gap across steps/processes")
            require(event.get("before_revision") == last_revision,
                    f"{direction}: author revision has a gap across steps/processes")
            require(event.get("flush_seq") == after_seq,
                    f"{direction}: recovery flush does not cover the accepted cursor")
            require(event.get("after_revision") == event.get("expected_author_revision")
                    and type(event.get("after_revision")) is int,
                    f"{direction}: restored author revision differs from its snapshot")
            require(isinstance(event.get("expected_author_digest"), str)
                    and event.get("actual_author_digest") == event.get("expected_author_digest"),
                    f"{direction}: author digest differs from the frozen oracle")
            before_history = event.get("before_history_counts", {})
            after_history = event.get("after_history_counts", {})
            require(before_history == last_history,
                    f"{direction}: history stacks have a gap across steps/processes")
            for key, change in [("undo_len", delta), ("redo_len", -delta)]:
                first, last = before_history.get(key), after_history.get(key)
                require(type(first) is int and type(last) is int
                        and first >= 0 and last >= 0 and last == first + change,
                        f"{direction}: {key} did not move exactly one original entry")
            last_cursor, last_revision, last_history = after, event.get("after_revision"), after_history
            if direction == "redo":
                last_redo_index = index

    roundtrip_index, roundtrip = one("cold_history_roundtrip")
    save_index, saved = one("cold_history_save")
    redo = receipts["redo"]
    require(redo["checked_index"] < last_redo_index < roundtrip_index < save_index < redo["exit_index"],
            "History roundtrip and Preserve Save must complete in the redo child")
    for label, event in [("roundtrip", roundtrip), ("history Save", saved)]:
        require(event.get("pid") == redo["pid"] and event.get("success") is True
                and event.get("error") is None, f"{label}: missing successful receipt")
    matches_state(saved, "History Preserve Save")
    require(saved.get("dirty") is False, "History Preserve Save leaves dirty author state")
    matches_state(verified_states["final"], "Final reopen")
    require(verified_states["final"].get("dirty") is False,
            "Final reopen does not restore the clean saved state")
    sample_index, _ = one("sample_complete")
    require(complete_index < sample_index, "Sample completed before its lifecycle proof")
    require(not any(event.get("error") is not None or "timeout" in event.get("stage", "")
                    for event in events), "Lifecycle contains an error or timeout event")
    return {"passed": not issues, "issues": issues, "phases": receipts,
            "expected_undo_steps": count if valid_stack else None,
            "expected_redo_steps": count if valid_stack else None,
            "evicted_workload_steps": evicted if valid_stack else None}


def read_outcome(sample_dir, parent_pid, nodes, edits):
    path = sample_dir / "outcome.json"
    if not path.is_file():
        return False, {"error": "Rust outcome.json missing; sample not proven"}
    outcome = None
    try:
        outcome = json.loads(path.read_text())
        events_path = sample_dir / "events.jsonl"
        events = [json.loads(line) for line in events_path.read_text().splitlines()] if events_path.exists() else []
    except (OSError, ValueError) as error:
        return False, {"rust_outcome": outcome, "error": f"Incomplete evidence: {error}"}
    complete = any(e.get("stage") == "sample_complete" for e in events)
    cold = [e for e in events if e.get("stage") == "cold_open" and not e.get("error")]
    child_pids = {e["pid"] for e in cold
                  if isinstance(e.get("pid"), int) and e["pid"] != parent_pid}
    distinct_child = bool(child_pids)
    continued = any(e.get("stage") == "cold_continue_title" and not e.get("error") for e in events)
    continued_saved = any(e.get("stage") == "cold_continue_save"
                          and e.get("success") is True and not e.get("error")
                          and e.get("pid") in child_pids for e in events)
    recipe_matches = (outcome.get("requested_nodes") == nodes
                      and outcome.get("edits") == edits
                      and outcome.get("construction_mode") == "formal")
    lifecycle = lifecycle_evidence(events, parent_pid, edits)
    passed = (outcome.get("passed_headless_sample") is True and recipe_matches
              and complete and distinct_child and continued and continued_saved
              and lifecycle["passed"])
    return passed, {"rust_outcome": outcome, "recipe_matches": recipe_matches,
                    "sample_complete": complete, "new_process_open": distinct_child,
                    "cold_continue": continued, "cold_continue_save": continued_saved,
                    "cold_lifecycle": lifecycle,
                    "cold_attempted": any(e.get("stage") in ("cold_open", "cold_child_exit", "cold_child_timeout") for e in events)}


def classify(result, proof, passed, source_unchanged):
    if not source_unchanged or result["timed_out"] or result["exit_code"] is None or proof.get("error"):
        return "test infrastructure ERROR"
    if passed and result["exit_code"] == 0:
        return "cold PASS"
    if proof.get("rust_outcome", {}).get("passed_headless_sample") is False and result["exit_code"] != 0:
        return "cold FAIL" if proof.get("cold_attempted") else "product precondition BLOCKED"
    return "test infrastructure ERROR"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-root", type=Path, required=True)
    parser.add_argument("--output-root", type=Path, required=True)
    parser.add_argument("--nodes", default="100,600,800")
    parser.add_argument("--edits", type=int, default=12)
    parser.add_argument("--case-timeout-seconds", type=int, default=1200)
    parser.add_argument("--cold-child-timeout-seconds", type=int, default=120)
    parser.add_argument("--build-timeout-seconds", type=int, default=1200)
    parser.add_argument("--archive-failed-max-mib", type=int, default=128)
    parser.add_argument("--binary", type=Path,
                        help="Explicit prebuilt harness; source correspondence is not proved")
    args = parser.parse_args()
    nodes = [int(n) for n in args.nodes.split(",")]
    if (not nodes or len(set(nodes)) != len(nodes) or min(nodes) < 1
            or args.edits < 0 or args.case_timeout_seconds < 1
            or args.build_timeout_seconds < 1 or args.cold_child_timeout_seconds < 1
            or args.archive_failed_max_mib < 0):
        parser.error("Require distinct positive sizes, nonnegative edits/archive size and positive timeouts")
    output = args.output_root.absolute()
    work = args.work_root.absolute()
    if output == work or output.is_relative_to(work) or work.is_relative_to(output):
        parser.error("Evidence and QA work roots must be separate directories")
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    summary = {"status": "running", "cases": [], "nodes": nodes, "edits": args.edits,
               "construction": "formal", "cold_child_timeout_seconds": args.cold_child_timeout_seconds,
               "cold_processes_per_sample": 4,
               "maximum_history_steps_per_direction": min(args.edits + 1, RETAINED_HISTORY_LIMIT),
               "scope": "Headless Native S0 with independent processes and exact retained workload history"}
    try:
        work.mkdir(mode=0o700, parents=True, exist_ok=False)
        before = source_state()
        if before["tracked_changes"]:
            raise RuntimeError("Tracked source differs from HEAD; refusing unfrozen source")
        toolchain = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]
        summary["provenance"] = {**before, "platform": platform.platform(), "toolchain": toolchain}
        write_json(output / "summary.json", summary)
        binary = args.binary.resolve() if args.binary else build(output, args.build_timeout_seconds)
        binary_sha = digest(binary)
        summary["binary"] = {"path": str(binary), "sha256": binary_sha,
                             "origin": "explicit prebuilt; correspondence unproved" if args.binary else "Cargo artifact built in this invocation"}
        listing = execute([str(binary), "--list"], output, "test-list", 30)
        test_list = (output / "test-list.stdout.log").read_text()
        if listing["exit_code"] != 0 or any(f"{t}: test" not in test_list.splitlines() for t in (TEST, *CHILDREN)):
            raise RuntimeError("Executable does not expose the exact S0 parent and all four cold children")
        if source_state() != before:
            raise RuntimeError("Source changed during build")
        for count in nodes:
            case_name = f"case-{count}"
            case_output = output / case_name
            case_output.mkdir(mode=0o700)
            case = {"nodes": count, "status": "running"}
            summary["cases"].append(case)
            write_json(output / "summary.json", summary)
            print(f"Starting formal {count}/{args.edits}; source {before['commit']}", flush=True)
            run_dir = work / case_name
            sample_dir = run_dir / str(count)
            try:
                if source_state() != before or digest(binary) != binary_sha:
                    raise RuntimeError("Frozen source or executable changed")
                env = os.environ.copy()
                env.update(CELL_S0_ROOT=str(work), CELL_S0_RUN=case_name,
                           CELL_S0_NODES=str(count), CELL_S0_EDITS=str(args.edits),
                           CELL_S0_CONSTRUCTION="formal",
                           CELL_S0_COLD_CHILD_TIMEOUT_SECONDS=str(args.cold_child_timeout_seconds))
                result = execute([str(binary), "--ignored", "--exact", TEST, "--nocapture",
                                  "--test-threads=1"], case_output, "parent",
                                 args.case_timeout_seconds, env)
                passed, proof = read_outcome(sample_dir, result.get("pid"), count, args.edits)
                source_unchanged = source_state() == before and digest(binary) == binary_sha
                classification = classify(result, proof, passed, source_unchanged)
                case.update(process=result, proof=proof, source_unchanged=source_unchanged,
                            classification=classification,
                            status="passed" if classification == "cold PASS" else "failed")
            except Exception as error:
                case.update(status="failed", classification="test infrastructure ERROR",
                            error=f"{type(error).__name__}: {error}")
            try:
                retain_evidence(run_dir, sample_dir, case_output, case["status"] != "passed",
                                args.archive_failed_max_mib * 1024 * 1024)
            except Exception as error:
                case.update(status="failed", classification="test infrastructure ERROR",
                            evidence_error=f"{type(error).__name__}: {error}")
            write_json(case_output / "gate-outcome.json", case)
            write_json(output / "summary.json", summary)
            print(f"Formal {count}/{args.edits}: {case['classification']}", flush=True)
        summary["status"] = "passed" if all(c["status"] == "passed" for c in summary["cases"]) else "failed"
    except Exception as error:
        summary.update(status="blocked", classification="test infrastructure ERROR",
                       error=f"{type(error).__name__}: {error}")
    write_json(output / "summary.json", summary)
    print("Cold gate: " + " | ".join(f"{c['nodes']}={c['classification']}" for c in summary["cases"]), flush=True)
    print(json.dumps(summary, ensure_ascii=False, indent=2), flush=True)
    return 0 if summary["status"] == "passed" else 1


if __name__ == "__main__":
    raise SystemExit(main())
