#!/usr/bin/env python3
"""Compare controlled Native Cell viewport traces by revision or cache settings."""

import argparse
from collections import Counter
from datetime import datetime
from hashlib import sha256
import json
from math import ceil, isfinite
from pathlib import Path
import re


CASE_KEYS = (
    "asset_sha256", "project_sha256", "device", "backend",
    "viewport_px", "dpi", "present_mode", "quality", "viewport", "action",
    "recipe_sha256", "effects", "build_profile",
)
LINE = re.compile(r"^\[([^ ]+) DEBUG (cell_host_trace|cell_ui_surface)\]\s+(.*)$")
FIELD = re.compile(r"(\w+)=([^\s]+)")
WINDOW = re.compile(r"^window=(\S+) ")
OWNER_ROLES = ("hierarchy", "inspector", "panel", "activity", "title", "status")
CACHE_KEYS = ("surface_cache", "retained_layer")


def fields(message):
    return dict(FIELD.findall(message))


def digest(data):
    return sha256(data).hexdigest()


def timing(value):
    result = float(value)
    if not isfinite(result) or result < 0:
        raise ValueError(f"invalid timing: {value}")
    return result


def count(value):
    if not re.fullmatch(r"[0-9]+", value):
        raise ValueError(f"invalid work count: {value}")
    return int(value)


def distribution(values):
    if not values:
        return None
    values = sorted(values)
    return {
        "samples": len(values),
        **{name: values[ceil(len(values) * q) - 1]
           for name, q in (("p50", 0.50), ("p95", 0.95), ("p99", 0.99))},
    }


def load_case(manifest, base, minimum):
    case = manifest["case"]
    for key in CASE_KEYS:
        if key not in case or case[key] in (None, ""):
            raise ValueError(f"missing case field: {key}")
    if case["quality"] not in ("low", "balanced", "high"):
        raise ValueError("quality must be the actual low/balanced/high tier")
    if case["viewport"] not in ("scene", "ui_designer", "blueprint"):
        raise ValueError("unknown viewport")
    if (not isinstance(case["viewport_px"], list) or len(case["viewport_px"]) != 2
            or any(type(n) is not int or n < 1 for n in case["viewport_px"])):
        raise ValueError("viewport_px must contain two positive pixel dimensions")
    if not timing(case["dpi"]):
        raise ValueError("dpi must be positive")
    if type(case["effects"]) is not bool:
        raise ValueError("effects must be true or false")
    for key in ("asset_sha256", "project_sha256", "recipe_sha256"):
        if not re.fullmatch(r"[0-9a-f]{64}", case[key]):
            raise ValueError(f"invalid sha256: {key}")
    if not re.fullmatch(r"[0-9a-f]{40}", manifest["revision"]):
        raise ValueError("revision must be the full Git SHA")
    if case["build_profile"] != "release":
        raise ValueError("both captures must use Release builds")
    start, end = (manifest[k] for k in ("start_unix", "end_unix"))
    if not isfinite(start) or not isfinite(end) or not start < end:
        raise ValueError("capture bounds must be finite and increasing")

    raw = (base / manifest["log"]).read_bytes()
    timeline, cpu, layout, mesh = [], [], [], []
    uploads, surfaces = Counter(), Counter()
    windows = set()
    owners, per_owner = {}, {}
    observed_surface_cache = set()
    work = []
    for line in raw.decode().splitlines():
        m = LINE.match(line)
        if not m:
            continue
        stamp = datetime.fromisoformat(m[1])
        if stamp.utcoffset() is None:
            raise ValueError("log timestamps must include a UTC offset")
        message = m[3]
        f = fields(message)
        if m[2] == "cell_ui_surface" and message.startswith("enabled="):
            if stamp.timestamp() < end:
                owners.update({f[role]: role for role in OWNER_ROLES if role in f})
                if f.get("enabled") in ("true", "false"):
                    observed_surface_cache.add(f["enabled"] == "true")
            continue
        if not start <= stamp.timestamp() < end:
            continue
        if m[2] == "cell_host_trace":
            window = WINDOW.match(message)
            if window:
                windows.add(window[1])
            if " update_ui " in message and "layout_ms" in f and "mesh_ms" in f:
                layout.append(timing(f["layout_ms"]))
                mesh.append(timing(f["mesh_ms"]))
        elif message.startswith("present mono_ms="):
            timeline.append(timing(f["mono_ms"]))
            cpu.append(timing(f["cpu_ms"]))
            for key in ("mesh_upload", "atlas_upload"):
                uploads[key] += count(f[key])
        elif message.startswith("present_ui_work "):
            if len(timeline) != len(work) + 1:
                raise ValueError("UI work record is missing its immediately preceding present")
            work.append({key: count(f[key])
                         for key in ("repaints", "composites", "live_draws", "surface_bakes")})
        else:
            for key in ("submitted", "capture", "reused", "direct"):
                if message.startswith(f"{key} owner="):
                    surfaces[key] += 1
                    if f.get("owner") in owners:
                        per_owner.setdefault(owners[f["owner"]], Counter())[key] += 1
                    break
    if len(windows) != 1:
        raise ValueError(f"need a single traced window, got {len(windows)}")
    if len(timeline) < minimum:
        raise ValueError(f"too few presents ({len(timeline)} < {minimum})")
    gaps = [b - a for a, b in zip(timeline, timeline[1:])]
    if any(gap <= 0 for gap in gaps):
        raise ValueError("present monotonic stamps must increase")
    if work and len(work) != len(timeline):
        raise ValueError("candidate UI work counters must cover every measured present")
    still = manifest.get("screenshot")
    return case, {
        "revision": manifest["revision"],
        "cache_settings": manifest.get("cache_settings"),
        "binary_sha256": manifest.get("binary_sha256"),
        "surface_cache_observed": (next(iter(observed_surface_cache))
                                   if len(observed_surface_cache) == 1 else None),
        "log_sha256": digest(raw),
        "screenshot_sha256": digest((base / still).read_bytes()) if still else None,
        "presents": len(timeline),
        "present_gap_ms": distribution(gaps),
        "cpu_frame_ms": distribution(cpu),
        "ui_layout_ms": distribution(layout),
        "ui_mesh_ms": distribution(mesh),
        "ui_layout_samples": len(layout),
        "mesh_upload_bytes": uploads["mesh_upload"],
        "atlas_upload_bytes": uploads["atlas_upload"],
        "surface_submitted": surfaces["submitted"],
        "surface_capture": surfaces["capture"],
        "surface_reuse": surfaces["reused"],
        "static_surface_work": {
            role: {key: per_owner.get(role, Counter())[key]
                   for key in ("submitted", "capture", "reused", "direct")}
            for role in OWNER_ROLES if role in owners.values()
        },
        "present_ui_work": {key: sum(row[key] for row in work) for key in work[0]}
                           if work else None,
        "warm_ui_cache": {
            "all_presents_composited": all(row["composites"] > 0 for row in work),
            "repaint_presents": sum(row["repaints"] > 0 for row in work),
            "surface_bake_presents": sum(row["surface_bakes"] > 0 for row in work),
        } if work else None,
        "gpu_ms": None,
    }


