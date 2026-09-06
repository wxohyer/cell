#!/usr/bin/env python3
"""Prepare and measure a public, guided repository collaboration trial.

This runner never calls a model or supplies a repair. The participant edits the
isolated checkout between `check --phase before` and `check --phase after`.
"""
import argparse
import difflib
import hashlib
import json
import os
from pathlib import Path
import re
import resource
import signal
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "docs/development/fixtures/astra"
SUITE = json.loads((FIXTURES / "tasks.json").read_text())


def git(checkout, *args):
    return subprocess.check_output(["git", "-C", str(checkout), *args], text=True).strip()


def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n")


def dirty_paths(checkout):
    return set(git(checkout, "diff", "--name-only").splitlines()) | set(
        git(checkout, "diff", "--cached", "--name-only").splitlines()
    ) | set(git(checkout, "ls-files", "--others", "--exclude-standard").splitlines())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["init", "seed", "check", "finish"])
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--case", choices=[c["id"] for c in SUITE["cases"]])
    parser.add_argument("--phase", choices=["before", "after"])
    parser.add_argument("--timeout", type=int, default=900)
    args = parser.parse_args()
    output = args.output.resolve()
    checkout = output / "checkout"
    baseline = git(ROOT, "rev-parse", SUITE["baseline"])
    if args.action == "init":
        if output.exists():
            parser.error("output must not already exist")
        output.mkdir(parents=True)
        env = dict(os.environ, GIT_LFS_SKIP_SMUDGE="1")
        subprocess.run(["git", "worktree", "add", "--detach", str(checkout), baseline],
                       cwd=ROOT, env=env, check=True)
        # Materialize every tracked font/asset from the local LFS cache and verify
        # size AND digest. Simsun alone is insufficient for EUI's bundled fonts.
        subprocess.run(["git", "lfs", "checkout"], cwd=checkout, check=True)
        subprocess.run(["python3", "scripts/check_environment.py"], cwd=checkout, check=True)
        save(output / "run.json", {"baseline": baseline,
             "suite_sha256": hashlib.sha256((FIXTURES / "tasks.json").read_bytes()).hexdigest(),
             "started_unix": time.time(), "model": "record separately from host metadata"})
        print(checkout)
        return
    if git(checkout, "rev-parse", "HEAD") != baseline:
        parser.error("checkout HEAD changed; do not reuse another comparison")
    if not args.case:
        parser.error("case required")
    case = next(c for c in SUITE["cases"] if c["id"] == args.case)
    directory = output / case["id"]
    source = checkout / case["file"]
    extra = "eui/tests/astra_property.rs"
    allowed = {case["file"]} | ({extra} if args.case == "T2" else set())
    if args.action == "seed":
        if dirty_paths(checkout) or directory.exists():
            parser.error("seed requires a clean checkout and unused case directory")
        original = source.read_text()
        if original.count(case["before"]) != 1:
            parser.error("fixture no longer matches the fixed baseline")
        directory.mkdir()
        seeded = original.replace(case["before"], case["after"], 1)
        source.write_text(seeded)
        (directory / "seed.txt").write_text(seeded)
        if args.case == "T2":
            (checkout / extra).parent.mkdir(exist_ok=True)
            shutil.copy2(FIXTURES / "astra_property.rs", checkout / extra)
        save(directory / "input.json", case)
        save(directory / "started.json", {"unix": time.time()})
        print(case["prompt"])
        if "follow_up" in case:
            print("FOLLOW-UP: " + case["follow_up"])
        return
    unexpected = dirty_paths(checkout) - allowed
    if unexpected:
        parser.error(f"unrelated changes retained; inspect before continuing: {sorted(unexpected)}")
    if args.action == "check":
        if not args.phase or args.timeout <= 0:
            parser.error("check requires phase and a positive timeout")
        commands = []
        usage_before = resource.getrusage(resource.RUSAGE_CHILDREN)
        for index, command in enumerate(case["commands"]):
            log = directory / f"{args.phase}-{index}.log"
            started = time.monotonic()
            with log.open("wb") as stream:
                process = subprocess.Popen(command, cwd=checkout, stdout=stream,
                                           stderr=subprocess.STDOUT, start_new_session=True)
                try:
                    code = process.wait(timeout=args.timeout)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGTERM)
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        os.killpg(process.pid, signal.SIGKILL)
                        process.wait()
                    code = "timeout"
            if code == 0 and command[:2] == ["cargo", "test"]:
                results = re.findall(r"test result: .*? (\d+) passed; (\d+) failed;", log.read_text())
                if not results or not any(int(passed) + int(failed) for passed, failed in results):
                    code = "empty-test-selection"
            commands.append({"command": command, "exit": code,
                             "seconds": round(time.monotonic() - started, 3),
                             "log": log.name,
                             "sha256": hashlib.sha256(log.read_bytes()).hexdigest()})
        usage_after = resource.getrusage(resource.RUSAGE_CHILDREN)
        # Docs lint cannot establish semantic truth; this explicit fixture check
        # is reported separately from cargo and requires source review as well.
        semantic_doc_check = (case["after"] not in source.read_text()) if args.case == "T1" else None
        save(directory / f"{args.phase}.json", {"commands": commands,
             "semantic_doc_check": semantic_doc_check, "unrelated_paths": sorted(unexpected),
             "child_cpu_seconds": round(usage_after.ru_utime + usage_after.ru_stime
                                         - usage_before.ru_utime - usage_before.ru_stime, 3),
             "child_peak_rss_bytes": usage_after.ru_maxrss * (1 if sys.platform == "darwin" else 1024)})
        print(json.dumps({"case": args.case, "phase": args.phase,
                          "exits": [c["exit"] for c in commands],
                          "semantic_doc_check": semantic_doc_check}))
        return
    if not (directory / "before.json").exists() or not (directory / "after.json").exists():
        parser.error("capture both observations before finish")
    repaired = source.read_text()
    patch = "".join(difflib.unified_diff((directory / "seed.txt").read_text().splitlines(True),
                    repaired.splitlines(True), fromfile="a/" + case["file"], tofile="b/" + case["file"]))
    (directory / "repair.patch").write_text(patch)
    save(directory / "finished.json", {"unix": time.time(), "manual_review_required": case["review"],
          "repair_sha256": hashlib.sha256(patch.encode()).hexdigest()})
    # Only our own seeded file and fixture; never reset the worktree broadly.
    subprocess.run(["git", "restore", "--", case["file"]], cwd=checkout, check=True)
    if args.case == "T2":
        (checkout / extra).unlink()
    print(directory)


if __name__ == "__main__":
    main()
