#!/usr/bin/env python3
"""Compare two Release cloth_stress executables with an identical fixture.

Alternate run order. Reject changes in trajectory or in contact metrics,
rather than reporting them as an apples-to-apples speedup.
"""

import argparse
import csv
import io
import math
from pathlib import Path
import statistics
import subprocess
import sys

TIMINGS = ("p50_ms", "p95_ms", "p99_ms")
COUNTERS = ("peak_candidates", "total_projections", "rollbacks", "overflows")
REQUIRED = {
    "preset", "fabric", "instances", "warmup", "steps", "checksum",
    "contact_enabled", *TIMINGS, *COUNTERS,
}


def sample(executable, args, instances):
    command = [
        str(executable.resolve(strict=True)),
        "--preset", args.preset, "--fabric", args.fabric,
        "--instances", str(instances), "--warmup", str(args.warmup),
        "--steps", str(args.steps),
    ]
    if args.cpu is not None:
        command[:0] = ["taskset", "-c", str(args.cpu)]
    completed = subprocess.run(command, check=True, text=True,
                               stdout=subprocess.PIPE, timeout=180)
    reader = csv.DictReader(io.StringIO(completed.stdout))
    rows = list(reader)
    fields = set(reader.fieldnames or ())
    worker_fields = {"workers_requested", "workers_used"}
    if len(rows) != 1 or fields not in (REQUIRED, REQUIRED | worker_fields):
        raise ValueError(f"unexpected benchmark CSV from {executable.name}")
    row = rows[0]
    if fields != REQUIRED:
        if any(int(row.pop(key)) != 1 for key in worker_fields):
            raise ValueError("compare_stress compares serial solver versions; use profile_workers for parallelism")
    actual = tuple(int(row[key]) for key in ("instances", "warmup", "steps"))
    if actual != (instances, args.warmup, args.steps):
        raise ValueError(f"benchmark changed the requested run: {actual!r}")
    if row["preset"].lower() != args.preset or row["fabric"].lower() != args.fabric:
        raise ValueError("benchmark changed the requested scene or fabric")
    if row["contact_enabled"].lower() != "true":
        raise ValueError("comparison requires contact to remain enabled")
    if any(int(row[k]) < 0 for k in COUNTERS) or int(row["rollbacks"]) or int(row["overflows"]):
        raise ValueError(f"collision budget or rollback failure: {row}")
    times = tuple(float(row[k]) for k in TIMINGS)
    if any(not math.isfinite(t) or t <= 0 for t in times) or times != tuple(sorted(times)):
        raise ValueError(f"benchmark reported invalid time percentiles: {times!r}")
    if not row["checksum"] or int(row["checksum"].removeprefix("0x"), 16) == 0:
        raise ValueError("missing trajectory checksum")
    return row


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("baseline", type=Path)
    p.add_argument("optimized", type=Path)
    p.add_argument("--preset", choices=("sewn", "fold", "coupled"), default="sewn")
    p.add_argument("--fabric", choices=("satin", "cotton"), default="satin")
    p.add_argument("--instances", type=int, nargs="+", choices=(1, 4, 16), default=[1, 4, 16])
    p.add_argument("--warmup", type=int, default=70)
    p.add_argument("--steps", type=int, default=120)
    p.add_argument("--runs", type=int, choices=range(1, 7), default=3)
    p.add_argument("--cpu", type=int, help="optional Linux taskset affinity for both binaries")
    p.add_argument("--output", type=Path, required=True, help="new CSV; never overwrites")
    args = p.parse_args()
    if not (0 <= args.warmup <= 300 and 1 <= args.steps <= 300):
        p.error("warmup must be 0..300 and steps must be 1..300")
    if args.cpu is not None and args.cpu < 0:
        p.error("--cpu must be non-negative")
    if args.output.exists():
        p.error("output already exists")
    results = []
    summaries = []
    paths = {"baseline": args.baseline, "optimized": args.optimized}
    exact = REQUIRED.difference(TIMINGS)
    for instances in args.instances:
        medians = {"baseline": [], "optimized": []}
        reference = None
        for trial in range(args.runs):
            order = ("baseline", "optimized") if trial % 2 == 0 else ("optimized", "baseline")
            for variant in order:
                data = sample(paths[variant], args, instances)
                evidence = {k: data[k] for k in exact}
                if reference is None:
                    reference = evidence
                elif evidence != reference:
                    changed = {k: (reference[k], data[k]) for k in exact if reference[k] != data[k]}
                    raise ValueError(f"non-equivalent outputs for {instances} instances: {changed!r}")
                results.append({"variant": variant, "trial": trial + 1, **data})
                medians[variant].append(float(data["p95_ms"]))
        base, opt = (statistics.median(medians[k]) for k in ("baseline", "optimized"))
        summaries.append((instances, base, opt, 100.0 * (1.0 - opt / base)))
    with args.output.open("x", newline="", encoding="utf-8") as out:
        writer = csv.DictWriter(out, fieldnames=list(results[0].keys()))
        writer.writeheader()
        writer.writerows(results)
    for n, base, opt, reduction in summaries:
        print(f"{n:2} fixtures | p95 {base:7.3f} -> {opt:7.3f} ms | {reduction:6.1f}% reduction | exact trajectory and contact counters")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError) as e:
        print(f"compare_stress: {e}", file=sys.stderr)
        sys.exit(1)
