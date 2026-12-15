#!/usr/bin/env python3
"""Profile worker scaling in a single CPU-only cloth_stress executable.

Every trial uses the same Linux CPU affinity. Medians in the summary are
medians of per-run percentiles, not percentiles pooled across runs.
"""

import argparse
import csv
import hashlib
import io
import json
import math
import os
from pathlib import Path
import platform
import re
import statistics
import subprocess
import sys

TIMINGS = ("p50_ms", "p95_ms", "p99_ms")
COUNTERS = ("peak_candidates", "total_projections", "rollbacks", "overflows")
WORKERS = ("workers_requested", "workers_used")
FIELDS = (
    "preset", "fabric", "instances", "warmup", "steps", *TIMINGS,
    *COUNTERS, "checksum", "contact_enabled", *WORKERS,
)
STATE_FIELDS = tuple(key for key in FIELDS if key not in (*TIMINGS, *WORKERS))


def integer_list(parts, allowed, label):
    raw = [part for arg in parts for part in arg.split(",")]
    if not raw or any(not re.fullmatch(r"[0-9]+", item) for item in raw):
        raise ValueError(f"{label} requires a comma- or space-separated integer list")
    numbers = [int(item) for item in raw]
    if any(n not in allowed for n in numbers) or len(numbers) != len(set(numbers)):
        raise ValueError(f"{label} requires distinct values from {sorted(allowed)}")
    return numbers


def apply_affinity(spec):
    if not hasattr(os, "sched_getaffinity") or not hasattr(os, "sched_setaffinity"):
        raise ValueError("this runner needs Linux process CPU affinity")
    allowed = os.sched_getaffinity(0)
    if spec is None:
        return sorted(allowed)
    requested = set()
    for part in spec.split(","):
        match = re.fullmatch(r"([0-9]+)(?:-([0-9]+))?", part)
        if match is None:
            raise ValueError(f"invalid CPU selector: {part!r}")
        lo = int(match[1])
        hi = int(match[2]) if match[2] is not None else lo
        if not (lo <= hi <= max(allowed)):
            raise ValueError(f"CPU selector {part!r} outside allowed set {sorted(allowed)}")
        requested.update(range(lo, hi + 1))
    if not requested or not requested <= allowed:
        raise ValueError(f"CPU set {sorted(requested)} outside allowed set {sorted(allowed)}")
    os.sched_setaffinity(0, requested)
    if os.sched_getaffinity(0) != requested:
        raise ValueError("could not apply the requested affinity to this process")
    return sorted(requested)


def binary_identity(executable):
    st = executable.stat()
    return (st.st_dev, st.st_ino, st.st_size, st.st_mtime_ns, st.st_ctime_ns)


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def plan(executable, args, sizes, workers):
    for trial in range(args.runs):
        n_shift = trial % len(sizes)
        w_shift = trial % len(workers)
        for w in workers[w_shift:] + workers[:w_shift]:
            for n in sizes[n_shift:] + sizes[:n_shift]:
                stem = f"run-{trial + 1:02d}-instances-{n:02d}-workers-{w:02d}"
                command = [
                    str(executable), "--preset", args.preset, "--fabric", args.fabric,
                    "--instances", str(n), "--workers", str(w),
                    "--warmup", str(args.warmup), "--steps", str(args.measured),
                ]
                yield {"trial": trial + 1, "instances": n, "workers": w,
                       "raw": f"raw/{stem}.csv", "command": command}


def validate(stdout, args, n, w):
    reader = csv.DictReader(io.StringIO(stdout))
    rows = list(reader)
    if reader.fieldnames != list(FIELDS) or len(rows) != 1:
        raise ValueError("expected an exact M7 stress CSV header and one data row")
    row = rows[0]
    if None in row or any(value is None for value in row.values()):
        raise ValueError("malformed stress CSV row")
    if row["preset"] != args.preset or row["fabric"] != args.fabric:
        raise ValueError("benchmark changed the requested scene or fabric")
    for key, expected in (
        ("instances", n), ("warmup", args.warmup), ("steps", args.measured),
        ("workers_requested", w), ("workers_used", min(w, n)),
    ):
        if int(row[key]) != expected:
            raise ValueError(f"{key}: expected {expected}, got {row[key]!r}")
    if row["contact_enabled"] != "true":
        raise ValueError("comparison requires deformable contact to stay enabled")
    if any(int(row[key]) < 0 for key in COUNTERS):
        raise ValueError("negative contact counter")
    if int(row["rollbacks"]) or int(row["overflows"]):
        raise ValueError(f"collision budget or rollback failure: {row!r}")
    times = [float(row[key]) for key in TIMINGS]
    if any(not math.isfinite(t) or t <= 0 for t in times) or times != sorted(times):
        raise ValueError(f"invalid time percentiles: {times!r}")
    checksum = row["checksum"]
    if re.fullmatch(r"[0-9a-fA-F]{16}", checksum) is None or int(checksum, 16) == 0:
        raise ValueError(f"invalid trajectory checksum: {checksum!r}")
    return row


def put_raw(out, raw_relative, stdout, stderr):
    raw = out / raw_relative
    with raw.open("xb") as target:
        target.write(stdout or b"")
    if stderr:
        with raw.with_suffix(".stderr.txt").open("xb") as target:
            target.write(stderr)


