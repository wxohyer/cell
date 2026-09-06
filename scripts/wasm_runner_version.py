#!/usr/bin/env python3
"""Print the runner version derived from Cargo.lock, or validate the local runner."""
from pathlib import Path
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parent.parent
versions = {p["version"] for p in tomllib.loads((ROOT / "Cargo.lock").read_text())["package"] if p["name"] == "wasm-bindgen"}
if len(versions) != 1:
    raise SystemExit("expected exactly one locked wasm-bindgen schema")
version = versions.pop()
if "--check" in sys.argv:
    result = subprocess.run(["wasm-bindgen-test-runner", "--version"], check=True, capture_output=True, text=True)
    if result.stdout.strip().split()[-1] != version:
        raise SystemExit(f"runner mismatch: expected {version}, got {result.stdout.strip()}")
    print(f"wasm-bindgen-test-runner matches Cargo.lock: {version}")
else:
    print(version)
