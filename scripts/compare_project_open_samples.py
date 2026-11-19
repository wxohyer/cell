#!/usr/bin/env python3
"""Compare matched GUI timing receipts after independently confirming project equivalence."""

import argparse
from collections import defaultdict
import json
import math
from pathlib import Path
from statistics import median


METRICS = (
    "present_seconds",
    "handoff_from_present_seconds",
    "estimated_handoff_from_source_seconds",
    "rss_open_peak_KiB",
    "rss_steady_median_KiB",
    "quit_seconds",
)


def samples(paths):
    groups = defaultdict(list)
    seen = set()
    for path in paths:
        path = path.resolve(strict=True)
        if path in seen:
            raise ValueError(f"duplicate receipt: {path}")
        seen.add(path)
        row = json.loads((path / "summary.json").read_text())
        with (path / "events.jsonl").open() as events:
            phases = {json.loads(line)["phase"] for line in events}
        if "failure" in phases or not {"present", "handoff", "complete"} <= phases:
            raise ValueError(f"incomplete GUI measurement: {path}")
        for key in METRICS:
            value = row[key]
            if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
                raise ValueError(f"{path}: invalid {key}")
        # A run that edits and saves performs different work before quitting.
        groups[row["route"], "author_start" in phases].append(row)
    return groups


def compare(baseline, candidate):
    if baseline.keys() != candidate.keys():
        raise ValueError("open routes or editing scenarios differ")
    result = []
    for route, edits in sorted(baseline):
        a_rows = baseline[route, edits]
        b_rows = candidate[route, edits]
        if len(a_rows) != len(b_rows):
            raise ValueError(f"unequal sample counts for {route}, edits={edits}")
        metrics = {}
        for key in METRICS:
            old = [row[key] for row in a_rows]
            new = [row[key] for row in b_rows]
            a, b = median(old), median(new)
            metrics[key] = {
                "baseline": old, "candidate": new,
                "baseline_median": a, "candidate_median": b, "difference": a - b,
                "speedup_or_reduction_factor": a / b if b else None,
                "reduction_percent": 100 * (a - b) / a if a else None,
            }
        result.append({"route": route, "edits": edits, "metrics": metrics})
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, nargs="+", required=True)
    parser.add_argument("--candidate", type=Path, nargs="+", required=True)
    args = parser.parse_args()
    if {p.resolve() for p in args.baseline} & {p.resolve() for p in args.candidate}:
        parser.error("baseline and candidate receipts must be distinct")
    print(json.dumps(compare(samples(args.baseline), samples(args.candidate)), indent=2))
