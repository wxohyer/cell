#!/usr/bin/env python3
"""Run isolated Desktop persistence fixtures; timed-out edit batches remain explicit failures."""
import argparse
import hashlib
import json
import pathlib
import platform
import subprocess
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=pathlib.Path, required=True)
    parser.add_argument('--output', type=pathlib.Path, required=True)
    parser.add_argument('--deadline', type=float, default=120)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    root = pathlib.Path(__file__).resolve().parents[1]
    metadata = {
        'record': 'environment', 'source': subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=root, text=True).strip(),
        'platform': platform.platform(), 'machine': platform.machine(), 'started_unix': time.time(),
        'binary_sha256': hashlib.sha256(binary.read_bytes()).hexdigest(),
        'fixture_sha256': hashlib.sha256((root / 'project/examples/persistence_profile.rs').read_bytes()).hexdigest(),
        'deadline_seconds': args.deadline,
        'notes': 'Release binary; isolated process and temporary Desktop project per case. RSS is OS peak, includes runtime/history. Time is observational, not a CI threshold.',
    }
    with args.output.open('x', encoding='utf-8') as output:
        output.write(json.dumps(metadata) + '\n')
        output.flush()
        for size in [1024, 262144]:
            for edits in [1, 100, 1000]:
                started = time.monotonic()
                result = subprocess.run([str(binary), str(size), str(edits), str(args.deadline)], capture_output=True, text=True, timeout=args.deadline + 180)
                if result.returncode:
                    raise RuntimeError(f'{size}/{edits}: {result.stderr}')
                record = json.loads(result.stdout)
                record['process_seconds'] = time.monotonic() - started
                output.write(json.dumps(record) + '\n')
                output.flush()
                print(f'{size} bytes / {edits} edits: completed {record["completed_edits"]}; writes {record["write_bytes"]}; edit ms {record["edit_ms"]:.1f}; budget exhausted {record["budget_exhausted"]}', flush=True)


if __name__ == '__main__':
    main()
