#!/usr/bin/env python3
"""Read S0 runner evidence; exclusively create a JSON report inside its task root.

Usage: python3 scripts/blueprint_storage_s0_report.py --run-root RUN --output FILE
RUN may be one sample directory or a run containing immediate sample directories.
Use --task-root DIR or CELL_S0_ROOT for the same absolute root as the Native runner.
Without either override, use the Native runner's default. To read older evidence
under the original .../s0 directory, pass that directory explicitly as --task-root.
No project files are opened; no Cargo or product commands are invoked.
"""

from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
import math
import os
from pathlib import Path
import statistics
import sys


ROOT = Path("/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-enabled-20261101/qa/s0")
TIMINGS = (
    "accept_ms", "headless_author_read_ms", "flush_ms", "save_ms", "ms",
    "open_ms", "author_read_ms", "wall_ms", "confirm_to_view_ms", "rss_peak_bytes",
    "save_and_verify_ms",
)
IO_FIELDS = (
    "new_file_bytes", "new_cas_bytes", "new_cas_objects", "logical_bytes_before",
    "logical_bytes_after", "physical_allocated_bytes", "write_calls",
)


def task_root(argument: Path | None) -> Path:
    selected = argument if argument is not None else Path(os.environ.get("CELL_S0_ROOT", ROOT))
    if not selected.is_absolute():
        raise ValueError("task root must be a nonempty absolute task directory")
    root = selected.resolve(strict=True)
    if not root.is_dir():
        raise ValueError("task root must be a directory")
    return root


def bounded(path: Path, root: Path, *, strict: bool = True) -> Path:
    resolved = path.resolve(strict=strict)
    if not resolved.is_relative_to(root):
        raise ValueError(f"path escapes allowed root {root}: {path}")
    return resolved


def invalid_constant(value: str):
    raise ValueError(f"non-finite JSON number: {value}")


def load_json(path: Path, root: Path):
    return json.loads(bounded(path, root).read_text(encoding="utf-8"),
                      parse_constant=invalid_constant)


def number(value) -> bool:
    return (isinstance(value, (int, float)) and not isinstance(value, bool)
            and (not isinstance(value, float) or math.isfinite(value)))


def stats(values: list) -> dict:
    """Unknown observations remain null and never enter numeric aggregates."""
    known = [v for v in values if number(v)]
    return {
        "samples": values, "count": len(known), "observations": len(values),
        "unknown_count": len(values) - len(known),
        "min": min(known) if known else None,
        "median": statistics.median(known) if known else None,
        "max": max(known) if known else None,
    }


def numeric_leaves(value, prefix: str = "") -> dict:
    """Capture field names come from evidence, not a guessed codec schema."""
    result = {}
    if isinstance(value, dict):
        for key, item in value.items():
            if key == "capture_id":
                continue  # identity, not work
            path = f"{prefix}.{key}" if prefix else key
            if isinstance(item, dict):
                result.update(numeric_leaves(item, path))
            elif number(item) or item is None:
                result[path] = item
    return result


def capture_delta(after, before) -> dict | None:
    if not isinstance(after, dict) or not isinstance(before, dict):
        return None
    result = {}
    for family, current in after.items():
        previous = before.get(family)
        if not isinstance(current, dict) or not isinstance(previous, dict):
            continue
        identity = current.get("capture_id")
        if identity is None or identity != previous.get("capture_id"):
            continue
        a, b = numeric_leaves(current), numeric_leaves(previous)
        result[family] = {
            key: a[key] - b[key]
            if number(a[key]) and number(b.get(key)) and a[key] >= b[key]
            else None for key in a
        }
    return result or None


