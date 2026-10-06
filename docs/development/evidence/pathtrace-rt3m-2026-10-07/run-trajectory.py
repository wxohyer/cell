#!/usr/bin/env python3
"""Print the serial CLI plan; rendering requires an explicit --execute."""
import argparse
import os
import shlex
import subprocess
import time
from pathlib import Path
from qa_common import OIDN, ROOT, destination, git_info, read, repo_path, require, save, sha, validate_capture, validate_renderer

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--repo', required=True)
parser.add_argument('--binary', required=True, type=Path, help='Explicit already-built headless binary; this script never builds')
parser.add_argument('--execute', action='store_true')
parser.add_argument('--resume', action='store_true', help='Skip verified completed jobs; interrupted/failed jobs are not retried')
parser.add_argument('--include-prefilter', action='store_true')
parser.add_argument('--timeout', type=int, default=900)
args = parser.parse_args()
repo = repo_path(args.repo)
binary = args.binary.resolve()
require(binary.is_file() and os.access(binary, os.X_OK), f'Missing executable: {binary}')
plan_path = destination('trajectory-plan.json')
plan = read(plan_path)
require(plan['repo'] == str(repo) and plan['canonical_root'] == str(ROOT), 'Explicit repo/root differ from the generated plan')
validate_renderer(repo, read(destination(plan['preserved_source_snapshot'])))
require(OIDN.is_file(), f'Missing canonical OIDN library: {OIDN}')
selected = [job for job in plan['jobs'] if args.include_prefilter or not job['optional']]
env = os.environ.copy()
env['RAYTRACE_OIDN_LIBRARY'] = str(OIDN)
binary_sha = sha(binary)
oidn_sha = sha(OIDN)
commands = []
for job in selected:
    recipe = destination(job['recipe'])
    require(sha(recipe) == job['recipe_sha256'], f'Generated input changed: {recipe}')
    command = [str(binary), '--recipe', str(recipe), '--timeout', str(args.timeout),
               '--out', str(destination(job['png'])), '--capture-npy', str(destination(job['raw_capture']))]
    if job['filtered_capture']:
        command += ['--capture-filtered-npy', str(destination(job['filtered_capture']))]
    commands.append((job, command))
    print(f'cd {shlex.quote(str(repo))} && RAYTRACE_OIDN_LIBRARY={shlex.quote(str(OIDN))} {shlex.join(command)}', flush=True)
if not args.execute:
    print(f'Dry plan only: {len(commands)} serial jobs. Add --execute to render.')
    raise SystemExit(0)

journal_path = destination('trajectory-runs.json')
if journal_path.exists():
    require(args.resume, 'Run journal exists; use --resume to skip only verified completed jobs')
    journal = read(journal_path)
    require(journal['plan_sha256'] == sha(plan_path) and journal['binary_sha256'] == binary_sha
            and journal['oidn_library_sha256'] == oidn_sha and journal['repo'] == str(repo), 'Resume provenance mismatch')
else:
    journal = {'schema': 'cell-rt3m-camera-trajectory-runs-v1', 'repo': str(repo), 'git': git_info(repo),
               'plan_sha256': sha(plan_path), 'binary': str(binary), 'binary_sha256': binary_sha,
               'oidn_library': str(OIDN), 'oidn_library_sha256': oidn_sha,
               'version_note': 'Library path/hash recorded; no runtime SDK version attestation.', 'jobs': {}}
for job, command in commands:
    previous = journal['jobs'].get(job['id'])
    if previous:
        require(previous['status'] == 'complete', f'Job has an unknown/failed outcome; not retried: {job["id"]}')
        validate_capture(job['raw_capture'], job)
        if job['filtered_capture']:
            validate_capture(job['filtered_capture'], job, filtered=True)
        print(f'Verified completed job: {job["id"]}', flush=True)
        continue
    require(sha(binary) == binary_sha and sha(OIDN) == oidn_sha, 'Binary/library changed during the trajectory')
    outputs = [job['raw_capture'], job['png'], job['log']] + ([job['filtered_capture']] if job['filtered_capture'] else [])
    require(not any(destination(path).exists() for path in outputs), f'Unjournaled output exists; refusing overwrite: {job["id"]}')
    for path in [job['png'], job['log'], job['raw_capture']]:
        destination(path).parent.mkdir(parents=True, exist_ok=True)
    record = {'status': 'running', 'command': command, 'started_unix': time.time()}
    journal['jobs'][job['id']] = record
    save(journal_path, journal, replace=True)
    start = time.monotonic()
    try:
        with destination(job['log']).open('xb') as log:
            process = subprocess.run(command, cwd=repo, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=args.timeout + 60)
        record['exit_code'] = process.returncode
        require(process.returncode == 0, f'Render failed: {job["id"]}; see {job["log"]}')
        require(sha(binary) == binary_sha and sha(OIDN) == oidn_sha, 'Binary/library changed while rendering')
        validate_capture(job['raw_capture'], job)
        if job['filtered_capture']:
            validate_capture(job['filtered_capture'], job, filtered=True)
        record['status'] = 'complete'
    except Exception as error:
        record['status'] = 'failed_or_unknown'
        record['error'] = str(error)
        raise
    finally:
        record['wall_seconds'] = time.monotonic() - start
        save(journal_path, journal, replace=True)
    print(f'Completed {job["id"]} in {record["wall_seconds"]:.3f}s', flush=True)
