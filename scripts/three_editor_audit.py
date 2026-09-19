#!/usr/bin/env python3
"""Generate once in a detached worktree, or strictly summarize the legacy audit logs."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess

GENERATORS = [
    ".github/transaction-profile.py", ".github/three-editor-audit.py",
    ".github/three-editor-audit-followup.py", ".github/three-editor-audit-ready.py",
]
MANIFEST = ".three-editor-audit.json"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def git(root, *args):
    return subprocess.check_output(
        ["git", "-c", "core.fsmonitor=false", "-C", str(root), *args], text=True).strip()


def prepare(root):
    root = root.resolve()
    if not (root / ".git").is_file() or git(root, "rev-parse", "--abbrev-ref", "HEAD") != "HEAD":
        raise ValueError("generation requires a detached linked worktree")
    identity = {"source_sha": git(root, "rev-parse", "HEAD"),
                "generators": {name: digest(root / name) for name in GENERATORS},
                "orchestrator_sha256": digest(Path(__file__)), "schema": 1}
    manifest = root / MANIFEST
    if manifest.exists():
        existing = json.loads(manifest.read_text())
        if existing.get("identity") != identity or existing.get("state") != "complete":
            raise ValueError("changed or interrupted generation; use a fresh worktree")
        for name, sha in existing["outputs"].items():
            if not (root / name).is_file() or digest(root / name) != sha:
                raise ValueError(f"generated file changed: {name}; use a fresh worktree")
        print("verified generation unchanged; no files rewritten")
        return
    if git(root, "status", "--porcelain", "--untracked-files=all"):
        raise ValueError("worktree must be clean before first generation")
    manifest.write_text(json.dumps({"identity": identity, "state": "preparing"}, indent=2) + "\n")
    previous = Path.cwd()
    try:
        os.chdir(root)
        # Match the existing workflow's compatibility edit, without mutating generators.
        script = Path(GENERATORS[1]).read_text().replace(", 'validate_identities'", "")
        exec(compile(script, GENERATORS[1], "exec"), {"__name__": "__main__"})
        for name in GENERATORS[2:]:
            exec(compile(Path(name).read_text(), name, "exec"), {"__name__": "__main__"})
    finally:
        os.chdir(previous)
    outputs = set(git(root, "diff", "--name-only").splitlines())
    outputs.update([f"{p}/examples/transaction_audit.rs" for p in ["editor", "ui_editor", "scene_editor"]])
    outputs.add("storage/src/tx_probe.rs")
    manifest.write_text(json.dumps({"identity": identity, "state": "complete",
        "outputs": {name: digest(root / name) for name in sorted(outputs)}}, indent=2) + "\n")
    print(f"generated once: {identity['source_sha']}")


def distribution(values):
    if not values or any(not math.isfinite(v) or v < 0 for v in values):
        raise ValueError("distribution contains missing, negative or nonfinite timing")
    ordered = sorted(values)
    return {"samples": len(values), "min": ordered[0],
            **{name: ordered[math.ceil(len(values) * q) - 1]
               for name, q in [("p50", .5), ("p95", .95), ("p99", .99)]}, "max": ordered[-1]}


def parse_log(text):
    groups, pure, checks, fixtures, metas = {}, {}, set(), set(), set()
    for line in text.splitlines():
        row = line.split(",")
        if row[0] == "META":
            if row[2:] != ["release", "debug_assertions=false"]:
                raise ValueError("expected Release executable")
            if row[1] in metas:
                raise ValueError("duplicate META")
            metas.add(row[1])
        elif row[0] == "FIXTURE":
            key = (row[1], int(row[2]))
            if key in fixtures or len(row) != 6:
                raise ValueError("duplicate or invalid fixture")
            fixtures.add(key)
        elif row[0] == "CHECK":
            key = (row[1], int(row[2]))
            if key in checks or row[3:] != ["undo-redo-save-reopen", "ok"]:
                raise ValueError("failed or duplicate functional CHECK")
            checks.add(key)
        elif row[0] == "TRIAL":
            if len(row) != 14 or row[1] != "release" or row[6] not in ["true", "false"]:
                raise ValueError("invalid TRIAL columns, profile or detailed flag")
            key, iteration = (row[2], int(row[3]), row[4]), int(row[5])
            values = [float(v) for v in row[7:]]
            distribution(values)
            if abs(sum(values[:-1]) - values[-1]) > .01:
                raise ValueError("TRIAL stages do not sum to total")
            bucket = groups.setdefault(key, {})
            if iteration in bucket:
                raise ValueError("duplicate TRIAL iteration")
            bucket[iteration] = (row[6] == "true", values)
        elif row[0] == "PURE":
            if len(row) != 8 or row[1] != "release":
                raise ValueError("invalid PURE columns")
            key, iteration = (row[2], int(row[3]), row[4]), int(row[5])
            value = float(row[6])
            distribution([value])
            bucket = pure.setdefault(key, {})
            if iteration in bucket:
                raise ValueError("duplicate PURE iteration")
            bucket[iteration] = value
    expected = {(domain, count, op)
        for domain, counts, ops in [
            ("blueprint", [1, 100, 1000], ["value"]),
            ("ui", [1, 100, 1000], ["font_size", "slot_width"]),
            ("scene", [1, 100, 1000], ["transform_direct", "transform_editor_helper"]),
            ("scene-bg1000", [1], ["transform_direct", "transform_editor_helper"])]
        for count in counts for op in ops}
    if metas != {"blueprint", "ui", "scene", "scene-bg1000"}:
        raise ValueError("missing domain META")
    if set(groups) != expected or set(pure) != expected:
        raise ValueError("missing or unexpected operation groups")
    if checks != {(d, n) for d, n, _ in expected} or fixtures != checks:
        raise ValueError("missing fixture or save/reopen CHECK")
    result = []
    names = ["prepare_us", "apply_us", "author_read_us", "decode_us", "display_build_us",
             "explorer_history_us", "total_with_readback_us"]
    for key in sorted(groups):
        trials = groups[key]
        if set(trials) != set(range(2, 16)) or any(flag != (i >= 14) for i, (flag, _) in trials.items()):
            raise ValueError("expected 12 normal and 2 detailed samples")
        if set(pure[key]) != set(range(2, 12)):
            raise ValueError("expected 10 PURE samples")
        normal = [trials[i][1] for i in range(2, 14)]
        result.append({"domain": key[0], "count": key[1], "operation": key[2],
            "normal_count": 12, "detailed_excluded": 2, "normal_samples_us": normal,
            "metrics": {**{name: distribution([v[i] for v in normal]) for i, name in enumerate(names)},
                        "transaction_us": distribution([v[0] + v[1] for v in normal]),
                        "pure_adapter_us": distribution(list(pure[key].values()))}})
    return result


def summarize(paths):
    return {"schema": 1, "quantile_method": "nearest_rank", "formal_sub_ms_acceptance": False,
            "completion_evidence": "legacy_inferred_from_trials_and_checks_not_process_exit_codes",
            "logs": {str(p): digest(p) for p in paths},
            "groups": parse_log("\n".join(p.read_text() for p in paths))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("prepare")
    p.add_argument("worktree", type=Path)
    p = sub.add_parser("summarize")
    p.add_argument("logs", nargs=3, type=Path)
    p.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if args.command == "prepare":
        prepare(args.worktree)
    else:
        report = summarize(args.logs)
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
