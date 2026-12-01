#!/usr/bin/env python3
"""Report host CPU and submit timing from a diagnostic editor run."""

import argparse
import re
import time
from datetime import datetime
from pathlib import Path

from report_ui_surface_drag import percentile


def summarize(log, start, end):
    layout, mesh, preparation, presents = [], [], [], []
    mesh_bytes = atlas_bytes = 0
    last_update = None
    for line in log.read_text().splitlines():
        match = re.match(r"\[([^ ]+) DEBUG (cell_host_trace|cell_host_gpu_timing)\] ", line)
        if not match:
            continue
        timestamp = datetime.fromisoformat(match[1]).timestamp()
        if not start <= timestamp <= end:
            continue
        values = dict(re.findall(r"(\w+)=([0-9.]+)", line))
        if " update_ui " in line:
            last_update = timestamp
            layout.append(float(values["layout_ms"]))
            mesh.append(float(values["mesh_ms"]))
        elif " uploaded mesh_bytes=" in line:
            mesh_bytes += int(values["mesh_bytes"])
            atlas_bytes += int(values["atlas_bytes"])
            if last_update is not None:
                preparation.append((timestamp - last_update) * 1000)
                last_update = None
        elif " present result=Ok" in line:
            presents.append(timestamp)

    print(f"{log.parent.name} presents={len(presents)} UI={len(layout)} "
          f"mesh_bytes={mesh_bytes} atlas_bytes={atlas_bytes}")
    intervals = [
        (current - previous) * 1000
        for previous, current in zip(presents, presents[1:])
    ]
    for name, values in [
        ("host_interval_ms", intervals),
        ("layout_ms", layout),
        ("mesh_ms", mesh),
        ("post_update_to_upload_log_ms", preparation),
    ]:
        if values:
            quantiles = "/".join(f"{percentile(values, p):.2f}" for p in (0.50, 0.95, 0.99))
            print(f"  {name} count={len(values)} P50/P95/P99={quantiles}")
    if intervals:
        print("  host_slow=" + "/".join(
            f"{sum(gap > limit for gap in intervals) / len(intervals):.2%}"
            for limit in (16.67, 33.33)
        ))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("start", type=float, help="start timestamp in Unix seconds")
    parser.add_argument("end", type=float, help="end timestamp in Unix seconds")
    parser.add_argument("--uptime", action="store_true", help="read timestamps as this boot's uptime")
    args = parser.parse_args()
    offset = time.time() - time.monotonic() if args.uptime else 0
    summarize(args.log, args.start + offset, args.end + offset)


if __name__ == "__main__":
    main()
