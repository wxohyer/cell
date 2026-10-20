#!/usr/bin/env python3
"""Read only requested fields using the CLI's original bounded pagination."""
from pathlib import Path
import argparse
import json
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from cell_editor_agent import Client, Target, read_json


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cli', required=True)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument('--session')
    target.add_argument('--instance')
    target.add_argument('--project')
    parser.add_argument('--source', choices=('author', 'saved'))
    parser.add_argument('--query', required=True, help='Agent query JSON with explicit projection/pagination')
    args = parser.parse_args()
    client = Client(args.cli, Target(session=args.session, instance=args.instance,
                                    project=args.project, source=args.source))
    result = client.query(read_json(args.query))
    print(json.dumps(result.as_record(), ensure_ascii=False, allow_nan=False))
    return result.returncode if result.failure is None and result.returncode in range(8) else 7


if __name__ == '__main__':
    raise SystemExit(main())