def captures(events: list[dict]) -> dict:
    snapshots = []
    increments = []
    boundaries = defaultdict(list)
    phases = defaultdict(list)
    for event in events:
        cumulative = event.get("counters_cumulative")
        cumulative = cumulative if isinstance(cumulative, dict) else {}
        # Rejected commands have only this snapshot, with the same actual shape.
        if "counters_after_accept" in event:
            cumulative = {**cumulative, "after_accept": event["counters_after_accept"]}
        if "counters" in event:
            cumulative = {**cumulative, "whole_stage": event["counters"]}
        snapshots.append(cumulative)
        for boundary in cumulative:
            boundaries[boundary]  # retain the actual boundary names
        phase = {}
        if "after_accept" in cumulative:
            phase["accept"] = cumulative["after_accept"]
        if "after_open" in cumulative:
            phase["open"] = cumulative["after_open"]
        for name, after, before in (
            ("author_read", "after_author_read", "after_accept"),
            ("flush", "after_flush", "after_author_read"),
        ):
            if name == "author_read" and "after_open" in cumulative:
                before = "after_open"
            if after in cumulative:
                phase[name] = capture_delta(cumulative[after], cumulative.get(before))
        increments.append(phase)
        for name in phase:
            phases[name]

    for boundary in boundaries:
        boundaries[boundary] = [numeric_leaves(row.get(boundary)) for row in snapshots]
    for name in phases:
        phases[name] = [numeric_leaves(row.get(name)) for row in increments]

    def summarize(items):
        return {boundary: {
            field: stats([row.get(field) for row in rows])
            for field in sorted(set().union(*(row.keys() for row in rows)))
        } for boundary, rows in sorted(items.items())}

    return {
        "raw_snapshots_by_event": snapshots,
        "cumulative_by_boundary": summarize(boundaries),
        "raw_phase_increments_by_event": increments,
        "phase_increments": summarize(phases),
        "note": "Capture attempts can nest. No sum across cumulative boundaries; "
                "increments require matching family capture_id and monotonic counters. "
                "Counters are process-wide instrumentation, not unique physical calls.",
    }


def io_summary(events: list[dict]) -> dict:
    rows = [e.get("io") if isinstance(e.get("io"), dict) else {} for e in events]
    roles = sorted({role for row in rows for role in row.get("roles", {})})
    result = {field: stats([row.get(field) for row in rows]) for field in IO_FIELDS}
    # Only additive new-file observations get totals; logical sizes are gauges.
    for field in ("new_file_bytes", "new_cas_bytes", "new_cas_objects"):
        metric = result[field]
        metric["observed_total"] = sum(v for v in metric["samples"] if number(v)) \
            if metric["count"] else None
        metric["complete"] = metric["unknown_count"] == 0
    result["roles"] = {}
    for role in roles:
        entries = [row.get("roles", {}).get(role, {}) for row in rows]
        fields = sorted({key for entry in entries for key in entry})
        result["roles"][role] = {}
        for field in fields:
            metric = stats([entry.get(field) for entry in entries])
            metric["observed_total"] = sum(v for v in metric["samples"] if number(v)) \
                if metric["count"] else None
            metric["complete"] = metric["unknown_count"] == 0
            result["roles"][role][field] = metric
    result["raw_io_by_event"] = [event.get("io") for event in events]
    result["note"] = (
        "New path logical bytes observed by runner inventory, not all bytes written. "
        "Role envelope bytes and payload_reencoded_bytes are different measures. "
        "Absent roles/fields remain unknown; physical allocation/write calls are not inferred."
    )
    return result


def phase_for(event: dict) -> str:
    stage = event["stage"]
    if stage == "construct" or stage.startswith("construction_"):
        return "construction"
    if stage == "save" and event.get("label") == "construction baseline Preserve":
        return "construction"
    if stage.startswith("cold_"):
        return "cold_recovery"
    if stage in {"create_project", "last_readable_fixture", "sample_complete"}:
        return "lifecycle"
    if stage == "command_request":
        return "construction" if event.get("operation_group") == "construct" else "operational"
    return "operational"


def summarize_stage(events: list[dict]) -> dict:
    return {
        "event_count": len(events),
        "event_lines": [event["_line"] for event in events],
        "indices": [event.get("index") for event in events],
        "timings_and_observations": {
            key: stats([event.get(key) for event in events])
            for key in TIMINGS if any(key in event for event in events)
        },
        "statuses": dict(Counter(str(e.get("status", "unknown")) for e in events)),
        "lifecycle_receipts": [{key: event[key] for key in (
            "_line", "pid", "phase", "success", "exit_code", "step", "steps",
            "before_revision", "after_revision", "expected_author_revision",
            "expected_author_digest", "actual_author_digest", "saved_unchanged",
            "before_cursor", "after_cursor", "before_history_counts", "after_history_counts",
            "flush_seq", "dirty", "history_policy", "initial_pid", "history_pid",
            "redo_pid", "final_pid", "undo_steps", "redo_steps",
            "cursor", "author_revision", "project_revision", "history_counts",
            "actual_saved_digest", "expected_saved_digest", "save_status", "source_pid",
        ) if key in event} for event in events if event["stage"].startswith("cold_")],
        "failures_and_results": [{key: e[key] for key in (
            "_line", "index", "command_id", "status", "error", "flush", "result",
            "effect_oracle", "remaining_matrix", "timeout_seconds", "before_cursor",
            "after_cursor", "from", "to", "accepted_created_nodes", "attempted_node_index",
        ) if key in e} for e in events],
        "captures": captures(events),
        "io": io_summary(events),
    }


