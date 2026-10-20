#!/usr/bin/env python3
"""Record real subprocess invocations without replacing CLI or Host semantics.

Archives are explicit task subdirectories of /Volumes/App/codex. Each invocation
has an exclusive directory and immutable metadata/raw files; human labels never
serve as overwrite keys. No shell, implicit stdin, timeout, retry, ACK, token
estimate, or inferred Host RPC count is introduced by this recorder.

Latency covers Popen through its original wait, measured with monotonic_ns. It
excludes input staging, hashing and summary work. Percentiles use nearest rank:
sorted_values[ceil(percentile * N) - 1], independently for cold and warm samples.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import time
import uuid

OUTPUT_BASE = Path('/Volumes/App/codex')
SCHEMA = 'cell.agent_cli_benchmark.invocation'
VERSION = 1
MAX_INPUT_BYTES = 64 * 1024 * 1024
MAX_METADATA_BYTES = 4 * 1024 * 1024
KINDS = ('cli', 'ack', 'poll', 'other')
PHASES = ('cold', 'warm')
ID = re.compile(r'[A-Za-z0-9][A-Za-z0-9._-]{0,127}\Z')
EXIT_CLASSES = {0: 'success', 1: 'failure', 2: 'invalid_input', 3: 'denied',
                4: 'conflict', 5: 'unsupported', 6: 'connection', 7: 'undetermined'}
DIRECTORY_FLAGS = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW


class BenchmarkError(ValueError):
    pass


def checked_id(value):
    if not isinstance(value, str) or not ID.fullmatch(value):
        raise BenchmarkError('ID must be 1..128 ASCII letters/digits/dot/underscore/hyphen, starting alphanumeric')
    return value


def output_parts(path):
    path = Path(path)
    if not path.is_absolute() or '..' in path.parts:
        raise BenchmarkError('output directory must be an explicit absolute Codex task path without ..')
    try:
        parts = path.relative_to(OUTPUT_BASE).parts
    except ValueError as error:
        raise BenchmarkError(f'output must be below {OUTPUT_BASE}') from error
    if not parts:
        raise BenchmarkError('choose a project/task subdirectory, not the shared Codex root')
    return path, parts


def child_directory(parent, name, *, create=False, exclusive=False):
    if '/' in name or name in ('', '.', '..'):
        raise BenchmarkError('unsafe archive path component')
    if create:
        try:
            os.mkdir(name, 0o700, dir_fd=parent)
        except FileExistsError:
            if exclusive:
                raise BenchmarkError(f'archive already exists: {name}') from None
    return os.open(name, DIRECTORY_FLAGS, dir_fd=parent)


def open_output(path, *, create=False):
    """Walk by directory descriptors; reject symlinks, including parent links."""
    path, relative = output_parts(path)
    descriptor = os.open('/', DIRECTORY_FLAGS)
    try:
        for part in OUTPUT_BASE.parts[1:]:
            next_fd = child_directory(descriptor, part)
            os.close(descriptor)
            descriptor = next_fd
        for part in relative:
            next_fd = child_directory(descriptor, part, create=create)
            os.close(descriptor)
            descriptor = next_fd
        return path, descriptor
    except BaseException:
        os.close(descriptor)
        raise


def new_file(directory, name):
    descriptor = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                         0o600, dir_fd=directory)
    return os.fdopen(descriptor, 'wb')


def write_json(directory, name, value):
    with new_file(directory, name) as output:
        output.write((json.dumps(value, ensure_ascii=False, sort_keys=True,
                                 separators=(',', ':')) + '\n').encode('utf-8'))
        output.flush()
        os.fsync(output.fileno())
    os.fsync(directory)


def read_file(directory, name):
    descriptor = os.open(name, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=directory)
    if not stat.S_ISREG(os.fstat(descriptor).st_mode):
        os.close(descriptor)
        raise BenchmarkError(f'archive entry is not a regular file: {name}')
    return os.fdopen(descriptor, 'rb')


def read_json(directory, name):
    with read_file(directory, name) as source:
        data = source.read(MAX_METADATA_BYTES + 1)
    if len(data) > MAX_METADATA_BYTES:
        raise BenchmarkError('archive metadata budget exceeded')
    value = json.loads(data)
    if not isinstance(value, dict):
        raise BenchmarkError(f'archive metadata must be an object: {name}')
    return value


def file_record(directory, name):
    digest = hashlib.sha256()
    count = 0
    with read_file(directory, name) as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b''):
            count += len(chunk)
            digest.update(chunk)
    return {'path': name, 'bytes': count, 'sha256': digest.hexdigest()}


def exit_class(returncode, kind):
    if returncode is None:
        return 'launch_failed'
    if returncode < 0:
        return 'signal'
    if kind == 'other':
        return 'success' if returncode == 0 else 'process_failure'
    return EXIT_CLASSES.get(returncode, 'unmapped_cli_exit')


def stage_input(directory, input_path, stdin):
    source = None
    close_source = False
    try:
        if input_path == '-':
            source = stdin
        elif input_path is not None:
            descriptor = os.open(input_path, os.O_RDONLY | os.O_NOFOLLOW)
            if not stat.S_ISREG(os.fstat(descriptor).st_mode):
                os.close(descriptor)
                raise BenchmarkError('--input must be a regular file or explicit -')
            source = os.fdopen(descriptor, 'rb')
            close_source = True
        with new_file(directory, 'stdin.bin') as output:
            count = 0
            while source is not None:
                chunk = source.read(1024 * 1024)
                if not chunk:
                    break
                count += len(chunk)
                if count > MAX_INPUT_BYTES:
                    raise BenchmarkError('stdin exceeds the recorder 64 MiB budget; no process was launched')
                output.write(chunk)
            output.flush()
            os.fsync(output.fileno())
    finally:
        if close_source:
            source.close()


def record(args, stdin=None):
    # Require the separator itself, not just argparse's permissive remainder.
    if not args.command or args.command[0] != '--' or len(args.command) < 2:
        raise BenchmarkError('record requires an explicit executable/argv after --')
    command = args.command[1:]
    invocation_id = checked_id(args.invocation_id if args.invocation_id is not None else str(uuid.uuid4()))
    checked_id(args.task_id)
    checked_id(args.step_id)
    if args.operation_id is not None and (not args.operation_id or len(args.operation_id) > 512):
        raise BenchmarkError('explicit operation ID must have 1..512 characters')
    cwd = Path(args.cwd or os.getcwd()).absolute()
    if not cwd.is_dir():
        raise BenchmarkError('--cwd must be an existing directory')
    path, root = open_output(args.output_dir, create=True)
    invocations = archive = None
    try:
        invocations = child_directory(root, 'invocations', create=True)
        archive = child_directory(invocations, invocation_id, create=True, exclusive=True)
        metadata = {'schema_id': SCHEMA, 'schema_version': VERSION,
                    'invocation_id': invocation_id, 'task_id': args.task_id,
                    'step_id': args.step_id, 'operation_id': args.operation_id,
                    'operation_id_origin': 'explicit' if args.operation_id else 'unknown',
                    'phase': args.phase, 'command_kind': args.kind,
                    'agent_decision_marked': args.decision,
                    'argv': command, 'cwd': str(cwd), 'input_argument': args.input,
                    'host_rpc_calls': {'status': 'unknown', 'count': None},
                    'timing_scope': 'Popen through original wait; excludes staging/hashing',
                    'stdout_semantics': 'raw subprocess bytes, not transport bytes or model tokens'}
        write_json(archive, 'invocation.json', metadata)
        stage_input(archive, args.input, stdin if stdin is not None else sys.stdin.buffer)
        launch_error = None
        returncode = None
        interrupts = 0
        with read_file(archive, 'stdin.bin') as source, new_file(archive, 'stdout.bin') as out, \
                new_file(archive, 'stderr.bin') as err:
            start = time.monotonic_ns()
            try:
                process = subprocess.Popen(command, cwd=cwd, stdin=source, stdout=out,
                                           stderr=err, shell=False)
            except (OSError, ValueError) as error:
                launch_error = {'type': type(error).__name__, 'message': str(error)}
            else:
                # An interrupt is not permission to kill/replay a possibly admitted
                # author operation. Keep the original handle until actual exit.
                while True:
                    try:
                        returncode = process.wait()
                        break
                    except KeyboardInterrupt:
                        interrupts += 1
            end = time.monotonic_ns()
            out.flush()
            err.flush()
            os.fsync(out.fileno())
            os.fsync(err.fileno())
        result = {**metadata, 'returncode': returncode,
                  'exit_class': exit_class(returncode, args.kind),
                  'exit_class_source': 'numeric CLI convention only; not inferred business success',
                  'launch_error': launch_error, 'interrupts_observed': interrupts,
                  'started_monotonic_ns': start, 'ended_monotonic_ns': end,
                  'elapsed_ns': end - start,
                  'streams': {name: file_record(archive, name + '.bin')
                              for name in ('stdin', 'stdout', 'stderr')}}
        write_json(archive, 'result.json', result)
        os.fsync(invocations)
        return result, path / 'invocations' / invocation_id
    finally:
        for descriptor in (archive, invocations, root):
            if descriptor is not None:
                os.close(descriptor)


def nearest_rank(values, percentile):
    if not values:
        return None
    return sorted(values)[math.ceil(percentile * len(values)) - 1]


def aggregate(records):
    launched = [r for r in records if r['launch_error'] is None]
    return {'recorded_attempts': len(records), 'process_invocations': len(launched),
            'cli_process_invocations': sum(r['command_kind'] in ('cli', 'ack', 'poll') for r in launched),
            'ack_invocations': sum(r['command_kind'] == 'ack' for r in launched),
            'poll_invocations': sum(r['command_kind'] == 'poll' for r in launched),
            'agent_decisions_marked': sum(r['agent_decision_marked'] for r in records),
            'host_rpc_calls': {'status': 'unknown', 'count': None},
            'stream_bytes': {name: sum(r['streams'][name]['bytes'] for r in records)
                             for name in ('stdin', 'stdout', 'stderr')},
            'exit_classes': {key: sum(r['exit_class'] == key for r in records)
                             for key in sorted({r['exit_class'] for r in records})}}


def summarize(output_dir):
    path, root = open_output(output_dir)
    invocations = None
    records = []
    incomplete = []
    try:
        invocations = child_directory(root, 'invocations')
        for name in sorted(os.listdir(invocations)):
            checked_id(name)
            archive = child_directory(invocations, name)
            try:
                metadata = read_json(archive, 'invocation.json')
                if 'result.json' not in os.listdir(archive):
                    incomplete.append(name)
                    continue
                value = read_json(archive, 'result.json')
                if (value.get('schema_id') != SCHEMA or value.get('schema_version') != VERSION
                        or value.get('invocation_id') != name
                        or value.get('phase') not in PHASES or value.get('command_kind') not in KINDS
                        or any(value.get(key) != item for key, item in metadata.items())
                        or type(value.get('elapsed_ns')) is not int or value['elapsed_ns'] < 0
                        or value['ended_monotonic_ns'] - value['started_monotonic_ns'] != value['elapsed_ns']):
                    raise BenchmarkError(f'inconsistent invocation metadata: {name}')
                for stream in ('stdin', 'stdout', 'stderr'):
                    actual = file_record(archive, stream + '.bin')
                    if value['streams'][stream] != actual:
                        raise BenchmarkError(f'raw stream changed after capture: {name}/{stream}')
                records.append(value)
            finally:
                os.close(archive)
    finally:
        if invocations is not None:
            os.close(invocations)
        os.close(root)
    phases = {}
    for phase in PHASES:
        selected = [record for record in records if record['phase'] == phase]
        elapsed = [r['elapsed_ns'] for r in selected if r['launch_error'] is None]
        phases[phase] = {**aggregate(selected), 'latency_samples': len(elapsed),
                         'p50_elapsed_ns': nearest_rank(elapsed, .50),
                         'p95_elapsed_ns': nearest_rank(elapsed, .95),
                         'sum_elapsed_ns': sum(elapsed)}
    return {'schema_id': 'cell.agent_cli_benchmark.summary', 'schema_version': VERSION,
            'output_directory': str(path), 'complete_invocations': len(records),
            'incomplete_invocations': incomplete, 'complete_archive': not incomplete,
            'totals': aggregate(records), 'phases': phases,
            'percentile_rule': 'nearest rank: sorted[ceil(p*N)-1]; no interpolation; null for N=0',
            'timing_scope': 'per-process monotonic duration, not task wall-clock or GUI/user latency',
            'count_scope': 'kind/decision/operation associations are explicit caller declarations',
            'tokens': {'status': 'not_measured'},
            'correlations': [{key: record[key] for key in
                              ('invocation_id', 'task_id', 'step_id', 'operation_id',
                               'operation_id_origin', 'phase', 'command_kind', 'agent_decision_marked')}
                             for record in records],
            'tasks': {task: aggregate([r for r in records if r['task_id'] == task])
                      for task in sorted({r['task_id'] for r in records})}}


def parser():
    result = argparse.ArgumentParser(description=__doc__)
    commands = result.add_subparsers(dest='subcommand', required=True)
    capture = commands.add_parser('record', help='archive one actual subprocess; never retries or ACKs it')
    capture.add_argument('--output-dir', required=True)
    capture.add_argument('--task-id', required=True)
    capture.add_argument('--step-id', required=True)
    capture.add_argument('--invocation-id', help='optional exclusive ID; defaults to a fresh UUID')
    capture.add_argument('--operation-id', help='unchanged original operation when already known')
    capture.add_argument('--phase', required=True, choices=PHASES)
    capture.add_argument('--kind', required=True, choices=KINDS,
                         help='explicit process classification; ack/poll also count as CLI invocations')
    capture.add_argument('--decision', action='store_true', help='count this invocation as an explicitly marked Agent decision')
    capture.add_argument('--input', help='explicit input file, or - for stdin; default is empty input')
    capture.add_argument('--cwd', help='actual subprocess cwd; defaults to current cwd')
    capture.add_argument('command', nargs=argparse.REMAINDER)
    summary = commands.add_parser('summarize', help='verify archived bytes and write summary JSON to stdout')
    summary.add_argument('--output-dir', required=True)
    return result


def main(argv=None):
    args = parser().parse_args(argv)
    try:
        if args.subcommand == 'summarize':
            value = summarize(args.output_dir)
            print(json.dumps(value, ensure_ascii=False, sort_keys=True))
            return 0 if value['complete_archive'] else 1
        value, path = record(args)
        print(json.dumps({'invocation_id': value['invocation_id'], 'archive': str(path),
                          'returncode': value['returncode'], 'exit_class': value['exit_class']},
                         ensure_ascii=False, sort_keys=True))
        if value['returncode'] is None:
            return 125
        return value['returncode'] if value['returncode'] >= 0 else 128 - value['returncode']
    except (BenchmarkError, OSError, ValueError, KeyError, TypeError) as error:
        print(f'Agent CLI benchmark failed: {error}', file=sys.stderr)
        return 1


if __name__ == '__main__':
    sys.exit(main())