def collect(out, jobs, args, identity):
    references = {}
    rows = []
    for job in jobs:
        n, w = job["instances"], job["workers"]
        print(f"trial {job['trial']}/{args.runs}: {n} fixtures, {w} requested workers", flush=True)
        if binary_identity(args.executable) != identity:
            raise ValueError("stress executable changed during the experiment")
        try:
            result = subprocess.run(
                job["command"], capture_output=True, check=False, timeout=args.timeout,
            )
        except subprocess.TimeoutExpired as error:
            put_raw(out, job["raw"], error.stdout, error.stderr)
            raise
        put_raw(out, job["raw"], result.stdout, result.stderr)
        if result.returncode:
            raise ValueError(f"stress exited {result.returncode}; inspect {job['raw']}")
        try:
            row = validate(result.stdout.decode("ascii"), args, n, w)
        except ValueError as error:
            raise ValueError(f"{job['raw']}: {error}") from error
        state = {key: row[key] for key in STATE_FIELDS}
        reference = references.setdefault(n, state)
        if state != reference:
            changed = {key: (reference[key], state[key])
                       for key in STATE_FIELDS if reference[key] != state[key]}
            raise ValueError(f"{job['raw']}: non-equivalent outputs for {n} fixtures: {changed!r}")
        rows.append({"trial": job["trial"], "raw_csv": job["raw"], **row})
    return rows


def summarize(rows, sizes, workers):
    summary = []
    for n in sizes:
        by_workers = {w: [r for r in rows if int(r["instances"]) == n
                          and int(r["workers_requested"]) == w] for w in workers}
        baseline = {key: statistics.median(float(r[key]) for r in by_workers[1])
                    for key in TIMINGS}
        for w in workers:
            group = by_workers[w]
            first = group[0]
            entry = {key: first[key] for key in (*STATE_FIELDS, *WORKERS)}
            entry["runs"] = len(group)
            for key in TIMINGS:
                label = key.removesuffix("_ms")
                times = [float(row[key]) for row in group]
                median = statistics.median(times)
                entry[f"{label}_median_ms"] = f"{median:.6f}"
                entry[f"{label}_min_ms"] = f"{min(times):.6f}"
                entry[f"{label}_max_ms"] = f"{max(times):.6f}"
                entry[f"{label}_speedup_vs_one_worker"] = f"{baseline[key] / median:.4f}"
            summary.append(entry)
    return summary


def write_csv(path, rows):
    with path.open("x", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path, help="one Release cloth_stress binary")
    parser.add_argument("--preset", choices=("sewn", "fold", "coupled"), default="sewn")
    parser.add_argument("--fabric", choices=("satin", "cotton"), default="satin")
    parser.add_argument("--instances", nargs="+", default=["4,16"],
                        help="comma- or space-separated list from 1,4,16 (default: 4,16)")
    parser.add_argument("--workers", nargs="+", default=["1,2,4,8"],
                        help="list from 1,2,4,8, always including 1 (default: 1,2,4,8)")
    parser.add_argument("--warmup", type=int, default=70)
    parser.add_argument("--measured", "--steps", type=int, default=120)
    parser.add_argument("--runs", type=int, choices=range(1, 7), default=3)
    parser.add_argument("--timeout", type=int, default=180,
                        help="per-run timeout in seconds (default: 180)")
    parser.add_argument("--cpus", help="one Linux affinity for ALL runs, e.g. 0-7")
    parser.add_argument("--output-dir", type=Path, required=True, help="new or empty directory")
    args = parser.parse_args()
    if not (0 <= args.warmup <= 1800 and 1 <= args.measured <= 3600 and args.timeout > 0):
        parser.error("warmup must be 0..1800, steps must be 1..3600 and timeout must be positive")
    sizes = integer_list(args.instances, {1, 4, 16}, "--instances")
    workers = integer_list(args.workers, {1, 2, 4, 8}, "--workers")
    if 1 not in workers:
        parser.error("--workers must include 1 for speedup comparisons")
    args.executable = args.executable.resolve(strict=True)
    if not args.executable.is_file() or not os.access(args.executable, os.X_OK):
        parser.error("executable must be an executable file")
    cpus = apply_affinity(args.cpus)
    identity = binary_identity(args.executable)
    binary_hash = sha256(args.executable)
    jobs = list(plan(args.executable, args, sizes, workers))
    out = args.output_dir
    out.mkdir(parents=True, exist_ok=True)
    if any(out.iterdir()):
        raise ValueError(f"output directory must be empty: {out}")
    (out / "raw").mkdir()
    manifest = {
        "binary_sha256": binary_hash,
        "cpu_affinity": cpus,
        "machine": platform.machine(),
        "kernel": platform.release(),
        "python_version": platform.python_version(),
        "jobs": jobs,
        "aggregation": "median of per-run time percentiles; no renderer or GPU work",
    }
    with (out / "manifest.json").open("x", encoding="utf-8") as stream:
        json.dump(manifest, stream, indent=2)
        stream.write("\n")
    rows = collect(out, jobs, args, identity)
    if binary_identity(args.executable) != identity or sha256(args.executable) != binary_hash:
        raise ValueError("stress executable changed during the experiment")
    summary = summarize(rows, sizes, workers)
    write_csv(out / "runs.csv", rows)
    write_csv(out / "summary.csv", summary)
    print("Exact trajectory digests and contact counters matched within each fixture count.")
    for row in summary:
        print(f"{row['instances']:>2} fixtures | {row['workers_requested']} requested, "
              f"{row['workers_used']} used | p95 {row['p95_median_ms']} ms "
              f"({row['p95_speedup_vs_one_worker']}x) | p99 {row['p99_median_ms']} ms")
    print(f"Evidence: {out}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"profile_workers: {error}", file=sys.stderr)
        sys.exit(1)
