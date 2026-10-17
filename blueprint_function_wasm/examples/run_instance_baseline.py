#!/usr/bin/env python3
"""External wall supervisor for the prebuilt E1 binary, including its C2 children.

No Cargo, shell, build cache, or guest on this supervisor process. Output is a new directory.
This is a test process-group boundary, not an OS memory or security sandbox.
"""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("plan", type=Path)
    parser.add_argument("helper", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--timeout", type=float, default=180)
    args = parser.parse_args()
    if os.name != "posix" or not 1 <= args.timeout <= 600:
        parser.error("requires POSIX and 1..600 seconds timeout")
    args.output.mkdir(parents=True, exist_ok=False)
    command = [str(args.binary.resolve(strict=True)), str(args.plan.resolve(strict=True)),
               str(args.helper.resolve(strict=True)), str(args.output.resolve() / "raw.json")]
    start = time.monotonic()
    timed_out = False
    with (args.output / "stdout.txt").open("xb") as stdout, (args.output / "stderr.txt").open("xb") as stderr:
        child = subprocess.Popen(command, stdout=stdout, stderr=stderr, start_new_session=True)
        try:
            child.wait(timeout=args.timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
        finally:
            # Also retire orphan descendants after an abnormal/early harness exit.
            try:
                os.killpg(child.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            if child.poll() is None:
                try:
                    child.wait(timeout=1)
                except subprocess.TimeoutExpired:
                    pass
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()
    receipt = {"command": command, "exit_code": child.returncode, "timed_out": timed_out,
               "elapsed_seconds": time.monotonic()-start, "wall_budget_seconds": args.timeout,
               "direct_child_reaped": True, "descendant_reap_claim": False,
               "note": "Process-group TERM/KILL requested; only direct child wait is proven. No OS RSS cap."}
    (args.output / "supervisor.json").write_text(json.dumps(receipt, indent=2)+"\n", encoding="utf-8")
    return 1 if timed_out or child.returncode != 0 else 0


if __name__ == "__main__":
    raise SystemExit(main())