def sample_report(directory: Path) -> dict:
    recipe = load_json(directory / "recipe.json", directory)
    if not isinstance(recipe, dict):
        raise ValueError(f"recipe must be an object: {directory}")
    outcome_path = directory / "outcome.json"
    outcome = load_json(outcome_path, directory) if outcome_path.exists() else None
    event_path = bounded(directory / "events.jsonl", directory)
    events = []
    with event_path.open(encoding="utf-8") as stream:
        for line_number, line in enumerate(stream, 1):
            if not line.strip():
                continue
            event = json.loads(line, parse_constant=invalid_constant)
            if not isinstance(event, dict) or not isinstance(event.get("stage"), str):
                raise ValueError(f"invalid event at {event_path}:{line_number}")
            events.append({**event, "_line": line_number})
    buckets = defaultdict(lambda: defaultdict(list))
    for event in events:
        buckets[phase_for(event)][event["stage"]].append(event)
    groups, edits = recipe.get("groups_cycle"), recipe.get("edits")
    matrix = {}
    if isinstance(groups, list) and groups and isinstance(edits, int) and edits >= 0:
        for offset, group in enumerate(groups):
            if not isinstance(group, str):
                raise ValueError("groups_cycle must contain strings")
            expected = len(range(offset, edits, len(groups)))
            observed = [e for e in events if e["stage"] == group]
            matrix[group] = {
                "expected_commands": expected, "observed_result_events": len(observed),
                "coverage": "NOT RUN" if expected and not observed else
                            "PARTIAL" if len(observed) < expected else "OBSERVED",
                "note": "Coverage records execution only; inspect status/error/oracle and outcome for success.",
            }
    return {
        "sample_root": str(directory), "recipe": recipe, "outcome": outcome,
        "outcome_state": "RECORDED" if outcome is not None else "UNKNOWN (outcome absent)",
        "event_count": len(events), "operational_matrix": matrix,
        "phases": {phase: {stage: summarize_stage(rows) for stage, rows in sorted(stages.items())}
                   for phase, stages in sorted(buckets.items())},
        "terminal_and_failure_events": [e for e in events if
            e.get("error") is not None or "timeout" in e["stage"] or
            "remaining_matrix" in e or e["stage"].endswith("child_exit") or
            e["stage"] in {"cold_lifecycle_complete", "sample_complete"}],
    }


def exclusive_write(path: Path, root: Path, payload: str) -> None:
    """Pin every parent component without following symlinks; O_EXCL forbids reuse."""
    parent = bounded(path.parent, root)
    target = parent / path.name
    # Open canonical components from / so parent replacement cannot escape via symlinks.
    parent_fd = os.open("/", os.O_RDONLY | os.O_DIRECTORY)
    try:
        for part in parent.parts[1:]:
            child_fd = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW,
                               dir_fd=parent_fd)
            os.close(parent_fd)
            parent_fd = child_fd
        fd = os.open(target.name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                     0o644, dir_fd=parent_fd)
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            stream.write(payload)
            stream.write("\n")
    finally:
        os.close(parent_fd)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--task-root", type=Path,
                        help="absolute evidence root; overrides CELL_S0_ROOT and the Native default")
    parser.add_argument("--run-root", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True,
                        help="new file under S0 root; parent must already exist")
    args = parser.parse_args()
    try:
        root = task_root(args.task_root)
        run_root = bounded(args.run_root, root)
        if not run_root.is_dir():
            raise ValueError("--run-root must be a directory")
        if (run_root / "events.jsonl").exists():
            directories = [run_root]
        else:
            directories = sorted({bounded(p, run_root) for p in run_root.iterdir()
                                  if p.is_dir() and (p / "events.jsonl").exists()})
        if not directories:
            raise ValueError("no sample events.jsonl found in run root or immediate children")
        report = {
            "schema": "cell.blueprint-storage-s0-report.v1",
            "task_root": str(root),
            "run_root": str(run_root),
            "measurement_scope": "Read-only aggregation of Native headless S0 evidence; "
                "not GUI input/ACK/present acceptance or physical storage write-call measurement.",
            "percentiles": "Raw count/min/median/max only. No stable p99 claim; "
                "construction samples never pool with operational samples.",
            "unknown_policy": "Missing/null values remain unknown; known zero remains zero. "
                "No inference of success from timing or coverage.",
            "run_outcomes": load_json(run_root / "outcomes.json", run_root)
                if (run_root / "outcomes.json").exists() else None,
            "samples": [sample_report(directory) for directory in directories],
        }
        payload = json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False)
        exclusive_write(args.output, root, payload)
        print(str(args.output.resolve()))
    except (OSError, ValueError, TypeError, KeyError) as exc:
        print(f"S0 report error: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

