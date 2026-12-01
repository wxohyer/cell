#!/usr/bin/env python3
"""Report intervals between visible splitter positions on a real window."""

import argparse
import csv
import math
import sys
from pathlib import Path


TRAJECTORIES = {
    "hierarchy": (310, -110, 0),
    "inspector": (1138, 110, 0),
    "project": (595, 105, 1),
}


def percentile(values, fraction):
    return sorted(values)[math.ceil(len(values) * fraction) - 1]


def summarize(case):
    axis = case.name.rsplit("-", 1)[1]
    origin, span, offset = TRAJECTORIES[axis]
    events = (case / "events.txt").read_text().splitlines()
    start = float(next(line.split()[1] for line in events if line.startswith("start ")))
    samples = [
        (float(timestamp) - start, int(position))
        for timestamp, position in (
            line.split() for line in (case / "motion.txt").read_text().splitlines()
        )
    ]
    frames = [sample for sample in samples if 0 <= sample[0] <= 6]
    changes = frames[:1] + [
        current
        for previous, current in zip(frames, frames[1:])
        if previous[1] != current[1]
    ]
    low, high = sorted((origin + offset, origin - span + offset))
    margin = math.floor(abs(span) * 0.08)
    active = range(low + margin, high - margin + 1)
    gaps = [
        (current[0] - previous[0]) * 1000
        for previous, current in zip(changes, changes[1:])
        if previous[1] in active and current[1] in active
    ]
    if not gaps:
        raise ValueError(f"{case}: no active intervals")
    arrival = samples[-1][1]
    release_event = next(line for line in events if line.startswith("release at "))
    release = int(release_event.split()[2].rstrip(";"))
    if abs(arrival - release - offset) > 1:
        raise ValueError(f"{case}: visible release {arrival}, expected {release + offset}")
    return [
        case.name,
        axis,
        len(gaps),
        *(f"{percentile(gaps, p):.2f}" for p in (0.50, 0.95, 0.99)),
        *(f"{sum(gap > limit for gap in gaps) / len(gaps):.2%}" for limit in (16.67, 33.33)),
        arrival,
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("case", nargs="+", type=Path)
    args = parser.parse_args()
    report = csv.writer(sys.stdout, lineterminator="\n")
    report.writerow(("case", "axis", "intervals", "p50_ms", "p95_ms", "p99_ms", "gt_16_67", "gt_33_33", "end_px"))
    report.writerows(summarize(case) for case in args.case)


if __name__ == "__main__":
    main()
