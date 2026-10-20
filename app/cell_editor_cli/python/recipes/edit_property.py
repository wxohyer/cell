#!/usr/bin/env python3
"""Plan separately; apply only an explicitly reviewed original plan, then save."""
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
    subs = parser.add_subparsers(dest='action', required=True)
    plan = subs.add_parser('plan')
    plan.add_argument('--input', required=True, help='Original complete context, asset, target and typed edit')
    apply = subs.add_parser('apply-reviewed')
    apply.add_argument('--reviewed-plan', required=True, help='Unmodified complete original plan reply, reviewed externally')
    verify = subs.add_parser('read-saved')
    verify.add_argument('--query', required=True, help='Same asset, target identities and property projection')
    args = parser.parse_args()
    client = Client(args.cli, Target(session=args.session, instance=args.instance,
                                    project=args.project, source='saved' if args.project else None))
    if args.action == 'plan':
        result = client.plan(read_json(args.input))
        print(json.dumps(result.as_record(), ensure_ascii=False, allow_nan=False))
        return result.returncode if result.failure is None and result.returncode in range(8) else 7
    if args.action == 'read-saved':
        if not args.project:
            parser.error('read-saved requires an explicit project path after closing the writer')
        result = client.query(read_json(args.query))
        print(json.dumps(result.as_record(), ensure_ascii=False, allow_nan=False))
        return result.returncode if result.failure is None and result.returncode in range(8) else 7
    if args.project:
        parser.error('apply-reviewed requires the original explicit session or instance')
    original = client.read_result(args.reviewed_plan)
    # This is an explicit caller decision, not an automated approval callback.
    applied = client.apply_reviewed_plan(original, explicit_reviewed=True)
    records = [applied.as_record()]
    code = applied.returncode if applied.failure is None and applied.returncode in range(8) else 7
    try:
        if code == 0:
            applied.require_complete()
            saved = client.save(applied.continuation_context())
            records.append(saved.as_record())
            code = saved.returncode if saved.failure is None and saved.returncode in range(8) else 7
    except Exception as error:
        print(str(error), file=sys.stderr)
        code = 7
    print(json.dumps(records, ensure_ascii=False, allow_nan=False))
    return code


if __name__ == '__main__':
    raise SystemExit(main())
