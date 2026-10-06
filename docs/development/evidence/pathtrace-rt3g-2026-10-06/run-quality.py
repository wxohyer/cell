#!/usr/bin/env python3
"""Serial M25 QA runner. Never builds, edits sources, or repairs rejected assets.

Run only when other GPU work is stopped. A lock prevents two copies of this
runner, not unrelated applications. Each invocation creates a fresh batch.
"""
import argparse
import collections
import datetime as dt
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import time
import uuid

QA = Path('/Volumes/App/Cell-RT3g-QA')
DEFAULT_BASELINE = QA / 'headless-baseline-dynamic'
DEFAULT_CANDIDATE = Path('/Volumes/App/Cell-RT3e-QA/cargo-target/debug/headless')
ROVER = Path('/Volumes/App/Github/3d-demo-data/models/nasa-m2020/Perseverance.glb')
HDR = Path('/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr')
SEEDS = list(range(81, 89))
SPPS = [16, 64, 256]


def digest(path):
    h = hashlib.sha256()
    with Path(path).open('rb') as f:
        for block in iter(lambda: f.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()


def identity(path):
    p = Path(path).resolve(strict=True)
    s = p.stat()
    return {'path': str(p), 'size': s.st_size, 'sha256': digest(p),
            'mtime_ns': s.st_mtime_ns, 'inode': s.st_ino}


def same_stat(item):
    try:
        s = Path(item['path']).stat()
        return (s.st_size, s.st_mtime_ns, s.st_ino) == (
            item['size'], item['mtime_ns'], item['inode'])
    except OSError:
        return False


def snapshot(items):
    result = {}
    for key, item in items.items():
        try:
            result[key] = identity(item['path'])
        except OSError as exc:
            result[key] = {'path': item['path'], 'size': None, 'sha256': None, 'error': str(exc)}
    return result


def save(path, value):
    temp = path.with_suffix(path.suffix + '.tmp')
    temp.write_text(json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + '\n')
    os.replace(temp, path)


def terminate(process):
    try:
        os.killpg(process.pid, signal.SIGTERM)
    except ProcessLookupError:
        return
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        process.wait()


def execute(command, folder, timeout):
    started = time.monotonic()
    timed_out = False
    interrupted = False
    error = None
    returncode = None
    with (folder / 'stdout.log').open('wb') as out, (folder / 'stderr.log').open('wb') as err:
        try:
            process = subprocess.Popen(command, stdout=out, stderr=err, start_new_session=True)
            try:
                returncode = process.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                timed_out = True
                terminate(process)
                returncode = process.returncode
            except KeyboardInterrupt:
                interrupted = True
                terminate(process)
                returncode = process.returncode
        except OSError as exc:
            error = str(exc)
    return returncode, round(time.monotonic() - started, 3), timed_out, interrupted, error


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--baseline', type=Path, default=DEFAULT_BASELINE)
    parser.add_argument('--candidate', type=Path, default=DEFAULT_CANDIDATE)
    parser.add_argument('--output-parent', type=Path, default=QA / 'runs')
    parser.add_argument('--timeout', type=int, default=900, help='headless timeout seconds per case')
    parser.add_argument('--bounces', type=int, default=6)
    parser.add_argument('--dry-run', action='store_true', help='print plan only; no files or subprocesses')
    args = parser.parse_args()
    if args.timeout <= 0 or not 1 <= args.bounces <= 32:
        parser.error('timeout must be positive; bounces must be 1..32')
    algorithms = {'dynamic': args.baseline, 'counter': args.candidate, 'sobol': args.candidate}
    sampling_arguments = {
        'dynamic': [],  # The archived dynamic-consumption binary has no --sampling flag.
        'counter': ['--sampling', 'counter-hash-v1'],
        'sobol': ['--sampling', 'sobol4-shuffled-scrambled-v1'],
    }
    fixtures = {
        'cornell': ['--scene', 'cornell', '--lighting', 'original'],
        'rover': ['--glb', str(ROVER), '--hdr', str(HDR), '--lighting', 'light-box'],
    }
    common = ['--size', '128', '--bounces', str(args.bounces), '--tile', '16384',
              '--stage', 'none', '--background', 'transparent', '--debug', 'beauty',
              '--denoise', 'false', '--denoise-prefilter', 'false', '--texture-edge', '512',
              '--exposure', '0', '--timeout', str(args.timeout)]
    plan = []
    # Alternating algorithms avoids putting all of one algorithm at one end of a long batch.
    for fixture in fixtures:
        for spp, seeds, role in [(1024, [701], 'reference')] + [(s, SEEDS, 'sample') for s in SPPS]:
            for seed in seeds:
                order = list(algorithms)
                rotation = (len(plan) // len(order)) % len(order)
                for algorithm in order[rotation:] + order[:rotation]:
                    plan.append({'fixture': fixture, 'algorithm': algorithm, 'spp': spp,
                                 'seed': seed, 'role': role})
    if args.dry_run:
        print(json.dumps({'cases': plan, 'common_arguments': common, 'fixture_arguments': fixtures,
                          'binaries': {k: str(v) for k, v in algorithms.items()},
                          'sampling_arguments': sampling_arguments, 'gpu_started': False},
                         ensure_ascii=False, indent=2))
        return 0
    args.output_parent.mkdir(parents=True, exist_ok=True)
    # The OS releases this lock even if the controller is killed.
    lock = (QA / '.quality-run.lock').open('a+')
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        raise SystemExit('Another quality runner holds the lock; refusing concurrent GPU work.')
    binaries = {name: identity(path) for name, path in algorithms.items()}
    for info in binaries.values():
        if not os.access(info['path'], os.X_OK):
            raise SystemExit(f"Not executable: {info['path']}")
    sources = {'rover_glb': identity(ROVER), 'rover_hdr': identity(HDR)}
    stamp = dt.datetime.now(dt.timezone.utc).strftime('%Y%m%dT%H%M%SZ')
    batch = args.output_parent / f'm25-{stamp}-{uuid.uuid4().hex[:8]}'
    batch.mkdir(exist_ok=False)
    manifest = {
        'schema': 'cell-m25-quality-run-v1', 'created_utc': stamp, 'batch': str(batch.resolve()),
        'baseline_label': 'archived dynamic-consumption binary; executed identity is its SHA-256',
        'sampling_arguments': sampling_arguments,
        'comparisons': [['dynamic', 'counter'], ['counter', 'sobol']],
        'algorithm_order': 'rotated within every fixture/SPP/seed group',
        'evidence_selection': {'spp': 64, 'seed': 81, 'count': 6, 'edited': False},
        'binaries': binaries, 'sources_before': sources, 'common_arguments': common,
        'fixture_arguments': fixtures, 'expected_case_count': len(plan),
        'sample_spps': SPPS, 'sample_seeds': SEEDS, 'reference_spp': 1024, 'reference_seed': 701,
        'width': 128, 'height': 128, 'serial_execution': True,
        'unrelated_gpu_activity': 'not detected or controlled; operator must keep other GPU tasks stopped',
        'reference_caveat': 'Algorithm-specific finite 1024 SPP references, not ground truth or proof of unbiasedness.',
        'cases': [], 'finished': False,
    }
    save(batch / 'manifest.json', manifest)
    print(json.dumps({'batch': str(batch), 'cases': len(plan), 'serial': True}), flush=True)
    stop = None
    for ordinal, case in enumerate(plan, 1):
        if any(not same_stat(v) for v in binaries.values()):
            stop = 'binary changed during batch; remaining cases not started'
            break
        folder = batch / case['fixture'] / case['algorithm'] / f"{case['role']}-spp{case['spp']}-seed{case['seed']}"
        folder.mkdir(parents=True, exist_ok=False)
        command = [binaries[case['algorithm']]['path'], *fixtures[case['fixture']], *common,
                   *sampling_arguments[case['algorithm']],
                   '--spp', str(case['spp']), '--seed', str(case['seed']),
                   '--capture-npy', str(folder / 'capture'), '--out', str(folder / 'image.png')]
        save(folder / 'command.json', {'argv': command, **case})
        rc, elapsed, timeout, interrupted, error = execute(command, folder, args.timeout + 180)
        logs = '\n'.join((folder / p).read_text(errors='replace') for p in ('stdout.log', 'stderr.log'))
        match = re.search(r'min/mean SPP (\d+)/(\d+(?:\.\d+)?)', logs)
        spp_observed = {'min': int(match[1]), 'mean': float(match[2])} if match else None
        expected = ['image.png', 'capture/beauty-rgba.npy', 'capture/albedo-rgb.npy', 'capture/normal-rgb.npy']
        artifacts = {}
        for relative in expected:
            path = folder / relative
            if path.is_file():
                artifacts[relative] = {'bytes': path.stat().st_size, 'sha256': digest(path)}
        source_after = snapshot(sources)
        unchanged = all(source_after[k]['sha256'] == v['sha256'] and source_after[k]['size'] == v['size']
                        for k, v in sources.items())
        nonzero_invalid = bool(re.search(r'(?<!\d)[1-9]\d* invalid (?:shader )?samples', logs))
        success = (rc == 0 and len(artifacts) == len(expected) and unchanged and not nonzero_invalid
                   and spp_observed is not None and spp_observed['min'] == case['spp']
                   and abs(spp_observed['mean'] - case['spp']) < 0.01)
        if not unchanged:
            status = 'source_changed'
        elif timeout:
            status = 'timeout'
        elif interrupted:
            status = 'interrupted'
        elif success:
            status = 'ok'
        elif rc != 0 and re.search(r'budget|预算|额度|exceed|容量', logs.rsplit('Error:', 1)[-1], re.I):
            status = 'budget_rejected'
        else:
            status = 'failed'
        result = {**case, 'ordinal': ordinal, 'folder': str(folder.relative_to(batch)),
                  'returncode': rc, 'status': status, 'elapsed_wall_seconds': elapsed,
                  'timed_out': timeout, 'execution_error': error, 'observed_spp': spp_observed,
                  'source_unchanged': unchanged, 'source_sha256_after': {k: v['sha256'] for k, v in source_after.items()},
                  'nonzero_invalid_samples_reported': nonzero_invalid,
                  'no_invalid_evidence': ('successful capture and exit; headless/capture reject nonzero invalid shader samples'
                                          if success else None),
                  'artifacts': artifacts, 'logs': ['stdout.log', 'stderr.log'],
                  'log_tail_on_failure': None if success else logs[-6000:]}
        manifest['cases'].append(result)
        save(folder / 'result.json', result)
        save(batch / 'manifest.json', manifest)
        print(json.dumps({k: result[k] for k in ('ordinal', 'fixture', 'algorithm', 'spp', 'seed',
                                                'status', 'returncode', 'elapsed_wall_seconds')},
                         ensure_ascii=False), flush=True)
        if interrupted or not unchanged:
            stop = status
            break
    manifest['sources_after'] = snapshot(sources)
    manifest['binaries_after'] = snapshot(binaries)
    manifest['sources_unchanged'] = all(manifest['sources_after'][k]['sha256'] == v['sha256']
                                        for k, v in sources.items())
    manifest['binaries_unchanged'] = all(manifest['binaries_after'][k]['sha256'] == v['sha256']
                                         for k, v in binaries.items())
    manifest['finished'] = stop is None and len(manifest['cases']) == len(plan)
    manifest['stop_reason'] = stop
    manifest['status_counts'] = dict(collections.Counter(c['status'] for c in manifest['cases']))
    save(batch / 'manifest.json', manifest)
    ok = (manifest['finished'] and manifest['sources_unchanged'] and manifest['binaries_unchanged']
          and manifest['status_counts'].get('ok', 0) == len(plan))
    print(json.dumps({'manifest': str(batch / 'manifest.json'), 'complete_and_successful': ok,
                      'status_counts': manifest['status_counts']}, ensure_ascii=False), flush=True)
    return 0 if ok else 2


if __name__ == '__main__':
    raise SystemExit(main())
