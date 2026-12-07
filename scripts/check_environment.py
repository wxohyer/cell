#!/usr/bin/env python3
"""Read-only diagnostics for a reproducible Cell checkout (no machine repairs)."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys


ROOT = Path(__file__).resolve().parent.parent


def run(*command):
    try:
        environment = os.environ.copy()
        environment["RUSTUP_AUTO_INSTALL"] = "0"
        result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, env=environment)
        return {"exit_code": result.returncode, "output": result.stdout.strip(),
                "error": result.stderr.strip()}
    except OSError as error:
        return {"exit_code": None, "error": str(error)}


def main():
    report = {
        "checkout": str(ROOT),
        "head": run("git", "rev-parse", "HEAD"),
        "status": run("git", "-c", "core.fsmonitor=false", "status", "--short"),
        "rust": run("rustc", "--version"),
        "cargo": run("cargo", "--version"),
        "targets": run("rustup", "target", "list", "--installed"),
        "locked_metadata": run("cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"),
        "tools": {name: shutil.which(name) for name in
                  ("git-lfs", "trunk", "wasm-bindgen-test-runner", "chromedriver", "cargo-audit")},
        "gpu_runtime": "not probed; requires a separate runtime test",
        "browser_runtime": "not probed; runner availability is not a browser test",
    }
    # Metadata can be large; only retain whether the locked workspace was readable.
    report["locked_metadata"].pop("output", None)
    listing = run("git", "lfs", "ls-files", "--json")
    index = run("git", "ls-files", "--cached", "-z")
    failures = []
    files = []
    if listing["exit_code"] == 0 and index["exit_code"] == 0:
        # Git LFS may still report HEAD entries staged for deletion. The index
        # distinguishes those from accidentally missing tracked worktree files.
        tracked = set(index["output"].split("\0"))
        for entry in json.loads(listing["output"])["files"]:
            if entry["name"] not in tracked:
                continue
            path = ROOT / entry["name"]
            digest = hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else None
            valid = digest == entry["oid"] and path.stat().st_size == entry["size"]
            files.append({"path": entry["name"], "materialized": valid})
            if not valid:
                failures.append(entry["name"])
    else:
        failures.append("Git LFS inventory unavailable")
    report["lfs"] = {"files": files, "failures": failures}
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return int(bool(failures) or report["locked_metadata"]["exit_code"] != 0)


if __name__ == "__main__":
    sys.exit(main())
