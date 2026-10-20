#!/usr/bin/env python3
"""Explicit edit/save/start/check; reconcile an interrupted read by original ID."""
from pathlib import Path
import argparse
import json
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from cell_editor_agent import Client, Target, read_json


class RecipeStopped(Exception):
    def __init__(self, result):
        self.code = result.returncode if result.failure is None and result.returncode in range(8) else 7
        super().__init__(f'original CLI stopped with exit {self.code}; complete result retained')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cli', required=True)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument('--session')
    target.add_argument('--instance')
    parser.add_argument('--reviewed-plan', required=True)
    parser.add_argument('--checks', required=True, help='Assertions/budget JSON; run is supplied by this explicit Start')
    parser.add_argument('--stop-after-check', action='store_true', help='Explicitly request Stop after a successful check')
    args = parser.parse_args()
    client = Client(args.cli, Target(session=args.session, instance=args.instance))
    checks = read_json(args.checks)
    if not isinstance(checks, dict) or 'run' in checks or 'expected_context' in checks:
        parser.error('checks must be an object without run/expected_context; these bind the original Start')
    records = []

    def consume(result):
        records.append(result.as_record())
        if result.failure is not None or result.returncode != 0:
            raise RecipeStopped(result)
        result.require_complete()
        return result

    try:
        plan = client.read_result(args.reviewed_plan)
        applied = consume(client.apply_reviewed_plan(plan, explicit_reviewed=True))
        author = applied.continuation_context()
        saved = consume(client.save(author))
        save_body = saved.payload()
        status = consume(client.request({'method': 'session_status'})).payload()
        context = status['context']  # An official read, checked against the known exact save edge.
        if (any(context[k] != author[k] for k in ('host_startup', 'session_generation', 'project', 'author_cursor'))
                or context['published_revision'] != save_body['command']['revision']
                or save_body['saved_through'] != author['author_cursor']
                or status.get('fully_published') is not True):
            raise ValueError('intervening source/publication change: review again; no Start sent')
        started = consume(client.request({'method': 'checked', 'expected_context': context,
            'request': {'method': 'runtime', 'intent': {'intent': 'start',
                'expected_revision': context['published_revision'], 'debug': False}}}))
        run = started.payload()['run']
        # Deliberately stop waiting for this read. Keep its original operation;
        # never resend the intent to manufacture a completed receipt.
        interrupted = client.request({'method': 'runtime', 'intent': {'intent': 'observe', 'run': run}}, no_wait=True)
        records.append(interrupted.as_record())
        if interrupted.failure is not None:
            raise RecipeStopped(interrupted)
        operation = interrupted.value.get('operation')
        if not operation:
            raise ValueError('no original operation ID available; reconcile the original session before further work')
        recovered = client.workflow_recover({'operations': [operation]})
        records.append(recovered.as_record())
        if recovered.failure is not None:
            raise RecipeStopped(recovered)
        recovery = recovered.value['workflow']
        if recovered.returncode != 7 or recovery.get('continuation_allowed') is not False:
            raise ValueError('unexpected reconciliation contract; no automatic continuation')
        # This is a separate, explicit read-only task, not a workflow resume.
        consume(client.check({**checks, 'run': run, 'expected_context': context}))
        if args.stop_after_check:
            consume(client.request({'method': 'runtime', 'intent': {'intent': 'stop', 'run': run}}))
    except Exception as error:
        print(str(error), file=sys.stderr)
        print(json.dumps(records, ensure_ascii=False, allow_nan=False))
        return getattr(error, 'code', 7)
    print(json.dumps(records, ensure_ascii=False, allow_nan=False))
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
