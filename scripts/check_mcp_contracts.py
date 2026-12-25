#!/usr/bin/env python3
"""Run Cell Agent MCP schema, catalog, recipe replay, and handshake contract gates."""

import subprocess
import sys


def main() -> int:
    commands = [
        ["cargo", "test", "--locked", "-p", "cell_editor_protocol", "--lib"],
        [
            "cargo",
            "test",
            "--locked",
            "-p",
            "cell_editor_cli",
            "--test",
            "mcp_contract_suite",
            "--",
            "--nocapture",
        ],
    ]
    for cmd in commands:
        print(f"[mcp-gate] running: {' '.join(cmd)}", flush=True)
        res = subprocess.run(cmd)
        if res.returncode != 0:
            return res.returncode
    print("[mcp-gate] all MCP contract gates passed.", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