def static_role_results(candidate, roles):
    result = {}
    for role in dict.fromkeys(roles):
        observed = candidate["static_surface_work"].get(role)
        if observed is None:
            result[role] = "unobserved"
        elif any(observed[key] for key in ("capture", "submitted", "direct")):
            result[role] = "repaint_or_fallback"
        elif not observed["reused"]:
            result[role] = "no_observed_reuse"
        else:
            result[role] = "pass"
    return result


def compare(baseline, candidate, minimum=120, *, cache_only=False, static_roles=()):
    if minimum < 2:
        raise ValueError("minimum must be at least two presents")

    def read(path):
        return load_case(json.loads(path.read_text(encoding="utf-8")), path.parent, minimum)

    left_case, left = read(baseline)
    right_case, right = read(candidate)
    differences = [key for key in CASE_KEYS if left_case[key] != right_case[key]]
    if differences:
        raise ValueError("not an A/B pair; mismatched " + ", ".join(differences))
    if left["log_sha256"] == right["log_sha256"]:
        raise ValueError("do not reuse one log for both cases")
    if cache_only:
        if left["revision"] != right["revision"]:
            raise ValueError("cache-only A/B must use the same revision")
        binary = left["binary_sha256"]
        if (not isinstance(binary, str) or not re.fullmatch(r"[0-9a-f]{64}", binary)
                or binary != right["binary_sha256"]):
            raise ValueError("cache-only A/B must use the same Release binary SHA-256")
        for run in (left, right):
            settings = run["cache_settings"]
            if (not isinstance(settings, dict) or set(settings) != set(CACHE_KEYS)
                    or any(type(settings[key]) is not bool for key in CACHE_KEYS)):
                raise ValueError("cache-only A/B requires boolean surface_cache and retained_layer")
            if run["surface_cache_observed"] is not settings["surface_cache"]:
                raise ValueError("surface-cache setting does not match observed startup trace")
        if left["cache_settings"] == right["cache_settings"]:
            raise ValueError("cache-only A/B needs different cache settings")
    return {
        "schema": 1,
        "comparison": "same_build_cache" if cache_only else "standard",
        "required_static_roles": static_role_results(right, static_roles),
        "case": left_case,
        "baseline": left,
        "candidate": right,
        "candidate_minus_baseline_p95_ms": {
            key: round(right[key]["p95"] - left[key]["p95"], 6)
            for key in ("present_gap_ms", "cpu_frame_ms")
        },
        "limits": [
            "Present is a host receipt, not display scanout.",
            "Debug logging adds overhead; repeat with identical instrumentation.",
            "GPU timing is not present in this trace format.",
            "Screenshot hashes identify inputs; they are not a visual quality score.",
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--min-presents", type=int, default=120)
    parser.add_argument("--cache-only", action="store_true",
                        help="compare different cache settings on exactly the same build")
    parser.add_argument("--require-static-role", action="append", choices=OWNER_ROLES,
                        default=[], help="require reuse and no repaint/fallback for this visible role")
    parser.add_argument("--require-warm-ui-cache", action="store_true",
                        help="fail if any candidate present repaints UI, bakes a surface, "
                             "does not composite, or lacks evidence")
    args = parser.parse_args()
    try:
        result = compare(args.baseline, args.candidate, args.min_presents,
                         cache_only=args.cache_only, static_roles=args.require_static_role)
    except (KeyError, OSError, TypeError, ValueError) as error:
        parser.error(str(error))
    print(json.dumps(result, ensure_ascii=False, indent=2, allow_nan=False))
    failed_roles = [role for role, value in result["required_static_roles"].items()
                    if value != "pass"]
    if failed_roles:
        parser.exit(1, "Static cache not verified for: " + ", ".join(failed_roles) + "\n")
    if args.require_warm_ui_cache:
        warm = result["candidate"]["warm_ui_cache"]
        if (warm is None or not warm["all_presents_composited"]
                or warm["repaint_presents"] or warm["surface_bake_presents"]):
            parser.exit(1, "Warm UI cache did not pass or lacks evidence.\n")


if __name__ == "__main__":
    main()
