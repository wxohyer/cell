#!/usr/bin/env python3
"""Run unchanged formal S0 workloads independently and retain red evidence.

The Rust harness owns the recipe, assertions, and 120-second cold-child timeout.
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
CHILD = "s0_cold_child"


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
    passed = (outcome.get("passed_headless_sample") is True and recipe_matches
              and complete and distinct_child and continued and continued_saved)
    return passed, {"rust_outcome": outcome, "recipe_matches": recipe_matches,
                    "sample_complete": complete, "new_process_open": distinct_child,
                    "cold_continue": continued, "cold_continue_save": continued_saved,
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
    parser.add_argument("--build-timeout-seconds", type=int, default=1200)
    parser.add_argument("--archive-failed-max-mib", type=int, default=128)
    parser.add_argument("--binary", type=Path,
                        help="Explicit prebuilt harness; source correspondence is not proved")
    args = parser.parse_args()
    nodes = [int(n) for n in args.nodes.split(",")]
    if (not nodes or len(set(nodes)) != len(nodes) or min(nodes) < 1
            or args.edits < 0 or args.case_timeout_seconds < 1
            or args.build_timeout_seconds < 1 or args.archive_failed_max_mib < 0):
        parser.error("Require distinct positive sizes, nonnegative edits/archive size and positive timeouts")
    output = args.output_root.absolute()
    work = args.work_root.absolute()
    if output == work or output.is_relative_to(work) or work.is_relative_to(output):
        parser.error("Evidence and QA work roots must be separate directories")
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    summary = {"status": "running", "cases": [], "nodes": nodes, "edits": args.edits,
               "construction": "formal", "cold_child_timeout_seconds": 120,
               "scope": "Headless Native S0; not GUI, browser, OS cache coldness or 1000-edit acceptance"}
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
        if listing["exit_code"] != 0 or any(f"{t}: test" not in test_list.splitlines() for t in (TEST, CHILD)):
            raise RuntimeError("Executable does not expose both exact S0 tests")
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
                           CELL_S0_CONSTRUCTION="formal")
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
